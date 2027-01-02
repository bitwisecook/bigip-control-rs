// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded checked recovery over the affected root's actual reverse edges.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{definitions::Digest, inventory::Time};
use bigip_object::ObjectId;
use serde::Serialize;
use thiserror::Error;

use super::graph::{Class, Dependency, Graph};

/// The verified effect or unresolved original submission of one exact unit.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum Effect {
    Unchanged,
    Outstanding { attempt: Digest },
    Confirmed(Confirmed),
    InverseOutstanding { attempt: Digest },
    Inverted { proof: Digest, at: Time },
    InverseFailed { proof: Digest },
}

/// Exact scoped after-image and retained earlier material, if any.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Confirmed {
    pub after: Digest,
    pub before: Option<Digest>,
    /// All earlier certificate, address, shared-release and other bindings
    /// required to use the previous state. These remain protected while held.
    pub prior_dependencies: BTreeSet<Digest>,
    pub retained_rights: BTreeSet<Digest>,
    /// Former DNS TTL or minimum drain time in seconds. Zero is only valid
    /// where no cache or connection obligation was accepted.
    pub cache_seconds: u64,
    pub needs_drain: bool,
}

/// Scoped observations before a candidate inverse. No absence or optimistic
/// result inferred from a failed read is considered complete.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Proof {
    pub after: Digest,
    pub valid_until: Time,
    pub authorised: bool,
    pub exact_ownership: bool,
    pub reverse_consumers_complete: bool,
    pub external_consumers: usize,
    pub prior_usable: BTreeSet<Digest>,
    pub draining: Option<Drain>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Drain {
    pub withdrawal: Digest,
    pub withdrawn_at: Time,
    pub last_seen: Time,
    pub valid_until: Time,
    pub next_observation: Time,
    pub new_connections_blocked: bool,
    pub remaining: u64,
}

/// One bounded recovery decision. The inverse names material for normal
/// approval and admission. No recovery action performs I/O.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    Inspect {
        unit: String,
        attempt: Digest,
    },
    EstablishDrain {
        unit: String,
        expected_after: Digest,
    },
    WaitDrain {
        unit: String,
        until: Time,
    },
    Inverse {
        unit: String,
        expected_after: Digest,
        restore: Option<Digest>,
        material: Digest,
    },
    Held {
        unit: String,
        reason: Blocker,
    },
    Settled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Blocker {
    Readback,
    Ownership,
    PriorBinding,
    Consumer,
    InverseFailed,
}

/// Protected scope and original failure are returned with each decision,
/// including a failed recovery. Retained rights are separate from writes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Decision {
    pub original_failure: Digest,
    pub protected_objects: BTreeSet<ObjectId>,
    pub retained_rights: BTreeSet<Digest>,
    pub action: Action,
}

#[derive(Debug, Error)]
pub enum RecoveryError {
    #[error("the recovery checkpoint does not cover the original admitted graph")]
    Scope,
    #[error("the proposed inverse has no canonical representation")]
    Encoding,
}

/// Compute at most one recovery action. A graph fact is never in the write or
/// compensation set. The caller must describe every original graph unit,
/// including effects conclusively known unchanged.
///
/// # Errors
/// Incomplete or foreign checkpoint or unrepresentable material.
pub fn decide(
    graph: &Graph,
    original_failure: Digest,
    effects: &BTreeMap<String, Effect>,
    proofs: &BTreeMap<String, Proof>,
    retained: &BTreeSet<Digest>,
    now: Time,
) -> Result<Decision, RecoveryError> {
    if graph.units().keys().ne(effects.keys())
        || proofs.keys().any(|key| !effects.contains_key(key))
    {
        return Err(RecoveryError::Scope);
    }
    let mut plan = Decision {
        original_failure,
        protected_objects: graph
            .units()
            .iter()
            .filter(|(name, _)| {
                !matches!(effects[*name], Effect::Unchanged | Effect::Inverted { .. })
            })
            .flat_map(|(_, unit)| unit.footprint.changes.iter().cloned())
            .collect(),
        retained_rights: effects
            .values()
            .filter_map(|effect| match effect {
                Effect::Confirmed(confirmed) => Some(confirmed),
                _ => None,
            })
            .flat_map(|confirmed| {
                confirmed
                    .retained_rights
                    .iter()
                    .chain(&confirmed.prior_dependencies)
                    .copied()
            })
            .chain(retained.iter().copied())
            .collect(),
        action: Action::Settled,
    };
    if let Some((name, attempt)) =
        graph
            .order()
            .iter()
            .rev()
            .find_map(|name| match &effects[name] {
                Effect::Outstanding { attempt } | Effect::InverseOutstanding { attempt } => {
                    Some((name, *attempt))
                }
                _ => None,
            })
    {
        plan.action = Action::Inspect {
            unit: name.clone(),
            attempt,
        };
        return Ok(plan);
    }
    if let Some(name) = graph
        .order()
        .iter()
        .rev()
        .find(|name| matches!(effects[*name], Effect::InverseFailed { .. }))
    {
        plan.action = Action::Held {
            unit: name.clone(),
            reason: Blocker::InverseFailed,
        };
        return Ok(plan);
    }
    for name in graph.order().iter().rev() {
        let Effect::Confirmed(effect) = &effects[name] else {
            continue;
        };
        plan.action = next_inverse(graph, effects, proofs.get(name), name, effect, now)?;
        return Ok(plan);
    }
    Ok(plan)
}

fn next_inverse(
    graph: &Graph,
    effects: &BTreeMap<String, Effect>,
    proof: Option<&Proof>,
    name: &str,
    effect: &Confirmed,
    now: Time,
) -> Result<Action, RecoveryError> {
    let hold = |reason| {
        Ok(Action::Held {
            unit: name.into(),
            reason,
        })
    };
    let Some(proof) = proof.filter(|proof| proof.valid_until > now && proof.after == effect.after)
    else {
        return hold(Blocker::Readback);
    };
    if !proof.authorised || !proof.exact_ownership {
        return hold(Blocker::Ownership);
    }
    if !effect.prior_dependencies.is_subset(&proof.prior_usable) {
        return hold(Blocker::PriorBinding);
    }
    if !proof.reverse_consumers_complete || proof.external_consumers > 0 {
        return hold(Blocker::Consumer);
    }
    let mut withdrawal_at = None;
    for (consumer, unit) in graph.units() {
        let depends = unit.dependencies.keys().any(|need| match need {
            Dependency::RequiresSuccess { producer } | Dependency::Consumes { producer, .. } => {
                producer == name
            }
            Dependency::RequiresFact { .. } => false,
        });
        if !depends {
            continue;
        }
        match &effects[consumer] {
            Effect::Inverted { at, .. } if unit.class == Class::Publication => {
                withdrawal_at = Some(withdrawal_at.map_or(*at, |prior: Time| prior.max(*at)));
            }
            Effect::Unchanged | Effect::Inverted { .. } => {}
            _ => return hold(Blocker::Consumer),
        }
    }
    if let Some(withdrawn) = withdrawal_at {
        let until = Time(withdrawn.0.saturating_add(effect.cache_seconds));
        if now < until {
            return Ok(Action::WaitDrain {
                unit: name.into(),
                until,
            });
        }
    }
    if effect.needs_drain {
        let Some(drain) = proof.draining.as_ref() else {
            return Ok(Action::EstablishDrain {
                unit: name.into(),
                expected_after: effect.after,
            });
        };
        let not_before = Time(drain.withdrawn_at.0.saturating_add(effect.cache_seconds));
        if drain.valid_until <= now
            || !drain.new_connections_blocked
            || drain.last_seen > now
            || drain.last_seen < drain.withdrawn_at
            || withdrawal_at.is_some_and(|at| drain.withdrawn_at < at)
        {
            return hold(Blocker::Readback);
        }
        if drain.remaining > 0 {
            if drain.next_observation <= now || drain.next_observation > drain.valid_until {
                return hold(Blocker::Readback);
            }
            return Ok(Action::WaitDrain {
                unit: name.into(),
                until: not_before.max(drain.next_observation),
            });
        }
        if now < not_before {
            return Ok(Action::WaitDrain {
                unit: name.into(),
                until: not_before,
            });
        }
    }
    let material = Digest::of(
        "estate.recovery-inverse",
        &(graph.digest(), name, effect, proof),
    )
    .map_err(|_| RecoveryError::Encoding)?;
    Ok(Action::Inverse {
        unit: name.into(),
        expected_after: effect.after,
        restore: effect.before,
        material,
    })
}

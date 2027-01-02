// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One exact group push in the versioned estate attempt protocol.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use bigip_adaptor::baseline::ha::{Convergence, Delta, GroupSync};
use bigip_execution::config_sync::{Record, State, id_for};
use bigip_object::{ObjectId, ObjectRef};
use bigip_orchestrator::estate::{
    consistency::{Contract, Facet},
    definitions::Digest,
    graph::{Class as UnitClass, Declaration, Dependency, Footprint, Graph, Target, Unsupported},
    history::{Attempt, Event, Outcome, Work},
    qualification::AuthorityStamp,
    session::{Comparison, Executor, Qualification},
};

use crate::{Call, Class, Delivery, Error, Problem, blocking::Estate};

use super::{NativeEvidence, STAGED_REVISION, StagedNativeRevision};

#[cfg(test)]
mod tests;

/// The optional graph output for verified group convergence.
pub const CONFIG_SYNC_CONVERGENCE: &str = "group-convergence";

/// A group revision and exact native content approved for delivery to its peers.
#[derive(Debug)]
pub struct ReviewedConfigSync {
    name: String,
    slot: String,
    owner: String,
    authority: AuthorityStamp,
    intent: GroupSync,
    delta: Delta,
    footprint: Footprint,
    stage: Option<(String, Digest)>,
}

impl ReviewedConfigSync {
    /// Bind one complete delta to its declared unit and physical authority.
    ///
    /// # Errors
    /// The group, writer, delta or selected authority differs from the review.
    pub fn new(
        name: String,
        slot: String,
        owner: String,
        authority: AuthorityStamp,
        intent: GroupSync,
        delta: Delta,
    ) -> Result<Self, Problem> {
        if name.is_empty()
            || slot.is_empty()
            || owner.is_empty()
            || authority.target_generation == 0
            || authority.writer_epoch == 0
            || intent.writer != authority.layout.writer
            || intent
                .target
                .peers
                .keys()
                .ne(authority.layout.members.iter())
            || authority
                .physical
                .iter()
                .map(|member| &member.name)
                .collect::<BTreeSet<_>>()
                != authority.layout.members.iter().collect()
            || !delta.matches(&intent)
        {
            return Err(scope());
        }
        let material = Digest::of(
            "estate.reviewed-config-sync",
            &(&authority, &intent, &delta),
        )
        .map_err(|_| scope())?;
        let changes = delta
            .entries
            .iter()
            .map(|entry| ObjectId {
                authority: authority.authority.clone(),
                object: ObjectRef::new(entry.kind.as_str(), entry.object.as_str()),
            })
            .collect();
        let conflicts = authority
            .physical
            .iter()
            .map(|member| format!("bigip-member:{}", member.physical_id))
            .chain(std::iter::once(authority.authority.clone()))
            .collect();
        let footprint = Footprint {
            representation: "bigip/manual-config-sync@1".into(),
            material,
            changes,
            references: BTreeSet::new(),
            tenants: BTreeSet::new(),
            conflicts,
            required_facets: [(Facet::Running, CONFIG_SYNC_CONVERGENCE.into())].into(),
        };
        Ok(Self {
            name,
            slot,
            owner,
            authority,
            intent,
            delta,
            footprint,
            stage: None,
        })
    }

    /// Create a separate convergence effect using the pending revision that
    /// the original writer attempt actually staged.
    ///
    /// # Errors
    /// The group, writer, or complete delta cannot be bound to the review.
    pub fn from_staged_revision(
        name: String,
        slot: String,
        staged: StagedNativeRevision,
    ) -> Result<Self, Problem> {
        if staged.digest()? != staged.receipt {
            return Err(scope());
        }
        let mut review = Self::new(
            name,
            slot,
            staged.owner,
            staged.authority,
            staged.intent,
            staged.delta,
        )?;
        review.footprint.references = std::mem::take(&mut review.footprint.changes);
        review.footprint.changes.insert(ObjectId::new(
            &review.authority.authority,
            "cm/device-group",
            &review.intent.target.group,
        ));
        review.footprint.material = Digest::of(
            "estate.reviewed-staged-config-sync",
            &(review.footprint.material, &staged.stage, staged.receipt),
        )
        .map_err(|_| scope())?;
        review.stage = Some((staged.stage, staged.receipt));
        Ok(review)
    }

    fn matches_stage<'a>(
        &self,
        class: UnitClass,
        mut dependencies: impl Iterator<Item = &'a Dependency>,
    ) -> bool {
        match &self.stage {
            Some((stage, _)) => class == UnitClass::Converge && dependencies.any(|dependency| {
                matches!(dependency, Dependency::Consumes { producer, output, .. } if producer == stage && output == STAGED_REVISION)
            }),
            None => !matches!(class, UnitClass::Stage | UnitClass::Converge | UnitClass::Publication),
        }
    }

    /// Lower the reviewed group effect as one unit of the same selected graph.
    ///
    /// # Errors
    /// The declaration names a different unit, owner, placement or output.
    pub fn footprint(
        &self,
        declaration: &Declaration,
        authority: Option<&AuthorityStamp>,
    ) -> Result<Footprint, Unsupported> {
        if declaration.name != self.name
            || declaration.owner != self.owner
            || !matches!(&declaration.target, Target::Device { slot } if slot == &self.slot)
            || authority != Some(&self.authority)
            || !self.matches_stage(
                declaration.class,
                declaration.dependencies.iter().map(|(edge, _)| edge),
            )
            || declaration
                .outputs
                .keys()
                .any(|name| name != CONFIG_SYNC_CONVERGENCE)
        {
            return Err(Unsupported {
                capability: "guarded ConfigSync on its exact selected authority".into(),
            });
        }
        Ok(self.footprint.clone())
    }
}

struct Route {
    review: ReviewedConfigSync,
    class: UnitClass,
    emits_convergence: bool,
}

/// Executes reviewed group pushes through the SDK's durable group journal.
/// Recovery uses the separate inspection route for the original attempt.
pub struct ConfigSyncExecutor<E> {
    estate: Estate,
    evidence: E,
    routes: BTreeMap<Digest, Route>,
}

impl<E> fmt::Debug for ConfigSyncExecutor<E> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ConfigSyncExecutor")
            .field("effects", &self.routes.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl<E> ConfigSyncExecutor<E> {
    /// Use the configured SDK routes and independent authority evidence.
    #[must_use]
    pub const fn open(estate: Estate, evidence: E) -> Self {
        Self {
            estate,
            evidence,
            routes: BTreeMap::new(),
        }
    }

    /// Attach the exact group review to its immutable graph unit.
    ///
    /// # Errors
    /// The review differs from the graph, or an effect is registered twice.
    pub fn register(&mut self, graph: &Graph, review: ReviewedConfigSync) -> Result<(), Problem> {
        let unit = graph
            .units()
            .get(&review.name)
            .filter(|unit| {
                unit.footprint == review.footprint
                    && unit.authority.as_ref() == Some(&review.authority)
                    && unit.key.owner == review.owner
                    && review.matches_stage(unit.class, unit.dependencies.keys())
                    && unit
                        .outputs
                        .keys()
                        .all(|name| name == CONFIG_SYNC_CONVERGENCE)
            })
            .ok_or_else(scope)?;
        let effect = graph
            .effect(&review.name)
            .map_err(|_| scope())?
            .ok_or_else(scope)?;
        let std::collections::btree_map::Entry::Vacant(slot) = self.routes.entry(effect) else {
            return Err(scope());
        };
        slot.insert(Route {
            review,
            class: unit.class,
            emits_convergence: unit.outputs.contains_key(CONFIG_SYNC_CONVERGENCE),
        });
        Ok(())
    }
}

impl<E: NativeEvidence> Executor for ConfigSyncExecutor<E> {
    fn qualify(&mut self, call: &Call, work: &Work) -> Result<Qualification, Error> {
        let route = selected(&self.routes, work)?;
        let review = &route.review;
        let (current, readback, facts) = self.evidence.current(call, &review.authority)?;
        if current != review.authority {
            return Err(scope().into());
        }
        let status =
            self.estate
                .qualify_reviewed_config_sync(call, &review.intent, &review.delta)?;
        let evidence = Digest::of(
            "estate.group-dispatch-evidence",
            &(work.exact_effect, readback, status.evidence),
        )
        .map_err(|_| scope())?;
        Ok(Qualification {
            exact_effect: work.exact_effect,
            target_generation: current.target_generation,
            writer_epoch: current.writer_epoch,
            evidence,
            facts,
        })
    }

    fn submit(&mut self, call: &Call, work: &Work, attempt: &Attempt) -> Result<Event, Error> {
        let route = selected(&self.routes, work)?;
        let request = attempt.id.to_string();
        check_attempt(work, attempt)?;
        let result = self.estate.apply_reviewed_config_sync(
            call,
            &request,
            &route.review.intent,
            &route.review.delta,
        );
        match result {
            Ok(record) => observed(route, work, attempt, Some(record)),
            Err(error) if error.problem().delivery == Delivery::NotSent => {
                let proof = Digest::of("estate.group-not-sent", &error.problem().code)
                    .map_err(|_| scope())?;
                event(work, attempt, Outcome::Refused, proof, BTreeMap::new())
            }
            Err(error) => Err(error),
        }
    }

    fn inspect(
        &mut self,
        call: &Call,
        work: &Work,
        attempt: &Attempt,
        task: Option<Digest>,
    ) -> Result<Event, Error> {
        let route = selected(&self.routes, work)?;
        if task.is_some() {
            return Err(scope().into());
        }
        check_attempt(work, attempt)?;
        let record = self.estate.inspect_reviewed_config_sync(
            call,
            &attempt.id.to_string(),
            &route.review.intent,
            &route.review.delta,
        )?;
        observed(route, work, attempt, record)
    }

    fn comparison(
        &mut self,
        call: &Call,
        run: Digest,
        contract: &Contract,
    ) -> Result<Option<Comparison>, Error> {
        self.evidence.comparison(call, run, contract)
    }
}

fn selected<'a>(routes: &'a BTreeMap<Digest, Route>, work: &Work) -> Result<&'a Route, Problem> {
    routes
        .get(&work.exact_effect)
        .filter(|route| {
            route.review.name == work.name
                && route.class == work.class
                && route.review.authority.authority == work.authority
                && route.review.authority.target_generation == work.target_generation
                && route.review.authority.writer_epoch == work.writer_epoch
                && route.review.stage.as_ref().is_none_or(|(_, receipt)| {
                    let mut producers = work
                        .consumes
                        .iter()
                        .filter(|(_, outputs)| outputs.contains(STAGED_REVISION));
                    let bound = producers
                        .next()
                        .and_then(|(producer, _)| work.approved_values.get(producer))
                        .and_then(|outputs| outputs.get(STAGED_REVISION));
                    bound == Some(receipt) && producers.next().is_none()
                })
        })
        .ok_or_else(scope)
}

fn check_attempt(work: &Work, attempt: &Attempt) -> Result<(), Problem> {
    if work.target_generation != attempt.target_generation
        || work.writer_epoch != attempt.writer_epoch
    {
        return Err(scope());
    }
    Ok(())
}

fn observed(
    route: &Route,
    work: &Work,
    attempt: &Attempt,
    record: Option<Record>,
) -> Result<Event, Error> {
    let Some(record) = record else {
        return event(
            work,
            attempt,
            Outcome::InDoubt,
            work.exact_effect,
            BTreeMap::new(),
        );
    };
    if record.intent != route.review.intent
        || record.delta.as_ref() != Some(&route.review.delta)
        || record.id != id_for(&attempt.id.to_string())
    {
        return Err(scope().into());
    }
    let proof = Digest::of("estate.group-receipt", &record).map_err(|_| scope())?;
    let mut outputs = BTreeMap::new();
    let outcome = match record.state {
        State::Attempted | State::Acknowledged => Outcome::InDoubt,
        State::NotSent => Outcome::Refused,
        State::Satisfied => {
            let evidence = record.evidence.ok_or_else(scope)?;
            let checked =
                route.review.intent.target.inspect(|authority, _| {
                    evidence.peers.get(authority).cloned().ok_or_else(scope)
                })?;
            if !checked.converged || evidence != checked {
                return Err(scope().into());
            }
            if route.emits_convergence {
                outputs.insert(
                    CONFIG_SYNC_CONVERGENCE.into(),
                    convergence_receipt(&evidence)?,
                );
            }
            Outcome::Verified
        }
    };
    event(work, attempt, outcome, proof, outputs)
}

fn convergence_receipt(evidence: &Convergence) -> Result<Digest, Problem> {
    Digest::of("estate.group-convergence", evidence).map_err(|_| scope())
}

pub(super) fn check_predecessor(work: &Work, evidence: &Convergence) -> Result<(), Problem> {
    let mut producers = work
        .consumes
        .iter()
        .filter(|(_, outputs)| outputs.contains(CONFIG_SYNC_CONVERGENCE));
    let Some((producer, _)) = producers.next() else {
        return Ok(());
    };
    if !evidence.converged
        || producers.next().is_some()
        || work
            .approved_values
            .get(producer)
            .and_then(|outputs| outputs.get(CONFIG_SYNC_CONVERGENCE))
            != Some(&convergence_receipt(evidence)?)
    {
        return Err(scope());
    }
    Ok(())
}

fn event(
    work: &Work,
    attempt: &Attempt,
    outcome: Outcome,
    evidence: Digest,
    outputs: BTreeMap<String, Digest>,
) -> Result<Event, Error> {
    let id = Digest::of(
        "estate.group-event",
        &(attempt.id, work.exact_effect, outcome, evidence, &outputs),
    )
    .map_err(|_| scope())?;
    Ok(Event {
        id,
        attempt: attempt.id,
        scope: work.exact_effect,
        outcome,
        task: None,
        evidence,
        outputs,
    })
}

fn scope() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.requirements",
        "the group push or its evidence differs from the exact selected estate authority",
    )
}

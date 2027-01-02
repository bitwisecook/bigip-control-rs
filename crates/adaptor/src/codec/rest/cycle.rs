// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Two commit paths of the REST driver that are not a plain transaction: the
//! WAF bulk task, which the [`asm` codec](crate::codec::asm) sends, and the access
//! apply.
//!
//! - An access apply is the generation increment of the profile. It goes in
//!   one REST transaction with the fence, so the fence is the record that
//!   names the attempt. A higher active generation alone never resolves it,
//!   and it is never sent again.

use std::time::Duration;

use bigip_call::clock::{self, Instant};
use bigip_call::{Call, Problem};
use bigip_driver_rest::is_absent;
use bigip_object::ObjectRef;
use bigip_transport::HttpExchange;
use serde_json::json;

use super::RestCodec;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::port::{
    Evidence, Guarantee, Outcome, Proof, Receipt, Recorder, Step, Unit, fence_name, next_check,
};

/// The route of a WAF bulk task: every request for one policy in one task.
pub const WAF_BULK_ROUTE: &str = crate::codec::asm::ROUTE;
/// The route of an access apply: the fence and the generation increment of
/// the profile in one REST transaction.
pub const ACCESS_APPLY_ROUTE: &str = "route:access-apply:1";
/// A unit of a WAF bulk task: the requests for one policy, as REST steps
/// with the path of each entity.
#[must_use]
pub fn waf_bulk_unit(policy: ObjectRef, steps: Vec<Step>) -> Unit {
    crate::codec::asm::bulk_unit(policy, steps)
}

/// A unit of an access apply: the generation increment of the profile,
/// fenced by the profile and its active generation.
#[must_use]
pub fn access_apply_unit(profile: ObjectRef, active: Option<u64>) -> Unit {
    let digest = digest_of(&format!("active {}", active.unwrap_or_default()));
    Unit {
        fence: fence_name(&profile, &digest),
        guard: vec![],
        joined: vec![],
        footprint: vec![profile.to_string()],
        steps: vec![Step::Rest {
            method: "PATCH".into(),
            path: super::object_path(&profile),
            body: json!({"generationAction": "increment"}),
        }],
        key: profile,
        route: ACCESS_APPLY_ROUTE.into(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: active,
        baseline_digest: digest,
        additional_baseline: None,
        expect: vec![],
        needs: vec![],
        operations: vec![],
    }
}

fn digest_of(text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The evidence of a commit that has no readback of fields.
fn bare(revision: Option<u64>, audit: Option<Audit>) -> Evidence {
    Evidence {
        revision,
        digest: None,
        drift: vec![],
        clear: vec![],
        audit,
    }
}

impl<E: HttpExchange> RestCodec<E> {
    /// The active generation of an access profile.
    fn active_generation(&self, call: &Call, profile: &ObjectRef) -> Result<Option<u64>, Problem> {
        match self.driver.get(call, &Self::object_path(profile)) {
            Ok(reply) => Ok(reply["tmGeneration"].as_u64()),
            Err(problem) if is_absent(&problem) => Ok(None),
            Err(problem) => Err(problem),
        }
    }

    /// The marker of stored changes that are not in effect, read after the
    /// time that it needs to show a change: `no`, `yes`, or `None` when it
    /// cannot be read. A `yes` is read again until twice that time.
    fn settled_marker(&self, call: &Call, owner: &ObjectRef) -> Option<&'static str> {
        let settle = crate::cycle::owned_by(&owner.kind).map_or(0, |c| c.settle);
        let wait = Duration::from_secs(settle);
        let end = Instant::now() + wait * 2;
        clock::sleep(wait).ok()?;
        loop {
            let reply = self
                .driver
                .get(call, &format!("{}/stats", Self::object_path(owner)));
            let marker = reply.ok().and_then(|stats| {
                crate::cycle::rest_activation(owner, &json!({}), || Some(stats))
                    .map(|a| a.unapplied)
            });
            match marker {
                Some(bigip_object::Unapplied::No) => return Some("no"),
                Some(bigip_object::Unapplied::Yes) if Instant::now() < end => {
                    clock::sleep(Duration::from_secs(1)).ok()?;
                }
                Some(bigip_object::Unapplied::Yes) => return Some("yes"),
                _ => return None,
            }
        }
    }

    /// Sends the apply in a fenced transaction. The receipt keeps the
    /// active generation from before.
    pub(super) fn apply_submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let before = match self.active_generation(call, &unit.key) {
            Ok(before) => before,
            Err(cause) => {
                return Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause,
                };
            }
        };
        let recorder = ApplyRecorder {
            inner: recorder,
            owner: &unit.key,
            before,
        };
        let outcome = self.transaction_submit(call, unit, run, attempt, &recorder);
        self.apply_checked(call, unit, before, outcome)
    }

    /// Resolves an apply by its transaction, then by the fence that names
    /// the attempt. A higher generation alone proves only that some apply
    /// ran.
    pub(super) fn apply_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let (rest, before) = match receipt {
            Some(Receipt::Apply {
                task,
                active_before,
                sent,
                at,
                ..
            }) => (
                task.as_deref()
                    .and_then(|t| t.parse().ok())
                    .map(|transaction| Receipt::Rest {
                        transaction,
                        queue: vec![],
                        commit_sent: *sent,
                        at: *at,
                    }),
                *active_before,
            ),
            _ => (None, None),
        };
        let outcome = self.transaction_resolve(call, unit, run, attempt, rest.as_ref());
        self.apply_checked(call, unit, before, outcome)
    }

    /// Checks the progress of the active generation after a commit that the
    /// fence proves, and puts the apply receipt in an outcome in doubt.
    fn apply_checked(
        &self,
        call: &Call,
        unit: &Unit,
        before: Option<u64>,
        outcome: Outcome,
    ) -> Outcome {
        match outcome {
            Outcome::Committed { attempt, .. } => {
                let current = match self.active_generation(call, &unit.key) {
                    Ok(current) => current,
                    Err(cause) => {
                        return Outcome::InDoubt {
                            receipt: None,
                            next_check: next_check(),
                            cause,
                        };
                    }
                };
                let progressed = current.unwrap_or_default() > before.unwrap_or_default();
                let marker = self.settled_marker(call, &unit.key);
                let show = |g: Option<u64>| g.map_or_else(|| "none".into(), |g| g.to_string());
                let audit = Audit {
                    key: unit.key.clone(),
                    attempt: attempt.clone(),
                    // The fence names this attempt, and it commits with the
                    // increment in one transaction: no progress means the
                    // device did not do what the commit said.
                    verdict: if progressed {
                        Verdict::Committed
                    } else {
                        Verdict::Integrity
                    },
                    source: "rest".into(),
                    revision: current,
                    fence_generation: None,
                    fields: vec![
                        FieldAudit {
                            path: format!("{}.active-generation", unit.key),
                            baseline: show(before),
                            after: format!("> {}", show(before)),
                            current: show(current),
                            standing: if progressed {
                                Standing::After
                            } else {
                                Standing::Other
                            },
                        },
                        // Nothing is pending after the apply. A change of another
                        // writer after the apply shows here as drift.
                        FieldAudit {
                            path: format!("{}.unapplied", unit.key),
                            baseline: "-".into(),
                            after: "no".into(),
                            current: marker.unwrap_or("unknown").to_owned(),
                            standing: if marker == Some("no") {
                                Standing::After
                            } else {
                                Standing::Other
                            },
                        },
                    ],
                };
                Outcome::Committed {
                    attempt,
                    readback: bare(current, Some(audit)),
                }
            }
            Outcome::InDoubt {
                receipt:
                    Some(Receipt::Rest {
                        transaction,
                        commit_sent,
                        at,
                        ..
                    }),
                next_check,
                cause,
            } => Outcome::InDoubt {
                receipt: Some(apply_receipt(
                    &unit.key,
                    transaction,
                    before,
                    commit_sent,
                    at,
                )),
                next_check,
                cause,
            },
            other => other,
        }
    }
}

fn apply_receipt(
    owner: &ObjectRef,
    transaction: u64,
    before: Option<u64>,
    sent: bool,
    at: Option<u64>,
) -> Receipt {
    Receipt::Apply {
        owner: owner.clone(),
        task: Some(transaction.to_string()),
        active_before: before,
        sent,
        at,
    }
}

/// Records the receipt of the transaction as the receipt of the apply.
struct ApplyRecorder<'a> {
    inner: &'a dyn Recorder,
    owner: &'a ObjectRef,
    before: Option<u64>,
}

impl Recorder for ApplyRecorder<'_> {
    fn receipt(&self, attempt: &str, receipt: &Receipt) -> Result<(), Problem> {
        match receipt {
            Receipt::Rest {
                transaction,
                commit_sent,
                at,
                ..
            } => self.inner.receipt(
                attempt,
                &apply_receipt(self.owner, *transaction, self.before, *commit_sent, *at),
            ),
            other => self.inner.receipt(attempt, other),
        }
    }
}

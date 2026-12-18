// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Two commit paths of the REST driver that are not a plain transaction: the
//! WAF bulk task and the access apply.
//!
//! - A WAF bulk task carries every request for one policy, and the service
//!   rolls back the whole task when one request fails. The service ignores a
//!   task ID from the client, but it keeps the query of each command. So the
//!   first command carries the attempt as its mark, and a task whose reply
//!   was lost is found by that mark. The task is the receipt: completed
//!   means committed, failure means refused.
//! - An access apply is the generation increment of the profile. It goes in
//!   one REST transaction with the fence, so the fence is the record that
//!   names the attempt. A higher active generation alone never resolves it,
//!   and it is never sent again.

use std::time::{Duration, Instant};

use bigip_call::{Call, Class, Delivery, Problem, RetryClass};
use bigip_object::ObjectRef;
use bigip_transport::{HttpExchange, HttpRequest};
use serde_json::{Value as Json, json};

use super::RestCodec;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::port::{
    Evidence, Guarantee, Outcome, Proof, Receipt, Recorder, Step, Unit, fence_name, next_check,
};

/// The route of a WAF bulk task: every request for one policy in one task.
pub const WAF_BULK_ROUTE: &str = "route:waf-bulk:1";
/// The route of an access apply: the fence and the generation increment of
/// the profile in one REST transaction.
pub const ACCESS_APPLY_ROUTE: &str = "route:access-apply:1";
/// The collection of WAF bulk tasks.
const BULK_PATH: &str = "/mgmt/tm/asm/tasks/bulk";
/// The query names of the mark on the first command of a bulk task.
const UNIT_MARK: &str = "bigip_unit";
const ATTEMPT_MARK: &str = "bigip_attempt";
/// How long `submit` follows a bulk task before it leaves it in doubt.
const FOLLOW: Duration = Duration::from_secs(60);

/// A unit of a WAF bulk task: the requests for one policy, as REST steps
/// with the path of each entity.
#[must_use]
pub fn waf_bulk_unit(policy: ObjectRef, steps: Vec<Step>) -> Unit {
    let digest = digest_of(
        &steps
            .iter()
            .map(Step::native)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    Unit {
        fence: fence_name(&policy, &digest),
        footprint: vec![policy.to_string()],
        key: policy,
        route: WAF_BULK_ROUTE.into(),
        guarantee: Guarantee::Atomic,
        baseline: None,
        baseline_digest: digest,
        steps,
        expect: vec![],
        needs: vec![],
        operations: vec![],
    }
}

/// A unit of an access apply: the generation increment of the profile,
/// fenced by the profile and its active generation.
#[must_use]
pub fn access_apply_unit(profile: ObjectRef, active: Option<u64>) -> Unit {
    let digest = digest_of(&format!("active {}", active.unwrap_or_default()));
    Unit {
        fence: fence_name(&profile, &digest),
        footprint: vec![profile.to_string()],
        steps: vec![Step::Rest {
            method: "PATCH".into(),
            path: super::object_path(&profile),
            body: json!({"generationAction": "increment"}),
        }],
        key: profile,
        route: ACCESS_APPLY_ROUTE.into(),
        guarantee: Guarantee::AtomicFenced,
        baseline: active,
        baseline_digest: digest,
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
    /// The commands of a bulk task, with the mark on the first.
    fn bulk_commands(unit: &Unit, attempt: &str) -> Result<Vec<Json>, Problem> {
        unit.steps
            .iter()
            .enumerate()
            .map(|(index, step)| match step {
                Step::Rest { method, path, body } => {
                    let uri = if index == 0 {
                        let join = if path.contains('?') { '&' } else { '?' };
                        format!(
                            "{path}{join}{UNIT_MARK}={}&{ATTEMPT_MARK}={attempt}",
                            unit.fence
                        )
                    } else {
                        path.clone()
                    };
                    let mut command = json!({"method": method, "uri": uri});
                    if !body.is_null() {
                        command["body"] = body.clone();
                    }
                    Ok(command)
                }
                _ => Err(Problem::new(
                    Class::Invalid,
                    "bigip.units.step",
                    "a WAF bulk task carries only REST steps",
                )),
            })
            .collect()
    }

    /// Sends the bulk task one time and follows it.
    pub(super) fn bulk_submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_committed = |cause: Problem| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        let commands = match Self::bulk_commands(unit, attempt) {
            Ok(commands) => commands,
            Err(cause) => return not_committed(cause),
        };
        if unit.steps.is_empty() {
            return not_committed(Problem::new(
                Class::Invalid,
                "bigip.units.empty",
                "a WAF bulk task needs a request",
            ));
        }
        // The receipt says the task may go out before it does: a lost reply
        // then goes to `resolve`, which finds the task by its mark.
        let mut receipt = Receipt::WafBulk {
            task: String::new(),
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return not_committed(cause);
        }
        let body = json!({"isTransaction": true, "commands": commands}).to_string();
        let request = HttpRequest::new("POST", BULK_PATH).json(&body);
        let task = match self.driver.send(call, &request, RetryClass::Once) {
            Ok(reply) => reply,
            Err(cause) if cause.delivery == Delivery::NotSent => return not_committed(cause),
            Err(cause) if cause.delivery == Delivery::MaybeDelivered => {
                return Outcome::InDoubt {
                    receipt: Some(receipt),
                    next_check: next_check(),
                    cause,
                };
            }
            Err(problem) => {
                return Outcome::Refused {
                    step: None,
                    problem,
                };
            }
        };
        let id = task["id"].as_str().unwrap_or_default().to_owned();
        receipt = Receipt::WafBulk {
            task: id.clone(),
            sent: true,
        };
        let _ = recorder.receipt(attempt, &receipt);
        let started = Instant::now();
        let mut task = task;
        loop {
            if let Some(outcome) = Self::bulk_settled(unit, attempt, &task) {
                return outcome;
            }
            if started.elapsed() > FOLLOW || call.check().is_err() {
                return Outcome::InDoubt {
                    receipt: Some(receipt),
                    next_check: next_check(),
                    cause: Problem::new(
                        Class::Unavailable,
                        "bigip.waf.bulk-running",
                        "the bulk task did not end in time",
                    )
                    .delivered(Delivery::Answered),
                };
            }
            std::thread::sleep(Duration::from_millis(500));
            task = match self.driver.get(call, &format!("{BULK_PATH}/{id}")) {
                Ok(task) => task,
                Err(cause) => {
                    return Outcome::InDoubt {
                        receipt: Some(receipt),
                        next_check: next_check(),
                        cause,
                    };
                }
            };
        }
    }

    /// The outcome of a bulk task that ended, or `None` while it runs.
    fn bulk_settled(unit: &Unit, attempt: &str, task: &Json) -> Option<Outcome> {
        match task["status"].as_str() {
            Some("COMPLETED") => Some(Outcome::Committed {
                attempt: attempt.into(),
                readback: bare(None, None),
            }),
            Some("FAILURE") => {
                let errors: Vec<&str> = task["errors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Json::as_str)
                    .collect();
                Some(Outcome::Refused {
                    step: None,
                    problem: Problem::new(
                        Class::Refused,
                        "bigip.waf.bulk-failed",
                        if errors.is_empty() {
                            "the bulk task failed, and the service rolled it back".to_owned()
                        } else {
                            errors.join("; ")
                        },
                    )
                    .target(unit.key.to_string())
                    .delivered(Delivery::Answered),
                })
            }
            _ => None,
        }
    }

    /// The bulk tasks whose first command carries the mark of the unit, and
    /// of the attempt where one is given.
    fn bulk_marked(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: Option<&str>,
    ) -> Result<Vec<Json>, Problem> {
        let tasks = self.driver.get(call, BULK_PATH)?;
        let unit_mark = format!("{UNIT_MARK}={}", unit.fence);
        Ok(tasks["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|task| {
                let uri = task["commands"][0]["uri"].as_str().unwrap_or_default();
                let query = uri.split_once('?').map_or("", |(_, q)| q);
                let mut pairs = query.split('&');
                pairs.clone().any(|p| p == unit_mark)
                    && attempt.is_none_or(|a| pairs.any(|p| p == format!("{ATTEMPT_MARK}={a}")))
            })
            .cloned()
            .collect())
    }

    /// Resolves a bulk task by its ID, or by its mark when the reply that
    /// gave the ID was lost. It never sends the task again.
    pub(super) fn bulk_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(Receipt::WafBulk { task, sent: true }) = receipt else {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.attempt.not-sent",
                    "the bulk task was not sent",
                ),
            };
        };
        let in_doubt = |cause: Problem| Outcome::InDoubt {
            receipt: receipt.cloned(),
            next_check: next_check(),
            cause,
        };
        let found = if task.is_empty() {
            Err(Problem::new(
                Class::NotFound,
                "bigip.waf.bulk-unknown",
                "no task ID",
            ))
        } else {
            self.driver.get(call, &format!("{BULK_PATH}/{task}"))
        };
        let found = match found {
            Ok(task) => Some(task),
            Err(problem) if problem.class == Class::NotFound => {
                match self.bulk_marked(call, unit, Some(attempt)) {
                    Ok(mut tasks) => tasks.pop(),
                    Err(cause) => return in_doubt(cause),
                }
            }
            Err(cause) => return in_doubt(cause),
        };
        match found
            .as_ref()
            .and_then(|t| Self::bulk_settled(unit, attempt, t))
        {
            Some(outcome) => outcome,
            None => in_doubt(
                Problem::new(
                    Class::Unavailable,
                    if found.is_some() {
                        "bigip.waf.bulk-running"
                    } else {
                        "bigip.waf.bulk-unknown"
                    },
                    if found.is_some() {
                        "the bulk task has not ended"
                    } else {
                        "no bulk task carries the mark of the attempt"
                    },
                )
                .delivered(Delivery::MaybeDelivered),
            ),
        }
    }

    /// Deletes each ended bulk task of the unit. The service keeps a task
    /// until a client deletes it.
    pub(super) fn bulk_release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        for task in self.bulk_marked(call, unit, None)? {
            if !matches!(task["status"].as_str(), Some("COMPLETED" | "FAILURE")) {
                continue;
            }
            let id = task["id"].as_str().unwrap_or_default();
            let request = HttpRequest::new("DELETE", format!("{BULK_PATH}/{id}"));
            match self.driver.send(call, &request, RetryClass::Idempotent) {
                Err(problem) if problem.class != Class::NotFound => return Err(problem),
                _ => {}
            }
        }
        Ok(())
    }

    /// The active generation of an access profile.
    fn active_generation(&self, call: &Call, profile: &ObjectRef) -> Result<Option<u64>, Problem> {
        match self.driver.get(call, &Self::object_path(profile)) {
            Ok(reply) => Ok(reply["tmGeneration"].as_u64()),
            Err(problem) if problem.class == Class::NotFound => Ok(None),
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
        std::thread::sleep(wait);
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
                    std::thread::sleep(Duration::from_secs(1));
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
                ..
            }) => (
                task.as_deref()
                    .and_then(|t| t.parse().ok())
                    .map(|transaction| Receipt::Rest {
                        transaction,
                        queue: vec![],
                        commit_sent: *sent,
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
                        ..
                    }),
                next_check,
                cause,
            } => Outcome::InDoubt {
                receipt: Some(apply_receipt(&unit.key, transaction, before, commit_sent)),
                next_check,
                cause,
            },
            other => other,
        }
    }
}

fn apply_receipt(owner: &ObjectRef, transaction: u64, before: Option<u64>, sent: bool) -> Receipt {
    Receipt::Apply {
        owner: owner.clone(),
        task: Some(transaction.to_string()),
        active_before: before,
        sent,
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
                ..
            } => self.inner.receipt(
                attempt,
                &apply_receipt(self.owner, *transaction, self.before, *commit_sent),
            ),
            other => self.inner.receipt(attempt, other),
        }
    }
}

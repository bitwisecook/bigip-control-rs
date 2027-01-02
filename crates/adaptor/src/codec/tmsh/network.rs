// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The one-command path for management DNS and NTP.

use bigip_call::{Call, Class, Delivery, Problem, RetryClass};
use bigip_conf_tree::tmsh;
use bigip_object::{Input, ObjectRef};
use bigip_planner::baseline::network::{self as model, Service};
use bigip_transport::{TmshCarrier, TmshRequest};

use super::TmshCodec;
use crate::audit::{Settled, Verdict, audit};
use crate::port::{
    ChangeSet, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit, baseline_digest,
    expect, next_check,
};
use crate::{Batch, Native, Read};

fn incomplete(message: &str) -> Problem {
    Problem::new(Class::Stale, "bigip.preview.incomplete-baseline", message)
}

fn settings(service: Service, text: &str) -> Result<Input, Problem> {
    let (stanzas, complete) = tmsh::stanzas(text);
    let [stanza] = stanzas.as_slice() else {
        return Err(incomplete(
            "the management singleton needs one complete native stanza",
        ));
    };
    if !complete || stanza.header != format!("sys {}", service.name()) {
        return Err(incomplete(
            "the management singleton has an incomplete or unexpected stanza",
        ));
    }
    let rows = tmsh::settings(&stanza.body);
    let mut input = Input::new(model::KIND, &format!("/{}", service.name()));
    for &field in service.fields() {
        let mut matches = rows.iter().filter(|row| row.key == field);
        let value = matches.next().filter(|_| matches.next().is_none());
        let words = value.and_then(|row| {
            let raw = row.value.trim();
            if raw == "none" {
                return Some(Vec::new());
            }
            Some(tmsh::words(raw.strip_prefix('{')?.strip_suffix('}')?))
        });
        if let Some(words) = words
            && let Ok(value) = service.normalize(field, &words)
        {
            input.words.insert(field.into(), value.into());
        } else {
            input.not_given.insert(field.into());
        }
    }
    Ok(input)
}

fn command(service: Service, lists: &[(&str, &str)]) -> Step {
    use std::fmt::Write as _;
    let mut command = format!("modify /sys {}", service.name());
    for (field, values) in lists {
        if values.is_empty() {
            write!(command, " {field} none").expect("String writes cannot fail");
        } else {
            // Each word was validated by the planner. The lists only contain
            // canonical IP literals and DNS labels.
            write!(command, " {field} replace-all-with {{ {values} }}")
                .expect("String writes cannot fail");
        }
    }
    Step::Tmsh { command }
}

pub(super) fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    let model::Replacements { service, lists } = model::replacements(&change.operations)?;
    let key = service.key();
    let baseline = change
        .baselines
        .iter()
        .find(|baseline| baseline.key == key)
        .ok_or_else(|| incomplete("management networking has no reviewed baseline"))?;
    Ok(vec![Unit {
        key,
        route: model::ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: baseline.provenance.revision,
        baseline_digest: baseline_digest(baseline),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![command(service, &lists)],
        footprint: lists
            .iter()
            .map(|(field, _)| format!("device.management.{}.{field}", service.name()))
            .collect(),
        expect: change.operations.iter().map(expect).collect(),
        needs: vec![Need {
            kind: model::KIND.into(),
            operation: format!("configure-{}", service.name()),
            route: model::ROUTE.into(),
        }],
        operations: change.operations.clone(),
    }])
}

fn checked_step(unit: &Unit) -> Result<Step, Problem> {
    let model::Replacements { service, lists } = model::replacements(&unit.operations)?;
    let step = command(service, &lists);
    if unit.key != service.key()
        || !unit.guard.is_empty()
        || !unit.joined.is_empty()
        || unit.steps != [step.clone()]
        || unit.expect != unit.operations.iter().map(expect).collect::<Vec<_>>()
    {
        return Err(incomplete(
            "the management networking unit does not match the reviewed lists",
        ));
    }
    Ok(step)
}

fn pending(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.commit.unknown", message)
}

fn in_doubt(receipt: &Receipt, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        next_check: next_check(),
        receipt: Some(receipt.clone()),
        cause: cause.delivered(Delivery::MaybeDelivered),
    }
}

impl<C: TmshCarrier> TmshCodec<C> {
    fn require_network_connection(&self) -> Result<(), Problem> {
        if self.driver.carrier().protects_replies() {
            return Ok(());
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.connection.carrier",
            "management DNS and NTP require a protected connection",
        ))
    }

    pub(super) fn read_network_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        self.require_network_connection()?;
        let service =
            Service::from_key(key).ok_or_else(|| incomplete("unknown management singleton"))?;
        let request = TmshRequest {
            command: Some(format!("list /sys {} all-properties", service.name())),
            input: None,
            secret: false,
        };
        let reply = self
            .driver
            .run(call, &request, crate::steps::TMSH_READ.class)
            .map_err(|error| {
                // An include directive can contain material outside the reviewed fields.
                Problem::new(
                    error.class,
                    "bigip.driver.raised",
                    "the management singleton could not be read",
                )
                .delivered(error.delivery)
            })?;
        batch.inputs.push(Native {
            input: settings(service, &reply.stdout)?,
            revision: None,
        });
        Ok(())
    }

    pub(super) fn submit_network(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_sent = |cause| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        if let Some(refused) = crate::port::unguarded(unit) {
            return refused;
        }
        let command = match checked_step(unit)
            .and_then(|step| self.require_network_connection().map(|()| step))
        {
            Ok(Step::Tmsh { command }) => command,
            Ok(_) => {
                return not_sent(incomplete(
                    "the management networking unit has no tmsh command",
                ));
            }
            Err(cause) => return not_sent(cause),
        };
        let current = match crate::read_codec(
            call,
            "management-network",
            self,
            &Read::keys([unit.key.clone()]),
        ) {
            Ok(view) => view,
            Err(cause) => return not_sent(cause),
        };
        if current
            .observation(&unit.key)
            .is_none_or(|object| baseline_digest(object) != unit.baseline_digest)
        {
            return Outcome::NotCommitted {
                proof: Proof::Stale,
                cause: Problem::new(
                    Class::Stale,
                    "bigip.preview.changed",
                    "the management lists changed before submission",
                ),
            };
        }
        let receipt = Receipt::Single {
            step: 1,
            sent: true,
        };
        if let Err(cause) = call
            .check()
            .and_then(|()| recorder.receipt(attempt, &receipt))
        {
            return not_sent(cause);
        }
        let request = TmshRequest {
            command: Some(command),
            input: None,
            secret: false,
        };
        match self.driver.run(call, &request, RetryClass::Once) {
            Ok(reply) if reply.exit == Some(0) && reply.stdout.trim().is_empty() => {}
            Ok(_) => {
                return in_doubt(
                    &receipt,
                    pending("tmsh did not give the expected management acknowledgement"),
                );
            }
            Err(cause) if cause.delivery == Delivery::NotSent => return not_sent(cause),
            Err(cause) => return in_doubt(&receipt, cause),
        }
        let acknowledged = Receipt::Single {
            step: 2,
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &acknowledged) {
            return in_doubt(&receipt, cause);
        }
        self.resolve_network(call, unit, attempt, Some(&acknowledged))
    }

    pub(super) fn resolve_network(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(receipt) = receipt.filter(|receipt| receipt.sent()) else {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.attempt.not-sent",
                    "the management command was not sent",
                ),
            };
        };
        if let Err(cause) = checked_step(unit).and_then(|_| self.require_network_connection()) {
            return in_doubt(receipt, cause);
        }
        let Receipt::Single {
            step: step @ (1 | 2),
            ..
        } = receipt
        else {
            return in_doubt(
                receipt,
                pending("the management receipt has an unexpected shape"),
            );
        };
        match audit(self, call, unit, attempt, Settled::Unfenced) {
            Outcome::Committed {
                attempt,
                mut readback,
            } if readback.drift.is_empty() => {
                if let Some(audit) = &mut readback.audit {
                    audit.verdict = if *step == 2 {
                        Verdict::Incomplete
                    } else {
                        Verdict::Satisfied
                    };
                }
                if *step == 2 {
                    Outcome::Committed { attempt, readback }
                } else {
                    Outcome::Satisfied { readback }
                }
            }
            Outcome::InDoubt { cause, .. } => in_doubt(receipt, cause),
            _ => in_doubt(
                receipt,
                pending("fresh readback does not establish the reviewed management lists"),
            ),
        }
    }
}

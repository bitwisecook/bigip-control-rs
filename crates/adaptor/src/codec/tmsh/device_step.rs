// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One-send execution shared by the typed device steps.
//!
//! The receipt names the appliance before the command goes out. Recovery
//! reads the state again on that appliance and never sends the command.

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem, RetryClass};
use bigip_object::{Input, ObjectRef, Value};
use bigip_planner::baseline::network_objects::NetworkObject;
use bigip_planner::baseline::step::{self, DeviceStep, Review, incomplete};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

use super::TmshCodec;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::port::{
    ChangeSet, Evidence, Expect, Expected, Guarantee, Need, Outcome, Proof, Receipt, Recorder,
    Step, Unit, baseline_digest, next_check,
};
use crate::{Batch, Native, Read};

const BEFORE: &str = "reviewed-state";

/// The native form of a device step.
pub(super) trait NativeStep: DeviceStep {
    /// The name of the step in reads and audits.
    const NAME: &'static str;

    /// The operation of the capability record.
    fn operation(&self) -> String;

    /// The device scope that the step writes.
    fn footprint(&self) -> String;

    /// The command from the reviewed state. It holds no secret.
    fn command(&self, before: &Self::State) -> Result<String, Problem>;

    /// Reads the state of the key.
    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Self::State, Problem>;

    /// Sends the command once.
    fn send<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
        call: &Call,
        command: String,
    ) -> Result<TmshReply, Problem> {
        codec.driver.run(
            call,
            &TmshRequest {
                command: Some(command),
                input: None,
                secret: false,
            },
            RetryClass::Once,
        )
    }
}

fn not_sent(cause: Problem) -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    }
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

fn build<S: NativeStep>(change: &ChangeSet) -> Result<Unit, Problem> {
    let request: S = step::from_operations(&change.operations)?;
    let key = request.key();
    let baseline = change
        .baselines
        .iter()
        .find(|baseline| baseline.key == key)
        .ok_or_else(|| incomplete("the device step has no reviewed state"))?;
    let before = step::observed::<S>(&key, baseline)
        .ok_or_else(|| incomplete("the device step has no usable reviewed state"))?;
    if request.review(&before)? == Review::Satisfied {
        return Err(incomplete("the reviewed state needs no change"));
    }
    Ok(Unit {
        key: key.clone(),
        route: S::ROUTE.into(),
        guarantee: Guarantee::PerStep,
        baseline: None,
        baseline_digest: baseline_digest(baseline),
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![Step::Tmsh {
            command: request.command(&before)?,
        }],
        footprint: vec![request.footprint()],
        expect: vec![Expect {
            target: key,
            field: Some(BEFORE.into()),
            expected: Expected::Value(Value::Text(serde_json::json!(before).to_string().into())),
        }],
        needs: vec![Need {
            kind: S::KIND.into(),
            operation: request.operation(),
            route: S::ROUTE.into(),
        }],
        operations: change.operations.clone(),
    })
}

fn decode<S: NativeStep>(unit: &Unit) -> Result<(S, S::State, String), Problem> {
    let invalid = || incomplete("the device step does not match its reviewed state");
    let request: S = step::from_operations(&unit.operations)?;
    let [
        Expect {
            target,
            field,
            expected: Expected::Value(Value::Text(text)),
        },
    ] = unit.expect.as_slice()
    else {
        return Err(invalid());
    };
    let before: S::State = serde_json::from_str(text).map_err(|_| invalid())?;
    let command = request.command(&before)?;
    if unit.key != request.key()
        || *target != unit.key
        || field.as_deref() != Some(BEFORE)
        || !unit.guard.is_empty()
        || !unit.joined.is_empty()
        || request.review(&before)? == Review::Satisfied
        || unit.steps
            != [Step::Tmsh {
                command: command.clone(),
            }]
    {
        return Err(invalid());
    }
    Ok((request, before, command))
}

pub(super) fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    Ok(vec![build::<NetworkObject>(change)?])
}

impl<C: TmshCarrier> TmshCodec<C> {
    fn require_step_connection(&self) -> Result<(), Problem> {
        if self.driver.carrier().protects_replies() {
            return Ok(());
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.connection.carrier",
            "a device step needs a protected management connection",
        ))
    }

    pub(super) fn read_step_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        self.require_step_connection()?;
        let state = serde_json::json!(NetworkObject::read(self, call, key)?);
        let mut input = Input::new(key.kind.clone(), key.name.as_deref().unwrap_or_default());
        input
            .words
            .insert(step::STATE.into(), state.to_string().into());
        batch.inputs.push(Native {
            input,
            revision: None,
        });
        Ok(())
    }

    pub(super) fn submit_step(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        self.submit_as::<NetworkObject>(call, unit, attempt, recorder)
    }

    pub(super) fn resolve_step(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        self.resolve_as::<NetworkObject>(call, unit, attempt, receipt)
    }

    /// The digest and the state of the key, from one read.
    fn step_state<S: NativeStep>(
        &self,
        call: &Call,
        unit: &Unit,
    ) -> Result<(String, S::State), Problem> {
        let view = crate::read_codec(call, S::NAME, self, &Read::keys([unit.key.clone()]))?;
        view.observation(&unit.key)
            .and_then(|now| Some((baseline_digest(now), step::observed::<S>(&unit.key, now)?)))
            .ok_or_else(|| incomplete("the device step could not read its state"))
    }

    fn submit_as<S: NativeStep>(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        if let Some(refused) = crate::port::unguarded(unit) {
            return refused;
        }
        let checked = decode::<S>(unit).and_then(|(request, _, command)| {
            self.require_step_connection()?;
            let device = self.step_device(call)?;
            Ok((request, command, device))
        });
        let (request, command, device) = match checked {
            Ok(checked) => checked,
            Err(cause) => return not_sent(cause),
        };
        match self.step_state::<S>(call, unit) {
            Ok((digest, _)) if digest == unit.baseline_digest => {}
            Ok(_) => {
                return Outcome::NotCommitted {
                    proof: Proof::Stale,
                    cause: Problem::new(
                        Class::Stale,
                        "bigip.preview.changed",
                        "the reviewed device state changed before submission",
                    ),
                };
            }
            Err(cause) => return not_sent(cause),
        }
        let possible = Receipt::DeviceStep {
            device: Some(device.clone()),
            acknowledged: false,
        };
        if let Err(cause) = self
            .verify_step_device(call, &device)
            .and_then(|()| call.check())
            .and_then(|()| recorder.receipt(attempt, &possible))
        {
            return not_sent(cause);
        }
        match request.send(self, call, command) {
            Ok(reply) if reply.exit == Some(0) && reply.stdout.trim().is_empty() => {}
            Ok(_) => {
                return in_doubt(
                    &possible,
                    pending("tmsh did not give the expected acknowledgement"),
                );
            }
            Err(cause) if cause.delivery == Delivery::NotSent => return not_sent(cause),
            Err(cause) => return self.step_refusal::<S>(call, unit, &device, &possible, cause),
        }
        let acknowledged = Receipt::DeviceStep {
            device: Some(device),
            acknowledged: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &acknowledged) {
            return in_doubt(&possible, cause);
        }
        self.resolve_as::<S>(call, unit, attempt, Some(&acknowledged))
    }

    /// An answered refusal settles only when the same appliance still has
    /// the reviewed state.
    fn step_refusal<S: NativeStep>(
        &self,
        call: &Call,
        unit: &Unit,
        device: &DeviceIdentity,
        receipt: &Receipt,
        cause: Problem,
    ) -> Outcome {
        let unchanged = cause.delivery == Delivery::Answered
            && self
                .step_state::<S>(call, unit)
                .is_ok_and(|(digest, _)| digest == unit.baseline_digest)
            && self.verify_step_device(call, device).is_ok();
        if unchanged {
            Outcome::Refused {
                step: Some(0),
                problem: cause,
            }
        } else {
            in_doubt(receipt, cause)
        }
    }

    fn resolve_as<S: NativeStep>(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(receipt) = receipt.filter(|receipt| receipt.sent()) else {
            return not_sent(Problem::new(
                Class::Unavailable,
                "bigip.attempt.not-sent",
                "the device command was not sent",
            ));
        };
        let Receipt::DeviceStep {
            device: Some(device),
            acknowledged,
        } = receipt
        else {
            return in_doubt(
                receipt,
                pending("the receipt does not name the appliance of the command"),
            );
        };
        match self.step_result::<S>(call, unit, attempt, device, *acknowledged) {
            Ok(readback) if *acknowledged => Outcome::Committed {
                attempt: attempt.into(),
                readback,
            },
            Ok(readback) => Outcome::Satisfied { readback },
            Err(cause) => in_doubt(receipt, cause),
        }
    }

    fn step_result<S: NativeStep>(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        device: &DeviceIdentity,
        acknowledged: bool,
    ) -> Result<Evidence, Problem> {
        let (request, before, _) = decode::<S>(unit)?;
        self.require_step_connection()?;
        self.verify_step_device(call, device)?;
        let (digest, now) = self.step_state::<S>(call, unit)?;
        self.verify_step_device(call, device)?;
        if request.review(&now)? != Review::Satisfied {
            return Err(pending("the device does not yet show the reviewed state"));
        }
        let current = serde_json::json!(now).to_string();
        Ok(Evidence {
            revision: None,
            digest: Some(digest),
            drift: vec![],
            clear: vec![],
            audit: Some(Audit {
                key: unit.key.clone(),
                attempt: attempt.into(),
                verdict: if acknowledged {
                    Verdict::Incomplete
                } else {
                    Verdict::Satisfied
                },
                source: format!("tmsh-{}", S::NAME),
                revision: None,
                fence_generation: None,
                fields: vec![FieldAudit {
                    path: step::STATE.into(),
                    baseline: serde_json::json!(before).to_string(),
                    after: current.clone(),
                    current,
                    standing: Standing::After,
                }],
            }),
        })
    }

    fn step_device(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        self.local_device(call)
    }

    fn verify_step_device(&self, call: &Call, device: &DeviceIdentity) -> Result<(), Problem> {
        if self.step_device(call)? == *device {
            return Ok(());
        }
        Err(Problem::new(
            Class::Integrity,
            "bigip.device.identity-changed",
            "the device step belongs to another appliance or build",
        ))
    }
}

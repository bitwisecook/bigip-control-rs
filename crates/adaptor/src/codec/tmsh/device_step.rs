// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One-send execution shared by the typed device steps.
//!
//! The receipt names the appliance before the command goes out. Recovery
//! reads the state again on that appliance and never sends the command.

use bigip_call::secret::{self, SecretToken};
use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem, RetryClass};
use bigip_driver_tmsh::only_warnings;
use bigip_object::{Input, ObjectRef, Value};
use bigip_planner::baseline::step::{self, DeviceStep, Review, incomplete};
use bigip_planner::baseline::{
    counters, device_groups, failover, file_objects, license, network_objects, traffic_groups,
    trust,
};
use bigip_secrets::zeroize::Zeroizing;
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

use super::TmshCodec;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::port::{
    ChangeSet, Evidence, Expect, Expected, Guarantee, Need, Outcome, Proof, Receipt, Recorder,
    Step, Unit, baseline_digest, next_check,
};
use crate::{Batch, Native, Read};

const BEFORE: &str = "reviewed-state";

/// Evaluates an expression with `$step` as the step type of a kind.
macro_rules! for_step {
    ($kind:expr, $step:ident => $then:expr, else $otherwise:expr) => {
        match $kind {
            network_objects::KIND => {
                type $step = network_objects::NetworkObject;
                $then
            }
            license::KIND => {
                type $step = license::LicenseStep;
                $then
            }
            trust::KIND => {
                type $step = trust::TrustStep;
                $then
            }
            device_groups::KIND => {
                type $step = device_groups::GroupStep;
                $then
            }
            failover::KIND => {
                type $step = failover::FailoverStep;
                $then
            }
            traffic_groups::KIND => {
                type $step = traffic_groups::TrafficGroupStep;
                $then
            }
            counters::KIND => {
                type $step = counters::CounterReset;
                $then
            }
            file_objects::KIND => {
                type $step = file_objects::FileStep;
                $then
            }
            _ => $otherwise,
        }
    };
}

/// The native form of a device step.
pub(super) trait NativeStep: DeviceStep {
    /// The name of the step in reads and audits.
    const NAME: &'static str;

    /// The operation of the capability record.
    fn operation(&self) -> String;

    /// The device scope that the step writes.
    fn footprint(&self) -> String;

    /// The native step from the reviewed state. It names a secret by token.
    fn native(&self, before: &Self::State) -> Result<Step, Problem>;

    /// Reads the state of the key.
    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Self::State, Problem>;

    /// Gets the secret of the step and checks that its carrier protects it,
    /// before the journal records a possible send.
    fn secret<C: TmshCarrier>(
        &self,
        _codec: &TmshCodec<C>,
    ) -> Result<Option<Zeroizing<String>>, Problem> {
        Ok(None)
    }

    /// What the receipt keeps from just before the command, for a step whose
    /// result only a comparison can show.
    fn witness<C: TmshCarrier>(
        &self,
        _codec: &TmshCodec<C>,
        _call: &Call,
    ) -> Result<Option<String>, Problem> {
        Ok(None)
    }

    /// Checks that the step finished, from the states before it and now.
    ///
    /// # Errors
    /// The result is not proved yet.
    fn settled<C: TmshCarrier>(
        &self,
        _codec: &TmshCodec<C>,
        _call: &Call,
        [before, now]: [&Self::State; 2],
        _witness: Option<&str>,
        acknowledged: bool,
    ) -> Result<(), Problem> {
        if self.review(now)? != Review::Satisfied {
            return Err(pending("the device does not yet show the reviewed state"));
        }
        if !acknowledged && !self.proves(before, now) {
            return Err(pending(
                "the device shows the reviewed state, but not that the step finished",
            ));
        }
        Ok(())
    }

    /// Sends the step once. An error of a step with a secret has no text of
    /// the device.
    fn send<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
        call: &Call,
        before: &Self::State,
        _secret: Option<&str>,
    ) -> Result<(), Problem> {
        let Step::Tmsh { command } = self.native(before)? else {
            return Err(incomplete("the device step has no tmsh command"));
        };
        codec.send_step(call, command)
    }
}

/// A tmsh change acknowledges with an empty reply. Some carriers put a status
/// warning in the output.
fn acknowledged(reply: &TmshReply) -> Result<(), Problem> {
    if reply.exit == Some(0) && only_warnings(&reply.stdout) {
        return Ok(());
    }
    Err(pending("tmsh did not give the expected acknowledgement")
        .delivered(Delivery::MaybeDelivered))
}

/// The problem of an exchange with a secret, without any text of the device
/// or of the carrier.
pub(crate) fn redacted(problem: Problem) -> Problem {
    let mut hidden = Problem::new(
        problem.class,
        &problem.code,
        "the device step did not succeed; its text is not shown, because the request has a secret",
    )
    .delivered(problem.delivery);
    hidden.retry = problem.retry;
    hidden.retry_class = problem.retry_class;
    hidden.native.message_id = problem.native.message_id;
    hidden
}

impl<C: TmshCarrier> TmshCodec<C> {
    /// The value of a token as text.
    pub(super) fn step_secret(&self, token: &SecretToken) -> Result<Zeroizing<String>, Problem> {
        let refuse = |reason: &str, message: String| {
            secret::problem(reason, message).delivered(Delivery::NotSent)
        };
        let value = bigip_secrets::resolve(self.resolver()?, token)
            .map_err(|error| refuse(error.reason(), error.to_string()))?;
        value
            .reveal_text()
            .map(|text| Zeroizing::new(text.to_owned()))
            .map_err(|_| {
                refuse(
                    "invalid_value",
                    format!("the value for {token} is not text"),
                )
            })
    }

    /// Sends one tmsh command without a secret.
    pub(super) fn send_step(&self, call: &Call, command: String) -> Result<(), Problem> {
        let request = TmshRequest {
            command: Some(command),
            input: None,
            secret: false,
        };
        acknowledged(&self.driver.run(call, &request, RetryClass::Once)?)
    }

    /// Sends one tmsh command that holds a secret, as input.
    pub(super) fn send_step_secret(
        &self,
        call: &Call,
        command: &Zeroizing<String>,
    ) -> Result<(), Problem> {
        self.driver.protects_input()?;
        let reply = self
            .driver
            .input(
                call,
                format!("{}\n", command.as_str()),
                true,
                RetryClass::Once,
            )
            .map_err(redacted)?;
        acknowledged(&reply)
    }
}

fn not_sent(cause: Problem) -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    }
}

pub(super) fn pending(message: &str) -> Problem {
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
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: None,
        baseline_digest: baseline_digest(baseline),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![request.native(&before)?],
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

fn decode<S: NativeStep>(unit: &Unit) -> Result<(S, S::State), Problem> {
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
    if unit.key != request.key()
        || *target != unit.key
        || field.as_deref() != Some(BEFORE)
        || !unit.guard.is_empty()
        || !unit.joined.is_empty()
        || request.review(&before)? == Review::Satisfied
        || unit.steps != [request.native(&before)?]
    {
        return Err(invalid());
    }
    Ok((request, before))
}

pub(super) fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    let kind = change.operations.first().map(|op| op.target.kind.path());
    let unit = for_step!(
        kind.as_deref().unwrap_or_default(),
        S => build::<S>(change),
        else Err(incomplete("unknown device step"))
    )?;
    Ok(vec![unit])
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
        let state = for_step!(
            key.kind.path().as_str(),
            S => serde_json::json!(S::read(self, call, key)?),
            else return Err(incomplete("unknown device step"))
        );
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
        for_step!(
            unit.key.kind.path().as_str(),
            S => self.submit_as::<S>(call, unit, attempt, recorder),
            else not_sent(incomplete("unknown device step"))
        )
    }

    pub(super) fn resolve_step(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        for_step!(
            unit.key.kind.path().as_str(),
            S => self.resolve_as::<S>(call, unit, attempt, receipt),
            else Outcome::InDoubt {
                next_check: next_check(),
                receipt: receipt.cloned(),
                cause: incomplete("unknown device step"),
            }
        )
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
        let checked = decode::<S>(unit).and_then(|(request, before)| {
            self.require_step_connection()?;
            let device = self.step_device(call)?;
            Ok((request, before, device))
        });
        let (request, before, device) = match checked {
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
        let secret = match request.secret(self) {
            Ok(secret) => secret,
            Err(cause) => return not_sent(cause),
        };
        let witness = match request.witness(self, call) {
            Ok(witness) => witness,
            Err(cause) => return not_sent(cause),
        };
        let possible = Receipt::DeviceStep {
            device: Some(device.clone()),
            acknowledged: false,
            witness: witness.clone(),
        };
        if let Err(cause) = self
            .verify_step_device(call, &device)
            .and_then(|()| call.check())
            .and_then(|()| recorder.receipt(attempt, &possible))
        {
            return not_sent(cause);
        }
        let sent = request.send(
            self,
            call,
            &before,
            secret.as_ref().map(|text| text.as_str()),
        );
        drop(secret);
        match sent {
            Ok(()) => {}
            Err(cause) if cause.delivery == Delivery::NotSent => return not_sent(cause),
            Err(cause) => return self.step_refusal::<S>(call, unit, &device, &possible, cause),
        }
        let acknowledged = Receipt::DeviceStep {
            device: Some(device),
            acknowledged: true,
            witness,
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
            witness,
        } = receipt
        else {
            return in_doubt(
                receipt,
                pending("the receipt does not name the appliance of the command"),
            );
        };
        match self.step_result::<S>(
            call,
            unit,
            attempt,
            device,
            witness.as_deref(),
            *acknowledged,
        ) {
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
        witness: Option<&str>,
        acknowledged: bool,
    ) -> Result<Evidence, Problem> {
        let (request, before) = decode::<S>(unit)?;
        self.require_step_connection()?;
        self.verify_step_device(call, device)?;
        let (digest, now) = self.step_state::<S>(call, unit)?;
        request.settled(self, call, [&before, &now], witness, acknowledged)?;
        self.verify_step_device(call, device)?;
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
        self.local_device_of_step(call)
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

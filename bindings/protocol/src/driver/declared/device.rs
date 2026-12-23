// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_adaptor::codec::declared::DeclaredCodec;
use bigip_control::{
    Call, Class, Report,
    application::declared::{ApplicationPath, ApplyError, Blocker, Check, Fault, Plan, Rehearsal},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{DeclarationInput, PlanInput, declaration};
use crate::{
    Code, Failure,
    adaptor::source::{Source, rest_read_failure},
};

const DECLARED: &str = "the Declarative API";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {}

pub(crate) fn applications(input: Value, source: impl Source) -> Result<Value, Failure> {
    let ListInput {} = serde_json::from_value(input)?;
    let codec = DeclaredCodec::new(source.rest_exchange(DECLARED, None)?);
    let (device, applications) = codec
        .applications(&Call::new())
        .map_err(rest_read_failure)?;
    Ok(json!({"device": device, "applications": applications}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    application: ApplicationPath,
}

pub(crate) fn application(input: Value, source: impl Source) -> Result<Value, Failure> {
    let input: ReadInput = serde_json::from_value(input)?;
    let codec = DeclaredCodec::new(source.rest_exchange(DECLARED, None)?);
    let (device, application) = codec
        .application(&Call::new(), &input.application)
        .map_err(rest_read_failure)?;
    Ok(json!({"device": device, "application": application}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeInput {
    previous: Option<DeclarationInput>,
    desired: Option<DeclarationInput>,
}

impl ChangeInput {
    fn parse(input: Value) -> Result<Plan, Failure> {
        let Self { previous, desired } = serde_json::from_value(input)?;
        PlanInput { previous, desired }.plan()
    }
}

pub(crate) fn check(input: Value, source: impl Source) -> Result<Value, Failure> {
    let plan = ChangeInput::parse(input)?;
    let codec = DeclaredCodec::new(source.rest_exchange(DECLARED, None)?);
    let check = codec
        .check(&Call::new(), &plan)
        .map_err(rest_read_failure)?;
    Ok(check_message(&check)?)
}

/// Returns a check in the form that the `declared_check` operation gives. Each
/// blocker has its `reason`, and a `message` for a person.
///
/// # Errors
/// Returns an error if the check cannot be encoded.
pub fn check_message(check: &Check) -> serde_json::Result<Value> {
    let mut message = serde_json::to_value(check)?;
    message["ready"] = check.is_ready().into();
    message["blockers"] = blockers_message(&check.blockers);
    Ok(message)
}

fn blockers_message(blockers: &[Blocker]) -> Value {
    let row = |blocker: &Blocker| {
        let mut row = json!(blocker);
        row["message"] = blocker.to_string().into();
        row
    };
    blockers.iter().map(row).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RehearseInput {
    previous: Option<DeclarationInput>,
    desired: Option<DeclarationInput>,
    /// What the device holds. Without it, the device has the previous
    /// declaration.
    current: Option<DeclarationInput>,
    fault: Option<Fault>,
}

pub(crate) fn rehearse(input: Value) -> Result<Value, Failure> {
    let RehearseInput {
        previous,
        desired,
        current,
        fault,
    } = serde_json::from_value(input)?;
    let plan = PlanInput { previous, desired }.plan()?;
    let current = declaration(current)?.or_else(|| plan.previous().cloned());
    let mut device = Rehearsal::new(current);
    if let Some(fault) = fault {
        device = device.with_fault(fault);
    }
    Ok(serde_json::to_value(device.apply(&plan)?)?)
}

/// Returns the `detail` of a change that did not run, or with a result that is not
/// known. The `delivery` shows how far the change came.
#[must_use]
pub fn failure_detail(error: &ApplyError) -> Value {
    let mut detail = match error {
        ApplyError::Blocked {
            application,
            blockers,
        } => json!({
            "outcome": "blocked", "application": application,
            "blockers": blockers_message(blockers),
        }),
        ApplyError::Refused { application, .. } => {
            json!({"outcome": "refused", "application": application})
        }
        ApplyError::Uncertain {
            application,
            observed,
            ..
        } => json!({"outcome": "uncertain", "application": application, "observed": observed}),
        _ => json!({"outcome": "not_sent"}),
    };
    detail["delivery"] = json!(crate::legacy_delivery(error.delivery()));
    detail
}

impl From<ApplyError> for Failure {
    fn from(error: ApplyError) -> Self {
        let detail = failure_detail(&error);
        let code = match error {
            ApplyError::Appliance(error) => return rest_read_failure(*error).with_detail(detail),
            ApplyError::Blocked { .. } => Code::DeploymentBlocked,
            ApplyError::Refused { ref cause, .. } => match cause.class {
                Class::Denied => Code::Denied,
                Class::Unauthenticated => Code::Unauthenticated,
                _ => Code::DriverError,
            },
            _ => Code::DriverError,
        };
        let class = match &error {
            ApplyError::Refused { cause, .. } => Some(cause.class),
            _ => None,
        };
        let message = Report::new(&error).to_string();
        // A program sends again by the record, so it must say how far the change came.
        let problem = code.problem(&message, class).delivered(error.delivery());
        Self::new(code, message)
            .with_error(&problem.into())
            .with_detail(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_change_records_how_far_it_came() {
        for (fault, class, delivery) in [
            ("refuse", "refused", "answered"),
            ("lose_response", "unavailable", "maybe-delivered"),
        ] {
            let pool = json!({"kind": "tm:ltm:pool", "properties": {"name": "web"}});
            let input = json!({
                "previous": null, "fault": fault,
                "desired": {"name": "shop", "partition": "Common", "resources": [pool]},
            });
            let error = serde_json::to_value(rehearse(input).unwrap_err()).unwrap();
            assert_eq!(
                (&error["class"], &error["delivery"], &error["retryable"]),
                (&json!(class), &json!(delivery), &json!(false)),
                "{error}"
            );
        }
    }
}

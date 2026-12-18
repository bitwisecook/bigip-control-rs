// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![expect(
    deprecated,
    reason = "the deprecated typed writes stay for one minor version, for their callers"
)]
use bigip_control::{
    Report,
    declared::{ApplicationPath, ApplyError, Blocker, Check, Fault, Plan, Rehearsal},
    managed::ReadError,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{DeclarationInput, PlanInput, declaration};
use crate::{
    Code, Failure,
    adaptor::source::{Source, native_rest, take_driver},
};

const DECLARED: &str = "the Declarative API";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {}

pub(crate) fn applications(input: Value, source: impl Source) -> Result<Value, Failure> {
    let ListInput {} = serde_json::from_value(input)?;
    let session = source.open_rest(DECLARED)?;
    Ok(serde_json::to_value(session.declared_applications()?)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    application: ApplicationPath,
}

pub(crate) fn application(input: Value, source: impl Source) -> Result<Value, Failure> {
    let input: ReadInput = serde_json::from_value(input)?;
    let session = source.open_rest(DECLARED)?;
    let read = session.declared_application(&input.application)?;
    Ok(serde_json::to_value(read)?)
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
    let check = source.open_rest(DECLARED)?.check_declared(&plan)?;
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
struct ApplyInput {
    /// The caller confirms that nothing else changes the application.
    #[serde(default)]
    only_writer: bool,
    #[serde(flatten)]
    change: Value,
}

/// A read session cannot write, so this operation uses its own connection.
pub(crate) fn apply(input: Value) -> Result<Value, Failure> {
    let ApplyInput {
        only_writer,
        mut change,
    } = serde_json::from_value(input)?;
    let driver = take_driver(&mut change)?;
    let plan = ChangeInput::parse(change)?;
    let connection = native_rest(driver, DECLARED)?;
    let appliance = if only_writer {
        connection.connect_for_writes()?
    } else {
        connection.connect()?
    };
    let applied = appliance.apply_declared(&plan, only_writer)?;
    Ok(serde_json::to_value(applied)?)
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
    detail["delivery"] = json!(error.delivery());
    detail
}

impl From<ApplyError> for Failure {
    fn from(error: ApplyError) -> Self {
        let detail = failure_detail(&error);
        let code = match error {
            ApplyError::Appliance(error) => {
                return Self::from(ReadError::from(error)).with_detail(detail);
            }
            ApplyError::Blocked { .. } => Code::DeploymentBlocked,
            ApplyError::Refused { ref cause, .. } => Code::for_class(cause.class()),
            _ => Code::DriverError,
        };
        Self::new(code, Report::new(&error).to_string()).with_detail(detail)
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The shape shared by device steps that send one native command.
//!
//! A step has one desired state and one observed state on one key. It has no
//! inverse. The codec records a possible send, sends once, and settles the
//! step only from a fresh observation.

use std::collections::BTreeMap;

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, Kind, ObjectRef, Observation, Origin, Presence, Value};
use serde::{Serialize, de::DeserializeOwned};

use crate::{Change, Edit, FieldPath, Operation, Plan, Requirement, blocker};

/// The field that holds the observed state of a step key.
pub const STATE: &str = "state";
const ENSURE: &str = "ensure";

/// What the review of a step found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Review {
    /// The device already has the desired state.
    Satisfied,
    /// The step must run, with this effect on the device.
    Change(String),
}

/// A device step with one desired and one observed state.
pub trait DeviceStep: Clone + Serialize + DeserializeOwned {
    /// The kind of the journal key.
    const KIND: &'static str;
    /// The one-send route.
    const ROUTE: &'static str;
    /// What the codec observes.
    type State: Clone + PartialEq + Serialize + DeserializeOwned;

    /// The key that the step observes and changes.
    fn key(&self) -> ObjectRef;

    /// Checks the request without a device.
    ///
    /// # Errors
    /// `invalid` when a value is outside the reviewed form.
    fn validate(&self) -> Result<(), Problem>;

    /// Compares the desired state with an observation.
    ///
    /// # Errors
    /// Incomplete evidence, or a change that this step does not make.
    fn review(&self, state: &Self::State) -> Result<Review, Problem>;

    /// Whether a satisfied state shows that a step without an acknowledgement
    /// ran to its end.
    fn proves(&self, _before: &Self::State, _now: &Self::State) -> bool {
        true
    }
}

/// Evaluates an expression with `$step` as the step type of a kind.
macro_rules! for_kind {
    ($kind:expr, $step:ident => $then:expr, else $otherwise:expr) => {
        match $kind {
            super::network_objects::KIND => {
                type $step = super::network_objects::NetworkObject;
                $then
            }
            super::license::KIND => {
                type $step = super::license::LicenseStep;
                $then
            }
            super::trust::KIND => {
                type $step = super::trust::TrustStep;
                $then
            }
            super::device_groups::KIND => {
                type $step = super::device_groups::GroupStep;
                $then
            }
            super::failover::KIND => {
                type $step = super::failover::FailoverStep;
                $then
            }
            super::traffic_groups::KIND => {
                type $step = super::traffic_groups::TrafficGroupStep;
                $then
            }
            super::counters::KIND => {
                type $step = super::counters::CounterReset;
                $then
            }
            super::file_objects::KIND => {
                type $step = super::file_objects::FileStep;
                $then
            }
            _ => $otherwise,
        }
    };
}

fn invalid() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "a device step changes one reviewed key by itself",
    )
}

/// A problem for evidence that cannot support the step.
#[must_use]
pub fn incomplete(message: impl Into<String>) -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.incomplete-baseline",
        message.into(),
    )
}

/// True for the kinds of the steps in this form.
#[must_use]
pub fn is_step(kind: &Kind) -> bool {
    matches!(
        kind.path().as_str(),
        super::network_objects::KIND
            | super::license::KIND
            | super::trust::KIND
            | super::device_groups::KIND
            | super::failover::KIND
            | super::traffic_groups::KIND
            | super::counters::KIND
            | super::file_objects::KIND
    )
}

/// True for the routes of the steps in this form.
#[must_use]
pub fn is_route(route: &str) -> bool {
    matches!(
        route,
        super::network_objects::ROUTE
            | super::license::ROUTE
            | super::trust::ROUTE
            | super::device_groups::ROUTE
            | super::failover::ROUTE
            | super::traffic_groups::ROUTE
            | super::counters::ROUTE
            | super::file_objects::ROUTE
    )
}

/// True for the operation of a valid step. Its value is a reviewed document
/// of the engine, never native text.
#[must_use]
pub fn is_operation(operation: &Operation) -> bool {
    let operations = std::slice::from_ref(operation);
    for_kind!(
        operation.target.kind.path().as_str(),
        S => from_operations::<S>(operations).is_ok(),
        else false
    )
}

/// The sole edit of a step.
///
/// # Errors
/// The request is invalid.
pub fn edit<S: DeviceStep>(step: &S) -> Result<Edit, Problem> {
    step.validate()?;
    Ok(Edit::Set {
        key: step.key(),
        path: FieldPath::new([ENSURE]),
        value: Value::Text(serde_json::json!(step).to_string().into()),
    })
}

fn decode<S: DeviceStep>(key: &ObjectRef, field: &str, value: &Value) -> Result<S, Problem> {
    let Value::Text(text) = value else {
        return Err(invalid());
    };
    let step: S = serde_json::from_str(text).map_err(|_| invalid())?;
    step.validate()?;
    if field != ENSURE || step.key() != *key {
        return Err(invalid());
    }
    Ok(step)
}

/// Validates and extracts the only operation of a unit.
///
/// # Errors
/// The operations are something other than one irreversible step.
pub fn from_operations<S: DeviceStep>(operations: &[Operation]) -> Result<S, Problem> {
    let [operation] = operations else {
        return Err(invalid());
    };
    let (Some(field), Change::Set(value), Change::Irreversible) = (
        operation.field.as_deref(),
        &operation.change,
        &operation.inverse,
    ) else {
        return Err(invalid());
    };
    decode(&operation.target, field, value)
}

/// Reads the observed state from a complete observation of the key.
#[must_use]
pub fn observed<S: DeviceStep>(key: &ObjectRef, observation: &Observation) -> Option<S::State> {
    if observation.key != *key
        || observation.presence != Presence::Present
        || !observation.provenance.complete
    {
        return None;
    }
    let FieldState::Known {
        value: Value::Text(text),
        origin: Origin::Explicit,
    } = observation.field(STATE)
    else {
        return None;
    };
    serde_json::from_str(&text).ok()
}

fn prepare<S: DeviceStep>(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
) -> Result<Plan, Problem> {
    let [Edit::Set { key, path, value }] = edits else {
        return Err(invalid());
    };
    let [field] = path.0.as_slice() else {
        return Err(invalid());
    };
    let step: S = decode(key, field, value)?;
    let Some(baseline) = baselines.get(key) else {
        return Ok(Plan {
            requirements: vec![Requirement::Read(key.clone())],
            ..Plan::default()
        });
    };
    let state = observed::<S>(key, baseline)
        .ok_or_else(|| incomplete(format!("{key} has no complete observation")))?;
    let Review::Change(effect) = step.review(&state)? else {
        return Ok(Plan::default());
    };
    Ok(Plan {
        operations: vec![Operation {
            target: key.clone(),
            field: Some(field.clone()),
            change: Change::Set(value.clone()),
            inverse: Change::Irreversible,
        }],
        irreversible: vec![blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            effect,
            key,
        )],
        ..Plan::default()
    })
}

pub(crate) fn plan(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Plan {
    let kind = edits[0].key().kind.path();
    for_kind!(
        kind.as_str(),
        S => prepare::<S>(baselines, edits),
        else Err(invalid())
    )
    .unwrap_or_else(|problem| Plan {
        blockers: vec![problem],
        ..Plan::default()
    })
}

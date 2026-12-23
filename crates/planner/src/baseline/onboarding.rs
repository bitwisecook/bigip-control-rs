// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Device-wide scope and possible restores for Declarative Onboarding.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use bigip_call::{Class, secret::SecretToken};
use bigip_object::{ObjectRef, Observation, Value};
use serde::{Deserialize, Serialize};

use crate::{Change, Edit, FieldPath, Operation, Plan, Requirement, blocker};

/// A top-level entry in the declaration's Common tenant.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Entry {
    /// Properties directly on the Common tenant, such as its hostname.
    Common,
    /// A named declaration object with a DO class.
    Object {
        /// The key of the object within Common.
        name: String,
        /// The device-wide DO class.
        class: String,
    },
}

/// The entries and property names in a declaration, without their values.
pub type Footprint = BTreeMap<Entry, BTreeSet<String>>;

/// Evidence about the prior declaration that DO owns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum History {
    /// The engine explicitly reported an empty task history.
    Empty,
    /// The most recent reported deployment succeeded.
    Applied(Footprint),
    /// Prior ownership cannot be established.
    Unknown,
}

/// The refusal of DO to inspect the device, without names or values of objects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectionFailure {
    /// The result code of DO.
    pub code: u16,
    /// Each property that the schema of DO does not accept, with the rule.
    pub reasons: Vec<String>,
}

impl fmt::Display for InspectionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "DO could not inspect the device (result {}",
            self.code
        )?;
        if !self.reasons.is_empty() {
            write!(formatter, ": {}", self.reasons.join("; "))?;
        }
        formatter.write_str(")")
    }
}

/// The known scope of a proposed DO deployment and its possible restores.
/// The engine controls its native side effects, so the preview is incomplete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// Entries and properties explicitly requested by the caller.
    pub requested: Footprint,
    /// Entries and properties the last successful declaration owned, if known.
    pub previous: History,
    /// Entries and properties reported by the engine's live inspection, or
    /// the refusal of DO to inspect the device. DO may use different object
    /// names in readback.
    pub observed: Result<Footprint, InspectionFailure>,
    /// Device-wide DO classes mentioned by the requested or known prior declaration.
    pub known_classes: BTreeSet<String>,
    /// Previously managed entries or properties that the device may restore.
    /// None means prior ownership is unknown.
    pub possible_restores: Option<Footprint>,
}

impl Preview {
    /// Computes the part of DO's scope that can be established from the
    /// declaration records. An inspection alone cannot establish ownership.
    #[must_use]
    pub fn new(
        requested: Footprint,
        previous: History,
        observed: Result<Footprint, InspectionFailure>,
    ) -> Self {
        let old = match &previous {
            History::Applied(footprint) => Some(footprint),
            _ => None,
        };
        let known_classes = requested
            .keys()
            .chain(old.into_iter().flat_map(Footprint::keys))
            .map(|entry| match entry {
                Entry::Common => "Tenant".into(),
                Entry::Object { class, .. } => class.clone(),
            })
            .collect();
        let possible_restores = match &previous {
            History::Empty => Some(Footprint::new()),
            History::Unknown => None,
            History::Applied(old) => Some(
                old.iter()
                    .filter_map(|(entry, before)| {
                        if let Some(after) = requested.get(entry) {
                            let removed: BTreeSet<_> = before.difference(after).cloned().collect();
                            return (!removed.is_empty()).then(|| (entry.clone(), removed));
                        }
                        Some((entry.clone(), before.clone()))
                    })
                    .collect(),
            ),
        };
        Self {
            requested,
            previous,
            observed,
            known_classes,
            possible_restores,
        }
    }

    /// Whether this preview accounts for the native effects of the engine.
    #[must_use]
    pub const fn coverage_complete(&self) -> bool {
        false
    }
}

/// The synthetic key of the local device's DO service.
pub const KIND: &str = "sys/declarative-onboarding";
/// The field that records sampled task and scope evidence.
pub const STATE: &str = "state";
/// The part of the state with the refusal of DO to inspect the device.
pub const INSPECTION: &str = "inspection";
/// The field carrying the scope of the reviewed document.
pub const SCOPE: &str = "scope";
/// The field for the reference to the protected DO document.
pub const DOCUMENT: &str = "document";

/// The DO singleton key on a device.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(KIND, "/declarative-onboarding")
}

/// The edits that request the reviewed scope using a protected document.
#[must_use]
pub fn deployment(scope: String, token: SecretToken) -> [Edit; 2] {
    [
        Edit::Set {
            key: key(),
            path: FieldPath::new([SCOPE]),
            value: Value::Text(scope.into()),
        },
        Edit::Secret {
            key: key(),
            path: FieldPath::new([DOCUMENT]),
            token,
            recorded: None,
        },
    ]
}

fn failed_inspection(state: &Value) -> Option<InspectionFailure> {
    let Value::Text(state) = state else {
        return None;
    };
    let state: serde_json::Value = serde_json::from_str(state).ok()?;
    InspectionFailure::deserialize(&state[INSPECTION]).ok()
}

pub(crate) fn plan(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Plan {
    let target = key();
    let operations = || {
        let [
            Edit::Set {
                key: scope_key,
                path: scope_path,
                value: scope,
            },
            Edit::Secret {
                key: document_key,
                path: document_path,
                token,
                ..
            },
        ] = edits
        else {
            return None;
        };
        if *scope_key != target
            || *document_key != target
            || *scope_path != FieldPath::new([SCOPE])
            || *document_path != FieldPath::new([DOCUMENT])
            || !matches!(scope, Value::Text(_))
            || token.version().is_none()
        {
            return None;
        }
        Some(vec![
            Operation {
                target: target.clone(),
                field: Some(SCOPE.into()),
                change: Change::Set(scope.clone()),
                inverse: Change::Irreversible,
            },
            Operation {
                target: target.clone(),
                field: Some(DOCUMENT.into()),
                change: Change::Secret(token.clone()),
                inverse: Change::Irreversible,
            },
        ])
    };
    let Some(operations) = operations() else {
        return Plan {
            blockers: vec![blocker(
                Class::Invalid,
                "bigip.preview.path",
                "DO must run alone with one reviewed scope and a versioned document reference"
                    .into(),
                &target,
            )],
            ..Plan::default()
        };
    };
    let Some(baseline) = baselines.get(&target) else {
        return Plan {
            requirements: vec![Requirement::Read(target)],
            ..Plan::default()
        };
    };
    let state = baseline.field(STATE);
    let Some(state) = state.value() else {
        return Plan {
            blockers: vec![blocker(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                "DO has no established prior ownership".into(),
                &target,
            )],
            ..Plan::default()
        };
    };
    let effect = |message: String| {
        blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            message,
            &target,
        )
    };
    let mut irreversible = vec![effect(
        "DO can restore omitted baseline properties, save configuration, restart services or interrupt contact; its native effects and inverse are incomplete".into(),
    )];
    if let Some(failure) = failed_inspection(state) {
        irreversible.push(effect(format!(
            "{failure}, so a change that another writer made outside DO is not found"
        )));
    }
    Plan {
        operations,
        irreversible,
        ..Plan::default()
    }
}

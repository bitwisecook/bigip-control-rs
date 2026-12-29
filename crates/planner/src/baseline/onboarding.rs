// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Device-wide scope and possible restores for Declarative Onboarding.

mod original;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use bigip_call::{Class, secret::SecretToken};
use bigip_object::{ObjectRef, Observation, Value};
use serde::{Deserialize, Serialize};

pub use original::{
    COMMUNITIES, COMPARED, Communities, Inventory, Original, Record, SideEffect, UNTESTED,
};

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

/// Replaces the name of each SNMP community, because the name is the community
/// string, which is a secret. The new names, such as `hidden-1`, are the same
/// for one community in all of these footprints, and in each process. They say
/// nothing about the string, and a later call can give one to another community.
pub fn hide_communities<'a>(footprints: impl IntoIterator<Item = &'a mut Footprint>) {
    let mut hidden = BTreeMap::new();
    for footprint in footprints {
        let mut found: Vec<_> = footprint
            .iter()
            .filter_map(|(entry, properties)| match entry {
                Entry::Object { name, class } if class == COMMUNITIES => {
                    Some((properties.clone(), name.clone()))
                }
                _ => None,
            })
            .collect();
        // The order of the names must not follow the strings.
        found.sort_unstable();
        footprint.retain(
            |entry, _| !matches!(entry, Entry::Object { class, .. } if class == COMMUNITIES),
        );
        for (properties, name) in found {
            let next = hidden.len() + 1;
            let name = original::in_common(&name).to_owned();
            let name = hidden
                .entry(name)
                .or_insert_with(|| format!("hidden-{next}"))
                .clone();
            let class = COMMUNITIES.into();
            footprint.insert(Entry::Object { name, class }, properties);
        }
    }
}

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
    /// Each property that the schema of DO does not accept, with the rule, and
    /// each message of BIG-IP by its ID. It is never empty for a reply of DO.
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
    /// What DO can change on the device outside the document: VLANs, self
    /// IPs, routes, tunnels and modules, and from the inspection of DO the
    /// number of SNMP communities and the objects of [`UNTESTED`].
    pub side_effects: Vec<SideEffect>,
    /// False if the configuration that DO puts back is unknown. Then the side
    /// effects have only the classes that the document names.
    pub side_effects_known: bool,
    /// The database variables of the document that the device does not have.
    /// DO tries such a document again for hours, so a deployment refuses it.
    pub unknown_variables: BTreeSet<String>,
    /// The database variables of the document with a value that the device does
    /// not permit, and the reason, which does not have the value. A deployment
    /// refuses such a document.
    pub wrong_variables: BTreeMap<String, String>,
}

impl Preview {
    /// Computes the part of DO's scope that can be established from the
    /// declaration records. An inspection alone cannot establish ownership.
    #[must_use]
    pub fn new(
        requested: Footprint,
        previous: History,
        observed: Result<Footprint, InspectionFailure>,
        original: &Original,
    ) -> Self {
        let side_effects = original.side_effects(&requested, observed.as_ref().ok());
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
            side_effects,
            side_effects_known: original.record != Record::Unknown,
            unknown_variables: BTreeSet::new(),
            wrong_variables: BTreeMap::new(),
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
/// The part of the state with the result of the last task, if it failed.
pub const FAILED: &str = "failed";
/// The part of the state with the configuration that DO puts back.
pub const ORIGINAL: &str = "original";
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

fn json(value: &Value) -> serde_json::Value {
    let Value::Text(text) = value else {
        return serde_json::Value::Null;
    };
    serde_json::from_str(text).unwrap_or_default()
}

/// The database variables that a document names.
#[must_use]
pub fn variables(requested: &Footprint) -> BTreeSet<&str> {
    let of_class =
        |entry: &Entry| matches!(entry, Entry::Object { class, .. } if class == "DbVariables");
    let entries = requested.iter().filter(|(entry, _)| of_class(entry));
    entries
        .flat_map(|(_, names)| names.iter().map(String::as_str))
        .collect()
}

/// The entries of a reviewed scope.
#[must_use]
pub fn requested(scope: &serde_json::Value) -> Footprint {
    entries(&scope["entries"])
}

fn entries(entries: &serde_json::Value) -> Footprint {
    let entry = |entry: &serde_json::Value| {
        let class = entry["class"].as_str()?.to_owned();
        let key = match entry["name"].as_str() {
            Some(name) => Entry::Object {
                name: name.into(),
                class,
            },
            None => Entry::Common,
        };
        Some((key, BTreeSet::deserialize(&entry["properties"]).ok()?))
    };
    let entries = entries.as_array();
    entries.into_iter().flatten().filter_map(entry).collect()
}

/// The effects outside the document, for the reader of the preview.
fn side_effects(state: &serde_json::Value, scope: &Value) -> Vec<String> {
    let original = Original::deserialize(&state[ORIGINAL]).unwrap_or_default();
    let requested = requested(&json(scope));
    let inspected = state["observed"].is_array();
    let observed = inspected.then(|| entries(&state["observed"]));
    let effects = original.side_effects(&requested, observed.as_ref());
    let mut notes = vec![];
    let unseen = original::inspected(&requested);
    if !inspected && !unseen.is_empty() {
        notes.push(format!(
            "DO possibly deletes each other object in Common of the classes {}, and these objects are not known, because DO could not inspect the device",
            unseen.join(", ")
        ));
    }
    if original.record == Record::Unknown {
        notes.push("the original configuration of DO is unknown, so a VLAN, self IP, route, tunnel or module that DO removes or resets is not shown if the document names nothing of its class".into());
    }
    if !effects.is_empty() {
        let effects: Vec<_> = effects.iter().map(ToString::to_string).collect();
        notes.push(format!(
            "DO deletes what the document leaves out of a class that it names, and puts back its original configuration for the other classes, so it can {}",
            effects.join(", ")
        ));
    }
    notes
}

/// The note about the last task, if it failed.
fn failed_task(state: &serde_json::Value) -> Option<&'static str> {
    let failed = state[FAILED].as_object()?;
    Some(if failed["rolled_back"] == true {
        "the last DO task failed, and DO says that it rolled the change back"
    } else {
        "the last DO task failed, and DO does not say that it rolled the change back, so a part of that document can be on the device"
    })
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
        "DO can restore omitted baseline properties, save configuration, restart services or interrupt contact; its native effects and inverse are incomplete, and only VLANs, self IPs, routes, tunnels and modules are compared in full".into(),
    )];
    let state = json(state);
    if let Change::Set(scope) = &operations[0].change {
        irreversible.extend(side_effects(&state, scope).into_iter().map(effect));
    }
    irreversible.extend(failed_task(&state).map(|text| effect(text.into())));
    if let Ok(failure) = InspectionFailure::deserialize(&state[INSPECTION]) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn footprint(names: &[(&str, &str)]) -> Footprint {
        let entry = |(name, property): &(&str, &str)| {
            let entry = Entry::Object {
                name: (*name).into(),
                class: COMMUNITIES.into(),
            };
            (entry, BTreeSet::from([(*property).to_owned()]))
        };
        names.iter().map(entry).collect()
    }

    #[test]
    fn a_hidden_community_has_one_name_and_says_nothing_about_its_string() {
        let mut first = footprint(&[("b", "access"), ("a", "source")]);
        let mut second = footprint(&[("/Common/a", "source"), ("c", "access")]);
        hide_communities([&mut first, &mut second]);
        let hidden = footprint(&[("hidden-1", "access"), ("hidden-2", "source")]);
        assert_eq!(first, hidden);
        assert_eq!(
            second,
            footprint(&[("hidden-3", "access"), ("hidden-2", "source")])
        );
        // Other strings give the same scope, and a second call changes nothing.
        let mut other = footprint(&[("y", "access"), ("z", "source")]);
        hide_communities([&mut other]);
        assert_eq!(other, hidden);
        hide_communities([&mut other]);
        assert_eq!(other, hidden);
    }
}

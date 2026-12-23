// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Semantic operations for classic iApps.

use std::collections::BTreeMap;

use bigip_call::{Class, secret::SecretToken};
use bigip_object::{ObjectRef, Observation, Presence, Value};

use crate::{Change, Edit, FieldPath, Operation, Plan, Planner, Requirement, blocker};

/// The service object used by the classic iApps engine.
pub const SERVICE: &str = "sys/application/service";
/// The installed template, with its generation and prerequisites.
pub const TEMPLATE: &str = "sys/application/template";
/// The evidence field used by the adaptor for engine objects.
pub const STATE: &str = "state";
/// Read-only marker of a template or declaration that owns an object.
pub const OWNER: &str = "app-service";

/// The reviewed template path and generation of a creation.
pub const REVIEW: &str = "review";
/// The reviewed template path and generation of a reconfiguration.
pub const RECONFIGURE: &str = "reconfigure";
/// The versioned reference to protected template parameters.
pub const PARAMETERS: &str = "parameters";

/// Edits for one creation from a reviewed template and protected inputs.
#[must_use]
pub fn creation(key: ObjectRef, review: String, parameters: SecretToken) -> [Edit; 2] {
    deployment(key, REVIEW, review, parameters)
}

/// Edits to rerun the installed template with versioned inputs.
#[must_use]
pub fn reconfiguration(key: ObjectRef, review: String, parameters: SecretToken) -> [Edit; 2] {
    deployment(key, RECONFIGURE, review, parameters)
}

fn deployment(key: ObjectRef, field: &str, review: String, parameters: SecretToken) -> [Edit; 2] {
    [
        Edit::Set {
            key: key.clone(),
            path: FieldPath::new([field]),
            value: Value::Text(review.into()),
        },
        Edit::Secret {
            key,
            path: FieldPath::new([PARAMETERS]),
            token: parameters,
            recorded: None,
        },
    ]
}

/// The service folder inferred from the natural key.
#[must_use]
pub fn folder(service: &ObjectRef) -> Option<&str> {
    let name = service.name.as_deref()?;
    let (folder, name) = name.rsplit_once('/')?;
    let (_, leaf) = folder.rsplit_once('/')?;
    (leaf.strip_suffix(".app") == Some(name)).then_some(folder)
}

pub(crate) fn plan(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    edit: &Edit,
) -> Plan {
    let key = edit.key();
    if let [
        Edit::Set { key, path, value },
        Edit::Secret {
            key: other,
            path: secret_path,
            token,
            ..
        },
    ] = edits
        && key == other
        && valid_service(key)
        && let [field] = path.0.as_slice()
        && matches!(&**field, REVIEW | RECONFIGURE)
        && *secret_path == FieldPath::new([PARAMETERS])
        && matches!(value, Value::Text(_))
        && token.version().is_some()
    {
        return plan_deployment(baselines, key, field, value, token);
    }
    if !matches!(edits, [Edit::Delete { .. }]) || !valid_service(key) {
        return Plan {
            blockers: vec![blocker(
                Class::Invalid,
                "bigip.preview.path",
                "classic iApps create, reconfigure or retire one application service by itself"
                    .into(),
                key,
            )],
            ..Plan::default()
        };
    }
    let mut planner = Planner {
        baselines,
        schema: None,
        plan: Plan::default(),
    };
    planner.edit(edit);
    if let Some(operation) = planner.plan.operations.first_mut() {
        operation.inverse = Change::Irreversible;
        planner.plan.irreversible.push(blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            "the iApp template can remove configuration beyond the observed service; the previous inputs and an inverse are not established".into(),
            key,
        ));
    }
    planner.plan
}

fn valid_service(key: &ObjectRef) -> bool {
    key.kind.path() == SERVICE && key.parent.is_none() && folder(key).is_some()
}

fn plan_deployment(
    baselines: &BTreeMap<ObjectRef, Observation>,
    key: &ObjectRef,
    field: &str,
    review: &Value,
    token: &SecretToken,
) -> Plan {
    let Some(baseline) = baselines.get(key) else {
        return Plan {
            requirements: vec![Requirement::Read(key.clone())],
            ..Plan::default()
        };
    };
    let effect = if field == RECONFIGURE {
        let reviewed = text_json(review);
        if reviewed["generation"].as_u64().is_none()
            || !reviewed["path"]
                .as_str()
                .is_some_and(|template| reconfigurable(baseline, template))
        {
            return Plan {
                blockers: vec![blocker(
                    Class::Stale,
                    "bigip.preview.incomplete-baseline",
                    "iApp reconfiguration needs an existing service with a generation, strict updates, and the reviewed template".into(),
                    key,
                )],
                ..Plan::default()
            };
        }
        "reconfiguring the iApp runs its template; the effects and an inverse beyond the service folder are not established"
    } else if baseline.presence != Presence::Absent {
        let (class, code) = if baseline.presence == Presence::Present {
            (Class::Conflict, "bigip.preview.exists")
        } else {
            (Class::Stale, "bigip.preview.incomplete-baseline")
        };
        return Plan {
            blockers: vec![blocker(
                class,
                code,
                "iApp creation needs a proved vacant service key".into(),
                key,
            )],
            ..Plan::default()
        };
    } else if let Some((service, template)) = other_partition(key, review) {
        return Plan {
            blockers: vec![blocker(
                Class::Invalid,
                "bigip.preview.path",
                format!(
                    "BIG-IP makes an iApp service only in the partition of its template, or from a template in /Common: the service is in /{service}, and the template is in /{template}"
                ),
                key,
            )],
            ..Plan::default()
        };
    } else {
        "creating the iApp runs its template; the effects and an inverse beyond the service folder are not established"
    };
    let operation = |field: &str, change| Operation {
        target: key.clone(),
        field: Some(field.into()),
        change,
        inverse: Change::Irreversible,
    };
    Plan {
        operations: vec![
            operation(field, Change::Set(review.clone())),
            operation(PARAMETERS, Change::Secret(token.clone())),
        ],
        irreversible: vec![blocker(
            Class::Invalid,
            "bigip.preview.irreversible",
            effect.into(),
            key,
        )],
        ..Plan::default()
    }
}

/// The partitions of a new service and of its template, if BIG-IP refuses the
/// pair with `01070734:3`.
fn other_partition(key: &ObjectRef, review: &Value) -> Option<(String, String)> {
    let partition = |path: &str| path.split('/').nth(1).map(str::to_owned);
    let service = partition(key.name.as_deref()?)?;
    let template = partition(text_json(review)["path"].as_str()?)?;
    (template != "Common" && template != service).then_some((service, template))
}

/// Whether an existing service has the reviewed lineage and a usable revision.
#[must_use]
pub fn reconfigurable(service: &Observation, template: &str) -> bool {
    if service.presence != Presence::Present || service.provenance.revision.is_none() {
        return false;
    }
    let state = service.field(STATE);
    let evidence = state.value().map_or(serde_json::Value::Null, text_json);
    evidence["template"] == template
        && evidence["strict_updates"] == true
        && evidence["prerequisites_failed"] != true
}

fn text_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Text(text) => serde_json::from_str(text).unwrap_or_default(),
        _ => serde_json::Value::Null,
    }
}

/// The direct or inherited engine marker of a native object.
pub(crate) fn owner<'a>(
    baselines: &'a BTreeMap<ObjectRef, Observation>,
    observation: &'a Observation,
) -> Option<&'a str> {
    use bigip_object::{FieldState, Value};

    let marker = |state: &'a FieldState| match state.value() {
        Some(Value::Text(value)) if !matches!(value.as_ref(), "" | "none") => Some(value.as_ref()),
        _ => None,
    };
    let of = |observation: &'a Observation| {
        observation.fields.get(OWNER).and_then(marker).or_else(|| {
            observation
                .differences
                .get(OWNER)
                .into_iter()
                .flatten()
                .find_map(|(_, state)| marker(state))
        })
    };
    of(observation).or_else(|| {
        let mut parent = observation.key.parent.as_deref();
        while let Some(key) = parent {
            if let Some(owner) = baselines.get(key).and_then(of) {
                return Some(owner);
            }
            parent = key.parent.as_deref();
        }
        None
    })
}

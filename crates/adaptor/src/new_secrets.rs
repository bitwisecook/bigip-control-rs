// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The secrets that a new object must have. BIG-IP refuses the create without
//! them, so the preview does too.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use bigip_call::{Class, Problem, secret::is_secret_field};
use bigip_object::{ObjectRef, Observation, Value, catalogue::Part};
use bigip_planner::{Change, Plan};

/// Whether the vendor tables say that a new object of the kind needs the field.
pub(crate) fn needs(kind: &str, field: &str) -> bool {
    static REQUIRED: OnceLock<BTreeSet<Box<str>>> = OnceLock::new();
    REQUIRED
        .get_or_init(|| {
            crate::catalogue()
                .records_of(Part::Model, "field")
                .filter(|record| record.get("required") == Some("true"))
                .map(|record| record.id.clone())
                .collect()
        })
        .contains(format!("{kind}#{field}").as_str())
}

/// The secret that a new object needs, and why.
fn needed(
    target: &ObjectRef,
    fields: &BTreeMap<Box<str>, Value>,
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Option<(Box<str>, String)> {
    if crate::codec::ssl::is_entry(&target.kind) {
        let key = fields.get("key")?.to_string();
        let file = baselines.get(&ObjectRef::new("sys/file/ssl-key", &key))?;
        let state = file.field("security-type");
        let encrypted = matches!(state.value()?, Value::Text(text) if &**text == "password");
        return encrypted.then(|| ("passphrase".into(), format!("because {key} is encrypted")));
    }
    let kind = target.kind.path();
    crate::schema()
        .get(&target.kind)?
        .fields
        .iter()
        .find(|field| is_secret_field(&field.name) && needs(&kind, &field.name))
        .map(|field| (field.name.as_ref().into(), format!("as each new {kind}")))
}

/// Refuses each create without the token that it needs.
pub(crate) fn refuse_missing(plan: &mut Plan, baselines: &BTreeMap<ObjectRef, Observation>) {
    let mut missing = Vec::new();
    for op in &plan.operations {
        let Change::Create(fields) = &op.change else {
            continue;
        };
        let Some((field, why)) = needed(&op.target, fields, baselines) else {
            continue;
        };
        let given = plan.operations.iter().any(|other| {
            other.target == op.target
                && other.field.as_ref() == Some(&field)
                && matches!(other.change, Change::Secret(_))
        });
        if !given {
            missing.push(
                Problem::new(
                    Class::Invalid,
                    "bigip.preview.secret-field",
                    format!(
                        "{} needs a token for {field} in the same plan, {why}",
                        op.target
                    ),
                )
                .target(op.target.to_string()),
            );
        }
    }
    plan.blockers.extend(missing);
}

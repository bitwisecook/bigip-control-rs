// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The full names of references in a plan. A device completes a short name, so
//! a readback would never equal the value that the program gave, and a revert
//! would see the change of another writer.

use std::borrow::Cow;
use std::net::IpAddr;

use bigip_call::{Class, Problem};
use bigip_object::{Form, ObjectRef, Value};
use bigip_planner::{Change, Desired, Edit, Plan};

use crate::codec::ltm_policy::STRATEGY;

const SNAT_POOL: &str = "ltm/snatpool";
const MEMBERS: &str = "members";
/// The strategies that BIG-IP has in `/Common`.
const STRATEGIES: [&str; 3] = ["all-match", "best-match", "first-match"];

/// The edits with each bare address of a SNAT pool in the partition of the pool,
/// where the device puts it, and with the full name of a strategy of BIG-IP.
pub(crate) fn complete(edits: &[Edit]) -> Cow<'_, [Edit]> {
    let field_of = |key: &ObjectRef| match key.kind.path().as_str() {
        SNAT_POOL => Some(MEMBERS),
        "ltm/policy" => Some(STRATEGY),
        _ => None,
    };
    let any = edits.iter().any(|edit| match edit {
        Edit::Set { key, .. }
        | Edit::Add { key, .. }
        | Edit::Restore { key, .. }
        | Edit::Ensure { key, .. }
        | Edit::Converge { key, .. } => field_of(key).is_some(),
        _ => false,
    });
    if !any {
        return Cow::Borrowed(edits);
    }
    let mut edits = edits.to_vec();
    for edit in &mut edits {
        let (key, value) = match edit {
            Edit::Set { key, path, value } => {
                let known = field_of(key);
                let given = matches!(&*path.0, [one] if Some(&**one) == known);
                (key, given.then_some(value))
            }
            Edit::Add { key, fields }
            | Edit::Restore { key, fields }
            | Edit::Ensure { key, fields } => {
                let value = field_of(key).and_then(|field| fields.get_mut(field));
                (key, value)
            }
            Edit::Converge { key, desired, .. } => {
                match field_of(key).and_then(|field| desired.get_mut(field)) {
                    Some(Desired::Value(value)) => (key, Some(value)),
                    _ => continue,
                }
            }
            _ => continue,
        };
        match value {
            Some(Value::List(members)) if field_of(key) == Some(MEMBERS) => {
                for one in members {
                    in_partition(key, one);
                }
            }
            Some(Value::Text(name)) if STRATEGIES.contains(&&**name) => {
                *name = format!("/Common/{name}").into();
            }
            _ => {}
        }
    }
    Cow::Owned(edits)
}

/// Only for a pool directly in a partition: no lab run shows the folder of the
/// address of another one.
fn in_partition(pool: &ObjectRef, member: &mut Value) {
    let name = pool.name.as_deref().unwrap_or_default();
    let Some((partition, _)) = name
        .strip_prefix('/')
        .and_then(|name| name.split_once('/'))
        .filter(|(_, leaf)| !leaf.contains('/'))
    else {
        return;
    };
    if let Ok(address) = member.to_string().parse::<IpAddr>() {
        *member = Value::Text(format!("/{partition}/{address}").into());
    }
}

/// Refuses a reference without its folder.
pub(crate) fn refuse_short(plan: &mut Plan) {
    let mut short = Vec::new();
    for op in &plan.operations {
        let kind = op.target.kind.path();
        if !["ltm/", "gtm/", "net/"].iter().any(|m| kind.starts_with(m)) {
            continue;
        }
        let name = op.target.name.as_deref().unwrap_or_default();
        if let Some(field @ ("policies" | "profiles")) = kind.strip_prefix("ltm/virtual/")
            && !name.starts_with('/')
        {
            short.push(refusal(&op.target, field, name));
        }
        match (&op.change, op.field.as_deref()) {
            (Change::Set(value), Some(field)) => check(&op.target, field, value, &mut short),
            (Change::Create(fields), _) => {
                for (field, value) in fields {
                    check(&op.target, field, value, &mut short);
                }
            }
            _ => {}
        }
    }
    plan.blockers.extend(short);
}

fn check(target: &ObjectRef, name: &str, value: &Value, out: &mut Vec<Problem>) {
    let Some(field) = crate::schema()
        .get(&target.kind)
        .and_then(|kind| kind.get(name))
    else {
        return;
    };
    let short = |text: &str| {
        // The catalogue has the parent of a profile or a monitor as text.
        let parent = name == "defaults-from"
            && matches!(field.form, Form::Text)
            && !matches!(text, "" | "none")
            && !text.starts_with('/');
        parent || crate::codec::is_short(field, text)
    };
    let values = match value {
        Value::List(all) => all.as_slice(),
        one => std::slice::from_ref(one),
    };
    let found = values.iter().filter_map(|value| match value {
        Value::Text(text) if short(text) => Some(refusal(target, name, text)),
        _ => None,
    });
    out.extend(found);
}

fn refusal(target: &ObjectRef, field: &str, text: &str) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.units.name",
        format!(
            "{target} {field}: {text} has no folder, and the device would complete it: give the full name, such as /Common/{text}"
        ),
    )
    .target(target.to_string())
}

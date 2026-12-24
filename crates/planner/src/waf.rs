// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Settings of a WAF policy that the device keeps only while another setting
//! has one value. It answers 200 to a change of such a setting at any other
//! time, and drops it.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Class;
use bigip_object::{FieldState, Kind, ObjectRef, Observation, Origin, Value};

use crate::{Change, Classification, Difference, FieldPath, Operation, Plan, Proposed, blocker};

const KIND: &str = "asm/policy";
const DAYS: [&str; 7] = [
    "auto-apply-on-mondays",
    "auto-apply-on-tuesdays",
    "auto-apply-on-wednesdays",
    "auto-apply-on-thursdays",
    "auto-apply-on-fridays",
    "auto-apply-on-saturdays",
    "auto-apply-on-sundays",
];
const TIMES: [&str; 2] = ["auto-apply-start-time", "auto-apply-end-time"];
const FREQUENCY: &str = "auto-apply-frequency";
const ALL_DAYS: &str = "auto-apply-on-all-days";
const ALL_TIMES: &str = "auto-apply-at-all-times";
const SESSION: &str = "use-dynamic-session-id-in-url";

/// The settings that a setting of a WAF policy depends on, each with the value
/// that it must have (LAB-91). The `enabled` setting of a resource, such as data
/// guard, is not here, because the catalogue shows it.
#[must_use]
pub fn switches(kind: &Kind, field: &str) -> Vec<(&'static str, Value)> {
    if kind.path() != KIND {
        return vec![];
    }
    let scheduled = (FREQUENCY, Value::from("scheduled"));
    match field {
        ALL_DAYS | ALL_TIMES => vec![scheduled],
        _ if DAYS.contains(&field) => vec![scheduled, (ALL_DAYS, false.into())],
        _ if TIMES.contains(&field) => vec![scheduled, (ALL_TIMES, false.into())],
        "dynamic-session-id-in-url" | "dynamic-session-id-description" => {
            vec![(SESSION, true.into())]
        }
        "data-guard-custom-pattern-list"
        | "data-guard-first-custom-characters-to-expose"
        | "data-guard-last-custom-characters-to-expose" => {
            vec![("data-guard-custom-patterns", true.into())]
        }
        "data-guard-exception-pattern-list" => {
            vec![("data-guard-exception-patterns", true.into())]
        }
        _ => vec![],
    }
}

/// True when both texts have the same lines, for a setting that is a set of
/// numbers.
pub(crate) fn same_codes(one: &str, other: &str) -> bool {
    let codes = |text: &str| -> BTreeSet<String> { text.lines().map(str::to_owned).collect() };
    codes(one) == codes(other)
}

/// Whether the field is a set of numbers, one on each line.
pub(crate) fn is_codes(kind: &Kind, field: &str) -> bool {
    field == "allowed-response-codes" && kind.path() == KIND
}

/// Adds the clear of each setting that a change of its switch removes, so that
/// the preview shows the loss and a revert gives the value back.
pub(crate) fn clear_details(baselines: &BTreeMap<ObjectRef, Observation>, plan: &mut Plan) {
    let mut lost = Vec::new();
    for op in &plan.operations {
        let (Some(switch), Some(policy)) = (op.field.as_deref(), baselines.get(&op.target)) else {
            continue;
        };
        for (name, state) in &policy.fields {
            let on = switches(&op.target.kind, name)
                .into_iter()
                .find(|(other, _)| *other == switch);
            let FieldState::Known {
                value,
                origin: Origin::Explicit,
            } = state
            else {
                continue;
            };
            let off = on.is_some_and(|(_, on)| op.change != Change::Set(on));
            let taken = |other: &(ObjectRef, _, _)| other.0 == op.target && other.1 == *name;
            if off && !lost.iter().any(taken) {
                lost.push((op.target.clone(), name.clone(), value.clone()));
            }
        }
    }
    for (target, name, value) in lost {
        let changes = |op: &Operation| op.target == target && op.field.as_ref() == Some(&name);
        if plan.operations.iter().any(changes) {
            continue;
        }
        let path = FieldPath::new([name.as_ref()]);
        if plan
            .differences
            .iter()
            .any(|d| d.key == target && d.path == path)
        {
            plan.blockers.push(blocker(
                Class::Invalid,
                "bigip.preview.path",
                format!("{target} {name} cannot stay: BIG-IP removes it with this change"),
                &target,
            ));
            continue;
        }
        plan.differences.push(Difference {
            key: target.clone(),
            path,
            before: FieldState::explicit(value.clone()),
            proposed: Proposed::Default,
            classification: Classification::ManagedChange,
            baseline: baselines[&target].provenance.revision,
        });
        plan.operations.push(Operation {
            target,
            field: Some(name),
            change: Change::Clear,
            inverse: Change::Set(value),
        });
    }
}

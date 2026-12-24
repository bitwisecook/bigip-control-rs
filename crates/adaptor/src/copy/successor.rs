// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A change that names an original after a switch to its copy. Traffic uses
//! the copy, so the plan compares the change with the copy: an equal state
//! needs no write, and another change is refused.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, ObjectRef, Observation, Origin, Presence, Value};
use bigip_planner::{Change, Classification, Difference, Edit, Operation, Plan, root};

use super::{access, logical_name, user_kinds, waf_actions};

type Baselines = BTreeMap<ObjectRef, Observation>;
/// The copy that traffic uses, for each object that gets traffic back.
type SwitchBack = BTreeMap<ObjectRef, ObjectRef>;

/// The names of the owner kind of `owner` that traffic uses.
fn used(baselines: &Baselines, owner: &ObjectRef) -> BTreeSet<String> {
    if crate::codec::asm::is_waf(&owner.kind) {
        let names = waf_actions(baselines).map(|(.., named)| named.into());
        names.collect()
    } else {
        access::named(baselines).map(|(_, named)| named).collect()
    }
}

/// The other generations of `owner` that traffic uses, when it does not use
/// `owner`: a switch put them in the place of `owner`.
fn successors(baselines: &Baselines, owner: &ObjectRef) -> Vec<ObjectRef> {
    let name = owner.name.as_deref().unwrap_or_default();
    let used = used(baselines, owner);
    if used.contains(name) {
        return vec![];
    }
    used.iter()
        .filter(|one| logical_name(one) == logical_name(name))
        .map(|one| ObjectRef::new(owner.kind.clone(), one))
        .collect()
}

/// The generations that traffic uses in the place of the owners of `key`.
/// Empty when traffic uses an owner, or when an owner has no copy.
fn in_effect(baselines: &Baselines, key: &ObjectRef, back: &SwitchBack) -> Vec<ObjectRef> {
    if user_kinds(&key.kind).is_empty() {
        return vec![];
    }
    let owners = match crate::cycle::cycle_of(&key.kind) {
        Some(cycle) => crate::cycle::owners_of(baselines, cycle, key),
        None => vec![key.clone()],
    };
    let mut out = Vec::new();
    for owner in owners {
        if back.contains_key(&owner) {
            return vec![];
        }
        let copies = successors(baselines, &owner);
        if copies.is_empty() {
            return vec![];
        }
        out.extend(copies);
    }
    out
}

/// The name in the generation of `copy`.
fn renamed(name: &str, copy: &ObjectRef) -> String {
    let copy = copy.name.as_deref().unwrap_or_default();
    let suffix = copy.strip_prefix(logical_name(copy)).unwrap_or_default();
    format!("{}{suffix}", logical_name(name))
}

/// The object of the copy in the place of `key`.
fn counterpart(key: &ObjectRef, copy: &ObjectRef) -> ObjectRef {
    let mut out = key.clone();
    if let Some(parent) = out.parent.as_deref_mut() {
        *parent = counterpart(parent, copy);
    } else {
        out.name = key.name.as_deref().map(|name| renamed(name, copy).into());
    }
    out
}

/// The objects of the copies that a plan for `names` compares, and that the
/// view does not have.
#[must_use]
pub fn to_read(baselines: &Baselines, names: &[ObjectRef]) -> Vec<ObjectRef> {
    let mut out = BTreeSet::new();
    for key in names.iter().map(root) {
        for copy in in_effect(baselines, key, &SwitchBack::new()) {
            out.insert(counterpart(key, &copy));
            out.insert(copy);
        }
    }
    out.retain(|key| !baselines.contains_key(key));
    out.into_iter().collect()
}

/// The switches back of the edits. One whose copy is no longer in effect is a
/// blocker, because a later change is in the place of the copy.
fn switch_back(plan: &mut Plan, baselines: &Baselines, edits: &[Edit]) -> SwitchBack {
    let mut out = SwitchBack::new();
    for edit in edits {
        let Edit::SwitchBack { key, copy } = edit else {
            continue;
        };
        let name = |key: &ObjectRef| key.name.as_deref().unwrap_or_default().to_owned();
        let used = used(baselines, key);
        let other = used.iter().find(|one| {
            logical_name(one) == logical_name(&name(key))
                && **one != name(key)
                && **one != name(copy)
        });
        if other.is_none() && used.contains(&name(copy)) {
            out.insert(key.clone(), copy.clone());
        } else if other.is_some() || !used.contains(&name(key)) {
            plan.blockers.push(
                Problem::new(
                    Class::Stale,
                    "bigip.revert.copy",
                    format!("traffic no longer uses {copy}, so {key} cannot take its place again"),
                )
                .target(key.to_string()),
            );
        }
    }
    out
}

/// The operation on an object of `copy`, as one on the object of `original`.
/// None for an operation outside the copy.
#[must_use]
pub fn on_original(op: &Operation, copy: &ObjectRef, original: &ObjectRef) -> Option<Operation> {
    let owner = op.owner();
    let of_copy = |name: &str| renamed(name, copy) == name;
    if user_kinds(&owner.kind).is_empty() || !of_copy(owner.name.as_deref()?) {
        return None;
    }
    let mut op = op.clone();
    op.target = counterpart(&op.target, original);
    for change in [&mut op.change, &mut op.inverse] {
        if let Change::Set(value) = change {
            rename(value, &|name| {
                (name.starts_with('/') && of_copy(name)).then(|| renamed(name, original))
            });
        }
    }
    Some(op)
}

fn rename(value: &mut Value, new: &dyn Fn(&str) -> Option<String>) {
    match value {
        Value::Text(text) => {
            if let Some(name) = new(text) {
                *text = name.into();
            }
        }
        Value::List(items) => items.iter_mut().for_each(|item| rename(item, new)),
        _ => {}
    }
}

/// Takes the operations out of the plan that the copy in effect already
/// has, and refuses the others. Gives the switches back that can go on: a
/// change of their objects reaches the users.
pub fn settle(plan: &mut Plan, baselines: &Baselines, edits: &[Edit]) -> SwitchBack {
    let back = switch_back(plan, baselines, edits);
    let mut settled: BTreeSet<ObjectRef> = BTreeSet::new();
    let mut refused: BTreeMap<ObjectRef, ObjectRef> = BTreeMap::new();
    // A field that the original already has can be different in the copy.
    let kept = plan
        .differences
        .iter()
        .filter(|one| one.classification == Classification::NoChange)
        .filter_map(|one| unchanged(baselines, one));
    for op in kept.chain(plan.operations.iter().cloned()) {
        let copies = in_effect(baselines, op.owner(), &back);
        match copies.iter().find(|copy| !holds(baselines, &op, copy)) {
            Some(copy) => {
                refused.insert(op.owner().clone(), copy.clone());
            }
            None if !copies.is_empty() => {
                settled.insert(op.owner().clone());
            }
            None => {}
        }
    }
    settled.retain(|owner| !refused.contains_key(owner));
    plan.operations.retain(|op| !settled.contains(op.owner()));
    plan.differences.retain(|one| {
        one.classification != Classification::ManagedChange || !settled.contains(root(&one.key))
    });
    for (owner, copy) in refused {
        plan.blockers.push(
            Problem::new(
                Class::Invalid,
                "bigip.copy.superseded",
                format!("traffic uses {copy} and not the original, so a change of {owner} has no effect on traffic: change the copy"),
            )
            .target(owner.to_string()),
        );
    }
    back
}

/// The state that an unchanged field keeps, as an operation. None for a whole
/// object, and for a part that the original does not have.
fn unchanged(baselines: &Baselines, one: &Difference) -> Option<Operation> {
    let (field, steps) = one.path.0.split_last()?;
    let mut at = baselines
        .get(root(&one.key))
        .and_then(|top| find(top, &one.key))?;
    for step in steps.chunks(2) {
        let [table, name] = step else { return None };
        at = at.parts.values().find(|part| {
            part.key.name.as_deref() == Some(&**name)
                && part.key.kind.path().rsplit('/').next() == Some(&**table)
        })?;
    }
    let change = match one.before.value() {
        Some(value) => Change::Set(value.clone()),
        None => Change::Clear,
    };
    Some(Operation {
        target: at.key.clone(),
        field: Some(field.clone()),
        inverse: change.clone(),
        change,
    })
}

/// True when the copy already has the result of the operation.
fn holds(baselines: &Baselines, op: &Operation, copy: &ObjectRef) -> bool {
    let target = counterpart(&op.target, copy);
    let Some(top) = baselines.get(root(&target)) else {
        return false;
    };
    if top.presence != Presence::Present {
        return false;
    }
    let found = find(top, &target);
    let field = |name: &str| found.map(|one| one.field(name));
    let has = |name: &str, value: &Value| {
        field(name).is_some_and(|state| state.value().is_some_and(|now| same(now, value, copy)))
    };
    match (&op.change, op.field.as_deref()) {
        (Change::Set(value), Some(name)) => has(name, value),
        (Change::Clear, Some(name)) => matches!(
            field(name),
            Some(
                FieldState::Unset
                    | FieldState::Known {
                        origin: Origin::Default { .. },
                        ..
                    }
            )
        ),
        (Change::Create(fields), None) => {
            found.is_some() && fields.iter().all(|(name, value)| has(name, value))
        }
        // A part of an object that was read in full.
        (Change::Delete, None) => found.is_none() && top.provenance.complete,
        _ => false,
    }
}

/// The observation of `target` in its root object.
fn find<'a>(top: &'a Observation, target: &ObjectRef) -> Option<&'a Observation> {
    match target.parent.as_deref() {
        None => Some(top),
        Some(parent) => {
            let parts = &find(top, parent)?.parts;
            parts.values().find(|part| part.key == *target)
        }
    }
}

/// True for equal values, where a name can be the one of the copy.
fn same(now: &Value, wanted: &Value, copy: &ObjectRef) -> bool {
    match (now, wanted) {
        (Value::Text(now), Value::Text(wanted)) => {
            now == wanted || (wanted.starts_with('/') && **now == *renamed(wanted, copy))
        }
        (Value::List(now), Value::List(wanted)) => {
            now.len() == wanted.len() && now.iter().zip(wanted).all(|(a, b)| same(a, b, copy))
        }
        _ => now == wanted,
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A change that names an original after a switch to its copy. Traffic uses
//! the copy, so the plan compares the change with the copy: an equal state
//! needs no write, and another change is refused.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, Form, Kind, ObjectRef, Observation, Origin, Presence, Value};
use bigip_planner::policy_text::{self, ACTIONS, RULE};
use bigip_planner::{Change, Classification, Desired, Difference, Edit, Operation, Plan, root};

use super::{access, logical_name, user_kinds, waf_actions};
use crate::cycle::draft;

type Baselines = BTreeMap<ObjectRef, Observation>;
/// The copy that traffic uses, for each object that gets traffic back.
type SwitchBack = BTreeMap<ObjectRef, ObjectRef>;

/// The names of the owner kind of `owner` that traffic uses.
fn used(baselines: &Baselines, owner: &ObjectRef) -> BTreeSet<String> {
    if crate::codec::asm::is_policy(&owner.kind) {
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

/// The data group with the generations of `original`, and the copies that the edits
/// need: [`check_used`] compares them.
#[must_use]
pub fn records(edits: &[Edit]) -> Vec<ObjectRef> {
    let mut out = Vec::new();
    for edit in edits {
        if let Edit::UseCopy { key, copy } = edit {
            out.extend([generations(key), copy.clone()]);
        }
    }
    out
}

/// The data group that records the generations of an object.
#[must_use]
pub fn generations(key: &ObjectRef) -> ObjectRef {
    let partition = crate::lock::partition(key);
    let group = super::generation_group(key);
    ObjectRef::new("ltm/data-group/internal", &format!("/{partition}/{group}"))
}

/// The copy that the records name as the one in effect.
fn recorded(baselines: &Baselines, original: &ObjectRef) -> Option<Box<str>> {
    let records = &baselines.get(&generations(original))?.parts;
    let mut records = records.values();
    let current = records.find(|one| one.key.name.as_deref() == Some("current"))?;
    match current.field("data").value()? {
        Value::Text(text) => Some(text.clone()),
        _ => None,
    }
}

/// The one copy that traffic uses in the place of `original`, if the records name it
/// and the device has it. `None` when traffic uses the original, or nothing uses
/// either.
///
/// # Errors
/// `invalid`, code `bigip.copy.superseded`, when traffic uses a copy and the records do
/// not name exactly that one.
pub fn present_copy(
    baselines: &Baselines,
    original: &ObjectRef,
) -> Result<Option<ObjectRef>, Problem> {
    let copies = successors(baselines, original);
    let recorded = recorded(baselines, original);
    match &copies[..] {
        [] => Ok(None),
        [copy]
            if recorded.is_some()
                && copy.name == recorded
                && baselines
                    .get(copy)
                    .is_some_and(|seen| seen.presence == Presence::Present) =>
        {
            Ok(Some(copy.clone()))
        }
        copies => {
            let names: Vec<&str> = copies.iter().filter_map(|c| c.name.as_deref()).collect();
            let text = format!(
                "traffic uses {} in the place of {original}, and the records of the SDK name {} as its copy: name the object to change",
                names.join(", "),
                recorded.as_deref().unwrap_or("none")
            );
            Err(Problem::new(Class::Invalid, "bigip.copy.superseded", text)
                .target(original.to_string()))
        }
    }
}

/// The edits, where each one of an original that a copy replaced names the copy.
/// `None` when there is no such edit. Each copy comes with an
/// [`Edit::UseCopy`], so each later plan checks that it is still the one in effect.
#[must_use]
pub fn on_copies(edits: &[Edit], baselines: &Baselines) -> Option<Vec<Edit>> {
    let mut out = edits.to_vec();
    let mut used: BTreeMap<ObjectRef, ObjectRef> = BTreeMap::new();
    for edit in &mut out {
        let original = root(edit.key()).clone();
        if matches!(
            edit,
            Edit::UseCopy { .. } | Edit::SwitchBack { .. } | Edit::AsNamed { .. }
        ) {
            continue;
        }
        // More than one copy stays under the name of the original, and `settle`
        // refuses the change.
        let [copy] = &in_effect(baselines, &original, &SwitchBack::new())[..] else {
            continue;
        };
        let owner = super::logical(copy);
        let name = original.name.as_deref().unwrap_or_default();
        if renamed(name, copy) == name {
            continue;
        }
        on_copy(edit, copy, baselines);
        used.insert(owner, copy.clone());
    }
    if used.is_empty() {
        return None;
    }
    out.retain(|edit| !matches!(edit, Edit::UseCopy { key, .. } if used.contains_key(key)));
    let used = used.into_iter();
    out.extend(used.map(|(key, copy)| Edit::UseCopy { key, copy }));
    Some(out)
}

/// The edit on the object of the copy. A value that names an object of the
/// original names that of the copy.
fn on_copy(edit: &mut Edit, copy: &ObjectRef, baselines: &Baselines) {
    let names: BTreeSet<&str> = baselines
        .keys()
        .filter_map(|key| key.name.as_deref())
        .collect();
    let of_copy = |name: &str| {
        let new = renamed(name, copy);
        (name.starts_with('/') && new != name && names.contains(&*new)).then_some(new)
    };
    match edit {
        Edit::Set { value, .. } => rename(value, &of_copy),
        Edit::Add { fields, .. } | Edit::Ensure { fields, .. } | Edit::Restore { fields, .. } => {
            for value in fields.values_mut() {
                rename(value, &of_copy);
            }
        }
        Edit::Converge { desired, .. } => {
            for one in desired.values_mut() {
                if let Desired::Value(value) = one {
                    rename(value, &of_copy);
                }
            }
        }
        _ => {}
    }
    let key = edit.key_mut();
    *key = counterpart(key, copy);
}

/// Refuses each change of a copy that was asked for under the name of the original,
/// unless the copy is still the one in effect. The warnings name both.
pub fn check_used(plan: &mut Plan, baselines: &Baselines, edits: &[Edit]) -> Vec<Problem> {
    let mut warnings = Vec::new();
    for edit in edits {
        let Edit::UseCopy { key, copy } = edit else {
            continue;
        };
        match present_copy(baselines, key) {
            Ok(Some(now)) if now == *copy => {
                let text = format!(
                    "a change of {key} goes to {copy}, the copy of it that traffic uses"
                );
                let one = Problem::new(Class::Invalid, "bigip.copy.followed", text);
                warnings.push(one.target(key.to_string()).operation("adaptor.preview"));
            }
            Ok(_) => plan.blockers.push(
                Problem::new(
                    Class::Stale,
                    "bigip.copy.superseded",
                    format!("traffic no longer uses {copy} in the place of {key}: start a new transaction"),
                )
                .target(key.to_string()),
            ),
            Err(problem) => plan.blockers.push(problem),
        }
    }
    warnings
}

/// The rule whose actions the edit gives, and the text of them.
fn given_actions(edit: &mut Edit) -> Option<(ObjectRef, &mut Value)> {
    let is_rule = |key: &ObjectRef| key.kind.path() == RULE;
    match edit {
        Edit::Set { key, path, value } => match &*path.0 {
            [field] if is_rule(key) && **field == *ACTIONS => Some((key.clone(), value)),
            [rules, rule, field]
                if key.kind.path() == "ltm/policy"
                    && **rules == *"rules"
                    && **field == *ACTIONS =>
            {
                Some((key.clone().part(RULE, rule), value))
            }
            _ => None,
        },
        Edit::Add { key, fields } | Edit::Ensure { key, fields } if is_rule(key) => {
            Some((key.clone(), fields.get_mut(ACTIONS)?))
        }
        Edit::Converge { key, desired, .. } if is_rule(key) => match desired.get_mut(ACTIONS)? {
            Desired::Value(value) => Some((key.clone(), value)),
            _ => None,
        },
        _ => None,
    }
}

/// The copies of the WAF policy `original` in the place of it: those that the
/// rule names, or else those that its LTM policy names. Empty when the original
/// is in use.
fn copies_in_place(baselines: &Baselines, rule: &ObjectRef, original: &str) -> BTreeSet<Box<str>> {
    let generations = |of_rule: bool| -> BTreeSet<Box<str>> {
        waf_actions(baselines)
            .filter(|(policy, one, ..)| *policy == root(rule) && (!of_rule || *one == rule))
            .map(|(.., named)| named)
            .filter(|named| logical_name(named) == original)
            .collect()
    };
    let mut found = generations(true);
    if found.is_empty() {
        found = generations(false);
    }
    if found.contains(original) {
        found.clear();
    }
    found
}

/// The virtual server and the name of a profile that the edit writes on it, or
/// that it needs there. A delete names the profile that it means.
fn given_profile(edit: &mut Edit) -> Option<(ObjectRef, &mut Box<str>)> {
    const PROFILES: &str = "profiles";
    let is_server = |key: &ObjectRef| key.kind.path() == "ltm/virtual";
    match edit {
        Edit::RequireLink { key, field, name } if is_server(key) && **field == *PROFILES => {
            Some((key.clone(), name))
        }
        Edit::Set { key, path, .. } if is_server(key) => match &mut *path.0 {
            [field, name, ..] if **field == *PROFILES => Some((key.clone(), name)),
            _ => None,
        },
        Edit::Set { key, .. }
        | Edit::Add { key, .. }
        | Edit::Ensure { key, .. }
        | Edit::Converge { key, .. }
            if key.kind.path() == "ltm/virtual/profiles" =>
        {
            Some((root(key).clone(), key.name.as_mut()?))
        }
        _ => None,
    }
}

/// The copies of the access profile `original` on the virtual server. Empty when
/// the original is there.
fn profiles_in_place(
    baselines: &Baselines,
    server: &ObjectRef,
    original: &str,
) -> BTreeSet<Box<str>> {
    let parts = baselines.get(server).map(|seen| seen.parts.values());
    let found: BTreeSet<Box<str>> = parts
        .into_iter()
        .flatten()
        .filter(|part| part.key.kind.path() == "ltm/virtual/profiles")
        .filter_map(|part| part.key.name.clone())
        .filter(|name| logical_name(name) == original)
        .collect();
    if found.contains(original) {
        return BTreeSet::new();
    }
    found
}

/// What a plan says about the names that the edits do not get.
#[derive(Debug, Default)]
pub struct Kept {
    /// One for each name that stays that of a copy.
    pub warnings: Vec<Problem>,
    /// One for each name that no single copy has.
    pub blockers: Vec<Problem>,
}

impl Kept {
    /// The one copy that stays in the place of the original.
    fn one<'a>(
        &mut self,
        user: &ObjectRef,
        original: &str,
        copies: &'a BTreeSet<Box<str>>,
    ) -> Option<&'a str> {
        if copies.len() > 1 {
            let copies: Vec<&str> = copies.iter().map(AsRef::as_ref).collect();
            let text = format!(
                "{user} names {original}, and traffic uses more than one copy of it: name one of {}",
                copies.join(", ")
            );
            let unclear = Problem::new(Class::Invalid, "bigip.copy.superseded", text);
            self.blockers.push(unclear.target(user.to_string()));
            return None;
        }
        copies.first().map(AsRef::as_ref)
    }

    fn warn(&mut self, user: &ObjectRef, original: &str, copy: &str) {
        let text = format!(
            "{user} keeps {copy}, the copy of {original} that traffic uses: only a revert gives the original its traffic again"
        );
        let one = Problem::new(Class::Invalid, "bigip.copy.kept", text);
        self.warnings
            .push(one.target(user.to_string()).operation("adaptor.preview"));
    }
}

/// The edits, where the actions of a rule and the profiles of a virtual server that
/// name an original keep the copy that a switch put in its place. So a program can
/// apply the same edits again.
#[must_use]
pub fn keep_copies<'a>(edits: &'a [Edit], baselines: &Baselines) -> (Cow<'a, [Edit]>, Kept) {
    let exact: BTreeSet<&ObjectRef> = edits
        .iter()
        .filter_map(|edit| match edit {
            Edit::AsNamed { key } => Some(root(key)),
            _ => None,
        })
        .collect();
    let mut out = Cow::Borrowed(edits);
    let mut kept = Kept::default();
    for (at, edit) in edits.iter().enumerate() {
        if exact.contains(root(edit.key())) {
            continue;
        }
        let mut edit = edit.clone();
        if let Edit::RequireLink { key, field, name } = &mut edit
            && key.kind.path() == RULE
            && **field == *"policy"
        {
            let copies = copies_in_place(baselines, key, name);
            if let Some(copy) = kept.one(key, name, &copies) {
                *name = copy.into();
                out.to_mut()[at] = edit;
            }
            continue;
        }
        let required = edit.is_requirement();
        if let Some((server, name)) = given_profile(&mut edit) {
            let copies = profiles_in_place(baselines, &server, name);
            if let Some(copy) = kept.one(&server, name, &copies) {
                if !required {
                    kept.warn(&server, name, copy);
                }
                *name = copy.into();
                out.to_mut()[at] = edit;
            }
            continue;
        }
        let Some((rule, value)) = given_actions(&mut edit) else {
            continue;
        };
        let Value::Text(text) = &*value else { continue };
        let Ok(terms) = policy_text::parse(ACTIONS, text) else {
            continue;
        };
        let named: BTreeSet<String> = terms
            .iter()
            .filter_map(|term| term.settings().get("policy")?.first().cloned())
            .collect();
        for original in named {
            let copies = copies_in_place(baselines, &rule, &original);
            let Some(copy) = kept.one(&rule, &original, &copies) else {
                continue;
            };
            if draft::rename(value, &original, copy) {
                kept.warn(&rule, &original, copy);
            }
        }
        out.to_mut()[at] = edit;
    }
    (out, kept)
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

fn is_one_block(kind: &Kind, field: &str) -> bool {
    let known = crate::schema().get(kind).and_then(|known| known.get(field));
    known.is_some_and(|field| matches!(field.form, Form::Block(_)))
}

/// Whether a field of a kind has parts of this kind. The field can have another
/// name than the kind, such as `urls` and `asm/policies/url`. Parts that no field
/// holds are under the last word of their kind.
fn holds_kind(kind: &Kind, field: &str, part: &Observation) -> bool {
    let known = crate::schema().get(kind).and_then(|known| known.get(field));
    match known.map(|field| &field.form) {
        Some(Form::Parts(kind)) => part.key.kind == *kind,
        _ => part.key.kind.path().rsplit('/').next() == Some(field),
    }
}

/// The state that an unchanged field keeps, as an operation. None for a whole
/// object, and for a part that the original does not have.
fn unchanged(baselines: &Baselines, one: &Difference) -> Option<Operation> {
    let (field, steps) = one.path.0.split_last()?;
    let mut at = baselines
        .get(root(&one.key))
        .and_then(|top| find(top, &one.key))?;
    let mut steps = steps.iter();
    while let Some(table) = steps.next() {
        at = match at.blocks.get(table) {
            Some(blocks) if is_one_block(&at.key.kind, table) => blocks.first()?,
            Some(blocks) => {
                let name = steps.next()?;
                blocks
                    .iter()
                    .find(|one| one.key.name.as_ref() == Some(name))?
            }
            None => {
                let name = steps.next()?;
                at.parts.values().find(|part| {
                    part.key.name.as_ref() == Some(name) && holds_kind(&at.key.kind, table, part)
                })?
            }
        };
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

#[cfg(test)]
mod tests {
    use bigip_object::Provenance;
    use bigip_planner::FieldPath;

    use super::*;

    fn seen(key: &ObjectRef, fields: &[(&str, &Value)]) -> Observation {
        let provenance = Provenance {
            source: "rest".into(),
            revision: None,
            complete: true,
        };
        let mut seen = Observation::present("a", key.clone(), provenance);
        for (name, value) in fields {
            let state = FieldState::explicit((*value).clone());
            seen.fields.insert((*name).into(), state);
        }
        seen
    }

    /// The entry of the original has the value that the change asks for, and the
    /// entry of the copy, which traffic uses, has another one.
    #[test]
    fn a_change_that_only_the_original_has_is_refused_for_each_list_of_a_policy() {
        let policy = Kind::new("asm/policy");
        let original = ObjectRef::new(policy.clone(), "/P/waf");
        let digest = "a".repeat(64);
        let copy = ObjectRef::new(policy.clone(), &crate::copy::copy_name("/P/waf", &digest));
        let rules = ObjectRef::new("ltm/policy", "/P/rules");
        let rule = rules.clone().part("ltm/policy/rules", "one");
        let action = rule.clone().part("ltm/policy/rules/actions", "0");

        let known = crate::schema().get(&policy).unwrap();
        let lists = known.fields.iter().filter_map(|field| match &field.form {
            Form::Parts(kind) => Some((&field.name, kind)),
            _ => None,
        });
        let mut checked = 0;
        for (list, kind) in lists {
            let part = crate::schema().get(kind).unwrap();
            let Some(field) = part.fields.iter().find(|f| f.form == Form::Text) else {
                continue;
            };
            let (wanted, other) = (Value::from("wanted"), Value::from("other"));
            let with_entry = |owner: &ObjectRef, value: &Value| {
                let entry = owner.clone().part(kind.clone(), "one");
                let mut policy = seen(owner, &[]);
                let entry = seen(&entry, &[(&*field.name, value)]);
                policy.parts.insert("one".into(), entry);
                (owner.clone(), policy)
            };
            let used = Value::from(copy.name.as_deref().unwrap());
            let mut server_rules = seen(&rules, &[]);
            let mut with_action = seen(&rule, &[]);
            let action = seen(&action, &[("policy", &used)]);
            with_action.parts.insert("0".into(), action);
            server_rules.parts.insert("one".into(), with_action);

            for (in_copy, codes) in [(&other, &["bigip.copy.superseded"][..]), (&wanted, &[])] {
                let baselines: Baselines = [
                    with_entry(&original, &wanted),
                    with_entry(&copy, in_copy),
                    (rules.clone(), server_rules.clone()),
                ]
                .into();
                let edits = [Edit::Set {
                    key: original.clone(),
                    path: FieldPath::new([&**list, "one", &*field.name]),
                    value: wanted.clone(),
                }];
                let mut plan = bigip_planner::plan_with(&baselines, &edits, Some(crate::schema()));
                assert_eq!(plan.blockers, [], "{list}");
                assert_eq!(plan.operations, [], "{list}");
                settle(&mut plan, &baselines, &edits);
                let found: Vec<_> = plan.blockers.iter().map(|b| b.code.clone()).collect();
                assert_eq!(found, codes, "{list}");
            }
            checked += 1;
        }
        assert!(checked >= 25, "{checked}");
    }
}

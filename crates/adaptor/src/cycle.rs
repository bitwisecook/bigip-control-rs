// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Apply cycles. In some modules a write stores a change, and a second
//! operation puts it into effect. The catalogue describes each cycle as
//! data; this module runs it from those facts, with no rule for one module.
//!
//! - **Plan.** [`arrange`] finds the owner of each changed member through the
//!   links of the view, groups the stores of each owner, and adds one apply
//!   after them. A unit that links an owner, such as a virtual server that
//!   attaches an access profile, moves after its apply.
//! - **Draft.** For an owner whose stored version is a draft of its own, as
//!   for an LTM policy, the stores go to the draft, and the publish goes in
//!   the same fenced transaction. A publish never runs two times: with no
//!   draft it fails. The draft is made in a step of its own before, because
//!   the device does not show a draft that a transaction made to the later
//!   commands of the same transaction.
//! - **Increment.** For an owner whose stored version is a revision, as for
//!   an access profile, the apply is a unit of its own after the stores. Its
//!   fence names the attempt, and a higher active revision alone proves only
//!   that some apply ran.
//! - **Load.** [`rest_activation`] and [`tmsh_activation`] read the markers
//!   that the catalogue names, so `load` gives the activation of each owner.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use bigip_call::{Class, Problem};
use bigip_object::{
    Activation, Applier, FieldState, Form, Kind, ObjectRef, Observation, Presence, Unapplied,
    Value, catalogue::Part,
};
use serde_json::{Value as Json, json};

use crate::port::{Guarantee, Need, Step, Unit, fence_name};

/// How the device keeps a stored change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored {
    /// A revision of the owner.
    Revision,
    /// A copy of its own in this folder, until the apply.
    Draft(Box<str>),
}

/// The apply of a cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apply {
    /// The generation action `increment` of an access profile.
    Increment,
    /// The publish of a draft.
    Publish,
    /// A task of a service, as for a WAF policy.
    Task,
    /// No apply: the device puts the change into effect by itself.
    None,
}

/// One cycle, from its record in the catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle {
    /// The kind that an apply acts on.
    pub owner: Kind,
    /// The kinds that the apply covers. A kind that ends in `/*` covers
    /// every kind under it.
    pub members: Vec<Box<str>>,
    /// `kind.field` of a member that is outside the cycle.
    pub outside: Vec<Box<str>>,
    /// How the device keeps a stored change.
    pub stored: Stored,
    /// The apply.
    pub apply: Apply,
    /// False when a second apply has an effect of its own, or fails.
    pub idempotent: bool,
    /// Who can put a change into effect.
    pub applier: Applier,
    /// The field that gives the revision in effect.
    pub active: Option<Box<str>>,
    /// How each driver reads `unapplied`.
    pub markers: BTreeMap<Box<str>, Box<str>>,
    /// The seconds that a marker needs to show a change.
    pub settle: u64,
    /// The effect of an apply on traffic.
    pub traffic: Option<Box<str>>,
    /// The name in messages.
    pub display: Box<str>,
}

impl Cycle {
    /// True when the cycle covers this kind.
    #[must_use]
    pub fn covers(&self, kind: &Kind) -> bool {
        let path = kind.path();
        self.members
            .iter()
            .any(|member| match member.strip_suffix("/*") {
                Some(stem) => path.strip_prefix(stem).is_some_and(|r| r.starts_with('/')),
                None => **member == *path,
            })
    }

    /// True when a change of this field is inside the cycle. A field
    /// without evidence is inside.
    #[must_use]
    pub fn inside(&self, kind: &Kind, field: Option<&str>) -> bool {
        let Some(field) = field else { return true };
        let id = format!("{}.{field}", kind.path());
        !self.outside.iter().any(|outside| **outside == *id)
    }

    /// The draft of an owner: the same name in the draft folder.
    #[must_use]
    pub fn draft_of(&self, owner: &ObjectRef) -> Option<ObjectRef> {
        let Stored::Draft(folder) = &self.stored else {
            return None;
        };
        let name = owner.name.as_deref()?;
        let (partition, last) = name.trim_start_matches('/').split_once('/')?;
        // A policy in a folder of its own is not supported: the draft
        // folder is under the partition.
        (!last.contains('/'))
            .then(|| ObjectRef::new(owner.kind.clone(), &format!("/{partition}/{folder}/{last}")))
    }
}

/// Every cycle in the catalogue.
#[must_use]
pub fn cycles() -> &'static [Cycle] {
    static CYCLES: OnceLock<Vec<Cycle>> = OnceLock::new();
    CYCLES.get_or_init(|| {
        crate::catalogue()
            .records_of(Part::Cycle, "cycle")
            .map(|record| {
                let list = |name: &str| -> Vec<Box<str>> {
                    record
                        .get(name)
                        .into_iter()
                        .flat_map(|text| text.split(','))
                        .map(str::trim)
                        .filter(|item| !item.is_empty())
                        .map(Into::into)
                        .collect()
                };
                let stored = match record.get("stored") {
                    Some("draft") => {
                        Stored::Draft(record.get("draft-folder").unwrap_or("Drafts").into())
                    }
                    _ => Stored::Revision,
                };
                let apply = match record.get("apply") {
                    Some("increment") => Apply::Increment,
                    Some("publish") => Apply::Publish,
                    Some("task") => Apply::Task,
                    _ => Apply::None,
                };
                let applier = match record.get("applier") {
                    Some("device") => Applier::Device,
                    Some("both") => Applier::Both,
                    _ => Applier::Plan,
                };
                let markers = record.facts.iter().filter_map(|(fact, value)| {
                    Some((fact.strip_prefix("marker.")?.into(), value.clone()))
                });
                Cycle {
                    owner: Kind::new(&record.id),
                    members: list("members"),
                    outside: list("outside"),
                    stored,
                    apply,
                    idempotent: record.get("idempotent") != Some("no"),
                    applier,
                    active: record.get("active").map(Into::into),
                    markers: markers.collect(),
                    settle: record
                        .get("settle")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    traffic: record.get("traffic").map(Into::into),
                    display: record.get("display").unwrap_or(&record.id).into(),
                }
            })
            .collect()
    })
}

/// The cycle that covers a kind.
#[must_use]
pub fn cycle_of(kind: &Kind) -> Option<&'static Cycle> {
    cycles().iter().find(|cycle| cycle.covers(kind))
}

/// The cycle whose owner is this kind.
#[must_use]
pub fn owned_by(kind: &Kind) -> Option<&'static Cycle> {
    cycles().iter().find(|cycle| cycle.owner == *kind)
}

/// The kinds that a read of a member reads in full, so that its owner is in
/// the view: the owner kind, and each member kind with a link to a member.
/// None for an owner or a kind outside every cycle.
#[must_use]
pub fn reach(kind: &Kind) -> Vec<Kind> {
    let Some(cycle) = cycle_of(kind) else {
        return vec![];
    };
    if cycle.owner == *kind {
        return vec![];
    }
    let schema = crate::schema();
    let mut kinds = vec![cycle.owner.clone()];
    for member in &cycle.members {
        if member.ends_with("/*") {
            continue;
        }
        let member = Kind::new(member);
        let links = schema.get(&member).is_some_and(|known| {
            known.fields.iter().any(|field| match &field.form {
                Form::Link(to) | Form::Links(to) => to.iter().any(|t| cycle.covers(t)),
                _ => false,
            })
        });
        if links && !kinds.contains(&member) {
            kinds.push(member);
        }
    }
    kinds
}

/// The owners of a changed member: each object of the owner kind that
/// reaches the member through links of the view. A member of the owner kind
/// is its own owner.
#[must_use]
pub fn owners_of(
    baselines: &BTreeMap<ObjectRef, Observation>,
    cycle: &Cycle,
    key: &ObjectRef,
) -> Vec<ObjectRef> {
    if key.kind == cycle.owner {
        return vec![key.clone()];
    }
    let mut owners = Vec::new();
    let mut seen = vec![key.clone()];
    let mut next = vec![key.clone()];
    while let Some(target) = next.pop() {
        for user in users_of(baselines, &target) {
            if seen.contains(&user) {
                continue;
            }
            seen.push(user.clone());
            if user.kind == cycle.owner {
                owners.push(user);
            } else if cycle.covers(&user.kind) {
                next.push(user);
            }
        }
    }
    owners.sort();
    owners
}

/// The objects whose link fields name the target.
fn users_of(baselines: &BTreeMap<ObjectRef, Observation>, target: &ObjectRef) -> Vec<ObjectRef> {
    let Some(name) = target.name.as_deref() else {
        return vec![];
    };
    let schema = crate::schema();
    let mut users = Vec::new();
    for observation in baselines.values() {
        if observation.presence != Presence::Present {
            continue;
        }
        let Some(known) = schema.get(&observation.key.kind) else {
            continue;
        };
        let links = observation.fields.iter().any(|(field, state)| {
            let Some(Form::Link(kinds) | Form::Links(kinds)) = known.get(field).map(|f| &f.form)
            else {
                return false;
            };
            kinds.contains(&target.kind) && names(state).any(|n| n == name)
        });
        if links {
            users.push(observation.key.clone());
        }
    }
    users
}

fn names(state: &FieldState) -> impl Iterator<Item = &str> {
    let values: Vec<&Value> = match state.value() {
        Some(Value::List(items)) => items.iter().collect(),
        Some(value) => vec![value],
        None => vec![],
    };
    values.into_iter().filter_map(|value| match value {
        Value::Text(text) => Some(&**text),
        _ => None,
    })
}

/// The driver of a unit, from its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Driver {
    Rest,
    Tmsh,
}

fn driver_of(unit: &Unit) -> Driver {
    match unit.steps.first() {
        Some(Step::Tmsh { .. } | Step::TmshMerge { .. }) => Driver::Tmsh,
        _ => Driver::Rest,
    }
}

fn blocker(code: &str, message: String, key: &ObjectRef) -> Problem {
    Problem::new(Class::Invalid, code, message).target(key.to_string())
}

/// Adds the cycle steps to the units of a change: the draft and the publish
/// of an owner with a draft, and one apply after the stores of each owner
/// with a revision. A unit that links an owner moves after its apply.
///
/// A change of a WAF policy that traffic uses goes to a staged copy: see
/// [`crate::copy`]. `tmsh` says that the other units go in a tmsh `cli
/// transaction`, so the switch steps of a copy do too.
///
/// # Errors
/// `invalid` when a changed member has no owner in the view, when an owner
/// has a draft that no plan of this session made, for a draft of a name
/// in a folder, or for a copy whose users are not in the view.
pub fn arrange(
    baselines: &BTreeMap<ObjectRef, Observation>,
    units: Vec<Unit>,
    tmsh: bool,
) -> Result<Vec<Unit>, Problem> {
    let mut out: Vec<Unit> = Vec::new();
    // Each owner with a revision, with the index after its last store.
    let mut applies: Vec<(ObjectRef, &Cycle, Driver, usize)> = Vec::new();
    for unit in units {
        let Some(cycle) = cycle_of(&unit.key.kind) else {
            out.push(unit);
            continue;
        };
        let inside = unit.operations.is_empty()
            || unit
                .operations
                .iter()
                .any(|op| cycle.inside(&op.owner().kind, op.field.as_deref()));
        match cycle.apply {
            Apply::Publish => out.extend(drafted(baselines, cycle, unit)?),
            // The WAF service takes the apply as the last request of the
            // bulk task of the stores, so both commit together.
            Apply::Task if unit.route == crate::waf::ROUTE && !unit.operations.is_empty() => {
                pending(baselines, cycle, &unit.key)?;
                let attached = baselines.get(&unit.key).is_some_and(crate::copy::attached);
                if attached {
                    out.extend(waf_copied(baselines, unit, tmsh)?);
                } else {
                    out.push(applied_in_task(unit));
                }
            }
            Apply::Increment if inside => {
                let owners = owners_of(baselines, cycle, &unit.key);
                if owners.is_empty() {
                    return Err(blocker(
                        "bigip.cycle.owner",
                        format!(
                            "no {} in the view uses {}, so its apply cannot be planned; load the {} with its policy",
                            cycle.display, unit.key, cycle.display
                        ),
                        &unit.key,
                    ));
                }
                let driver = driver_of(&unit);
                let deleted = unit
                    .operations
                    .iter()
                    .any(|op| op.change == bigip_planner::Change::Delete && op.target == unit.key);
                out.push(unit);
                for owner in owners {
                    // A deleted owner has nothing to apply.
                    if deleted && owners_deleted(&out, &owner) {
                        continue;
                    }
                    match applies.iter_mut().find(|(o, ..)| *o == owner) {
                        Some(entry) => entry.3 = out.len(),
                        None => applies.push((owner, cycle, driver, out.len())),
                    }
                }
            }
            _ => out.push(unit),
        }
    }
    // Insert each apply after its last store, from the end, so the indexes
    // hold.
    for (owner, cycle, ..) in &applies {
        pending(baselines, cycle, owner)?;
    }
    applies.sort_by_key(|entry| std::cmp::Reverse(entry.3));
    for (owner, cycle, driver, at) in applies {
        let active = baselines
            .get(&owner)
            .and_then(|o| o.activation.as_ref().and_then(|a| a.active))
            .or_else(|| active_field(baselines, cycle, &owner));
        let apply = match driver {
            Driver::Rest => crate::rest::access_apply_unit(owner.clone(), active),
            Driver::Tmsh => tmsh_increment(owner.clone(), active),
        };
        out.insert(at, apply);
        exposed_after(&mut out, &owner, at);
    }
    Ok(out)
}

/// The units of a change of a WAF policy that traffic uses: stage a copy,
/// store the change in it and apply it, then switch each LTM policy that
/// enables the policy to the copy, with the record of generations.
fn waf_copied(
    baselines: &BTreeMap<ObjectRef, Observation>,
    unit: Unit,
    tmsh: bool,
) -> Result<Vec<Unit>, Problem> {
    let source = unit.key.clone();
    let source_name = source.name.as_deref().unwrap_or_default().to_owned();
    let users = crate::copy::waf_users(baselines, &source_name);
    if users.is_empty() {
        return Err(blocker(
            "bigip.copy.cascade",
            format!(
                "{source} is attached to traffic, so a change goes to a copy, and the switch changes the LTM policies that enable it; load each LTM policy that enables {source}"
            ),
            &source,
        ));
    }
    let copy_name = crate::copy::copy_name(&source_name, &unit.baseline_digest);
    let copy = ObjectRef::new(source.kind.clone(), &copy_name);
    let mut out = vec![crate::copy::waf_copy_unit(&source, &copy)];
    out.push(applied_in_task(rekeyed(unit, &source, &copy)));
    let ltm = owned_by(&Kind::new("ltm/policy"));
    let mut policies: Vec<&ObjectRef> = users.iter().map(|(p, ..)| p).collect();
    policies.dedup();
    for policy in policies {
        let steps = users
            .iter()
            .filter(|(p, ..)| p == policy)
            .map(|(_, rule, action)| {
                crate::copy::retarget_step(policy, rule, action, &copy_name, tmsh)
            })
            .collect();
        let baseline = baselines.get(policy);
        let digest = format!("{copy_name} {}", baseline.map_or(0, |o| o.parts.len()));
        // The steps change the draft, which the switch publishes.
        let route = if tmsh {
            crate::tmsh::ROUTE
        } else {
            crate::rest::OBJECT_ROUTE
        };
        let retarget = Unit {
            key: policy.clone(),
            route: route.into(),
            guarantee: Guarantee::AtomicFenced,
            baseline: baseline.and_then(|o| o.provenance.revision),
            fence: fence_name(policy, &digest),
            guard: vec![],
            joined: vec![],
            baseline_digest: digest,
            steps,
            footprint: vec![policy.to_string()],
            expect: vec![],
            needs: vec![Need {
                kind: policy.kind.path(),
                operation: "publish".into(),
                route: route.into(),
            }],
            operations: vec![],
        };
        match ltm {
            Some(cycle) => out.extend(drafted(baselines, cycle, retarget)?),
            None => out.push(retarget),
        }
    }
    out.push(crate::copy::generation_unit(
        &source,
        &copy_name,
        &source_name,
        tmsh,
    ));
    Ok(out)
}

/// A unit of `source` that acts on `copy`: its key, and each operation and
/// expectation under it.
fn rekeyed(mut unit: Unit, source: &ObjectRef, copy: &ObjectRef) -> Unit {
    fn swap(key: &mut ObjectRef, source: &ObjectRef, copy: &ObjectRef) {
        if key == source {
            *key = copy.clone();
        } else if let Some(parent) = key.parent.as_deref_mut() {
            swap(parent, source, copy);
        }
    }
    unit.key = copy.clone();
    for op in &mut unit.operations {
        swap(&mut op.target, source, copy);
    }
    for expect in &mut unit.expect {
        swap(&mut expect.target, source, copy);
    }
    unit.footprint = vec![copy.to_string()];
    unit
}

/// Refuses an owner whose stored changes, made by no plan of this session,
/// are not in effect: the apply would put them into effect too. With no
/// marker, the cycle counts as pending. An owner that the change makes has
/// nothing stored.
/// A WAF bulk unit with the apply of its policy as its last request.
fn applied_in_task(mut unit: Unit) -> Unit {
    unit.steps.push(crate::waf::apply_step());
    unit.needs.push(Need {
        operation: "apply".into(),
        kind: unit.key.kind.path(),
        route: unit.route.clone(),
    });
    unit
}

fn pending(
    baselines: &BTreeMap<ObjectRef, Observation>,
    cycle: &Cycle,
    owner: &ObjectRef,
) -> Result<(), Problem> {
    let Some(observation) = baselines.get(owner) else {
        return Ok(());
    };
    if observation.presence != Presence::Present {
        return Ok(());
    }
    match observation.activation.as_ref().map(|a| a.unapplied) {
        Some(Unapplied::No) => Ok(()),
        Some(Unapplied::Yes) => Err(blocker(
            "bigip.cycle.pending",
            format!(
                "{owner} has stored changes that are not in effect and that this plan did not make; its apply would put them into effect too"
            ),
            owner,
        )),
        _ => Err(blocker(
            "bigip.cycle.unknown",
            format!(
                "no marker shows whether {owner} has stored changes that are not in effect, so the {} counts as pending; load it through a driver that reads the marker",
                cycle.display
            ),
            owner,
        )),
    }
}

/// True when a unit before deletes the owner.
fn owners_deleted(units: &[Unit], owner: &ObjectRef) -> bool {
    units.iter().any(|unit| {
        unit.operations
            .iter()
            .any(|op| op.change == bigip_planner::Change::Delete && op.target == *owner)
    })
}

fn active_field(
    baselines: &BTreeMap<ObjectRef, Observation>,
    cycle: &Cycle,
    owner: &ObjectRef,
) -> Option<u64> {
    let field = cycle.active.as_deref()?;
    match baselines.get(owner)?.fields.get(field)?.value()? {
        Value::Integer(n) => u64::try_from(*n).ok(),
        _ => None,
    }
}

/// Moves each unit before the apply at `at` that links the owner, and is
/// not a member of its cycle, after the apply.
fn exposed_after(units: &mut Vec<Unit>, owner: &ObjectRef, at: usize) {
    let name = owner.name.as_deref().unwrap_or_default();
    let cycle = owned_by(&owner.kind);
    let mut index = 0;
    let mut apply = at;
    while index < apply {
        let member = cycle.is_some_and(|c| c.covers(&units[index].key.kind));
        let links = units[index]
            .steps
            .iter()
            .any(|step| step.native().contains(name));
        if !member && links {
            let unit = units.remove(index);
            units.insert(apply, unit);
            apply -= 1;
        } else {
            index += 1;
        }
    }
}

/// The units of a change to an owner with a draft: a unit that makes the
/// draft when the owner is published, then the unit that writes the draft
/// and publishes it, with one fence.
fn drafted(
    baselines: &BTreeMap<ObjectRef, Observation>,
    cycle: &Cycle,
    mut unit: Unit,
) -> Result<Vec<Unit>, Problem> {
    let owner = unit.key.clone();
    let deletes = unit.operations.iter().any(|op| {
        op.change == bigip_planner::Change::Delete && op.target == owner && op.field.is_none()
    });
    if deletes {
        return Ok(vec![unit]);
    }
    let draft = cycle.draft_of(&owner).ok_or_else(|| {
        blocker(
            "bigip.cycle.folder",
            format!("{owner} is in a folder; a draft of it is not supported"),
            &owner,
        )
    })?;
    let present = baselines
        .get(&owner)
        .is_some_and(|o| o.presence == Presence::Present);
    let pending = baselines
        .get(&owner)
        .and_then(|o| o.activation.as_ref())
        .is_some_and(|a| a.unapplied == Unapplied::Yes)
        || baselines
            .get(&draft)
            .is_some_and(|o| o.presence == Presence::Present);
    if pending {
        return Err(blocker(
            "bigip.cycle.pending",
            format!(
                "{owner} has a draft with changes that this plan did not make; a publish would put them into effect too"
            ),
            &owner,
        ));
    }
    let driver = driver_of(&unit);
    let (owner_name, draft_name) = (
        owner.name.as_deref().unwrap_or_default().to_owned(),
        draft.name.as_deref().unwrap_or_default().to_owned(),
    );
    let mut out = Vec::new();
    if present {
        out.push(create_draft(&unit, driver, &owner_name));
    }
    let folder = match &cycle.stored {
        Stored::Draft(folder) => folder.to_string(),
        Stored::Revision => String::new(),
    };
    for step in &mut unit.steps {
        to_draft(step, &owner, &owner_name, &draft_name, &folder);
    }
    unit.steps.push(match driver {
        Driver::Rest => Step::Rest {
            method: "POST".into(),
            path: format!("/mgmt/tm/{}", owner.kind.path()),
            body: json!({"command": "publish", "name": draft_name}),
        },
        Driver::Tmsh => Step::Tmsh {
            command: format!("publish {} {draft_name}", owner.kind.as_str()),
        },
    });
    unit.needs.push(Need {
        kind: owner.kind.path(),
        operation: "publish".into(),
        route: unit.needs.first().map_or_default(|n| n.route.clone()),
    });
    unit.needs.sort();
    unit.needs.dedup();
    out.push(unit);
    Ok(out)
}

/// The unit that makes the draft of a published owner, with a fence of its
/// own.
fn create_draft(unit: &Unit, driver: Driver, owner_name: &str) -> Unit {
    let owner = &unit.key;
    let step = match driver {
        Driver::Rest => Step::Rest {
            method: "PATCH".into(),
            path: format!(
                "{}?options=create-draft",
                crate::rest::RestCodec::<crate::preview::NoExchange>::object_path(owner)
            ),
            body: json!({}),
        },
        Driver::Tmsh => Step::Tmsh {
            command: format!("modify {} {owner_name} create-draft", owner.kind.as_str()),
        },
    };
    let digest = format!("create-draft {}", unit.baseline_digest);
    let route = unit.needs.first().map_or_default(|n| n.route.clone());
    Unit {
        key: owner.clone(),
        route: unit.route.clone(),
        guarantee: Guarantee::AtomicFenced,
        baseline: unit.baseline,
        fence: fence_name(owner, &digest),
        guard: vec![],
        joined: vec![],
        baseline_digest: unit.baseline_digest.clone(),
        steps: vec![step],
        footprint: unit.footprint.clone(),
        expect: vec![],
        needs: vec![Need {
            kind: owner.kind.path(),
            operation: "create-draft".into(),
            route,
        }],
        operations: vec![],
    }
}

/// Points one step of the owner at its draft.
fn to_draft(step: &mut Step, owner: &ObjectRef, owner_name: &str, draft_name: &str, folder: &str) {
    match step {
        Step::Rest { method, path, body } => {
            let owner_path =
                crate::rest::RestCodec::<crate::preview::NoExchange>::object_path(owner);
            if let Some(rest) = path.strip_prefix(&owner_path) {
                let draft = ObjectRef::new(owner.kind.clone(), draft_name);
                *path = format!(
                    "{}{rest}",
                    crate::rest::RestCodec::<crate::preview::NoExchange>::object_path(&draft)
                );
            } else if method == "POST"
                && let Some(object) = body.as_object_mut()
                && object.get("subPath").is_none()
                && object.contains_key("partition")
            {
                object.insert("subPath".into(), json!(folder));
            }
        }
        Step::Tmsh { command } => {
            let words = format!(" {owner_name}");
            if let Some(at) = command.find(&words) {
                let end = at + words.len();
                if command[end..].is_empty() || command[end..].starts_with(' ') {
                    command.replace_range(at + 1..end, draft_name);
                }
            }
        }
        Step::TmshMerge { .. } => {}
    }
}

/// The apply of an access profile through tmsh: the increment in one
/// `cli transaction` with the fence.
fn tmsh_increment(owner: ObjectRef, active: Option<u64>) -> Unit {
    let digest = format!("active {}", active.unwrap_or_default());
    let name = owner.name.as_deref().unwrap_or_default().to_owned();
    Unit {
        fence: fence_name(&owner, &digest),
        guard: vec![],
        joined: vec![],
        footprint: vec![owner.to_string()],
        steps: vec![Step::Tmsh {
            command: format!(
                "modify {} {name} generation-action increment",
                owner.kind.as_str()
            ),
        }],
        route: crate::tmsh::ROUTE.into(),
        guarantee: Guarantee::AtomicFenced,
        baseline: active,
        baseline_digest: digest,
        expect: vec![],
        needs: vec![Need {
            kind: owner.kind.path(),
            operation: "apply".into(),
            route: crate::tmsh::ROUTE.into(),
        }],
        operations: vec![],
        key: owner,
    }
}

/// The activation of an owner from its REST reply. `stats` reads the
/// statistics of the owner, for a cycle whose marker is a statistic.
pub fn rest_activation(
    key: &ObjectRef,
    reply: &Json,
    stats: impl FnOnce() -> Option<Json>,
) -> Option<Activation> {
    let cycle = owned_by(&key.kind)?;
    let marker = cycle.markers.get("rest").map(AsRef::as_ref);
    let unapplied = match marker {
        Some("draft") => flag(reply.get("draftCopy").is_some()),
        Some(m) if m.starts_with("field:") => match reply.get(&m["field:".len()..]) {
            Some(Json::Bool(b)) => flag(*b),
            _ => Unapplied::Unknown,
        },
        Some(m) if m.starts_with("stats:") => stats()
            .and_then(|stats| stat_text(&stats, &m["stats:".len()..]))
            .map_or(Unapplied::Unknown, |text| required(&text)),
        _ => Unapplied::Unknown,
    };
    let active = cycle
        .active
        .as_deref()
        .and_then(|field| crate::schema().get(&key.kind)?.get(field))
        .and_then(|field| reply.get(&*field.rest)?.as_u64());
    Some(Activation {
        owner: key.clone(),
        stored: reply["generation"].as_u64(),
        active,
        unapplied,
        applier: cycle.applier,
        source: "rest".into(),
    })
}

/// The activation of an owner from tmsh: `show` gives a marker such as
/// "Apply Access Policy: Required"; a draft gives `draft-copy`.
#[must_use]
pub fn tmsh_activation(
    key: &ObjectRef,
    words: &BTreeMap<Box<str>, Box<str>>,
    show: Option<&str>,
) -> Option<Activation> {
    let cycle = owned_by(&key.kind)?;
    let marker = cycle.markers.get("tmsh").map(AsRef::as_ref);
    let unapplied = match marker {
        Some("draft") => flag(words.get("draft-copy").is_some_and(|d| &**d != "none")),
        Some(m) if m.starts_with("show:") => show
            .and_then(|text| {
                let label = &m["show:".len()..];
                text.lines()
                    .find_map(|line| line.trim().strip_prefix(label)?.trim().strip_prefix(':'))
                    .map(str::trim)
            })
            .map_or(Unapplied::Unknown, required),
        _ => Unapplied::Unknown,
    };
    let active = cycle
        .active
        .as_deref()
        .and_then(|field| words.get(field)?.parse().ok());
    Some(Activation {
        owner: key.clone(),
        stored: None,
        active,
        unapplied,
        applier: cycle.applier,
        source: "tmsh".into(),
    })
}

fn flag(yes: bool) -> Unapplied {
    if yes { Unapplied::Yes } else { Unapplied::No }
}

fn required(text: &str) -> Unapplied {
    match text {
        "Required" => Unapplied::Yes,
        "Not-Required" => Unapplied::No,
        _ => Unapplied::Unknown,
    }
}

/// The text of a statistic in a REST stats reply.
fn stat_text(stats: &Json, name: &str) -> Option<String> {
    stats["entries"].as_object()?.values().find_map(|entry| {
        let value = &entry["nestedStats"]["entries"][name];
        value["description"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| value["value"].as_u64().map(|n| n.to_string()))
    })
}

#[cfg(test)]
mod tests;

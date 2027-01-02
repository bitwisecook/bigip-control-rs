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

pub(crate) mod draft;

use std::collections::BTreeMap;
use std::sync::OnceLock;

use bigip_call::{Class, Problem};
use bigip_conf_tree::objects::quote;
use bigip_object::{
    Activation, Applier, Field, FieldState, Form, Kind, ObjectRef, Observation, Presence,
    Unapplied, Value, catalogue::Part,
};
use bigip_planner::Activation as Mode;
use serde_json::{Value as Json, json};

use crate::port::{BeforeImage, Guarantee, Need, Step, Unit, baseline_digest, fence_name};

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
    /// The compile and the deploy of the firewall, which one compiler of the
    /// device does for every member, by itself or on demand.
    Run,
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
    /// The members that wait for nothing while no other member uses them, so
    /// a create or a delete of one needs no apply of its own.
    pub unused: Vec<Box<str>>,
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
    /// How a change of an owner that traffic uses goes into effect, unless
    /// the program sets it for the owner.
    pub activation: Mode,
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

    /// True when a unit has a change that waits for the apply. The device
    /// refuses to delete a list that is in use, and a new one has no user yet:
    /// the unit that adds or removes the user brings the apply.
    fn waits(&self, unit: &Unit) -> bool {
        use bigip_planner::Change;
        unit.operations.is_empty()
            || unit.operations.iter().any(|op| {
                // An entry of a list is content, not the list.
                let kind = &op.target.kind;
                let whole = matches!(op.change, Change::Create(_) | Change::Delete);
                let unused = whole && self.unused.iter().any(|one| **one == *kind.path());
                !unused && self.inside(kind, op.field.as_deref())
            })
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
                    Some("run") => Apply::Run,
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
                    unused: list("unused"),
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
                    activation: record
                        .get("activation")
                        .and_then(Mode::parse)
                        .unwrap_or(Mode::Copy),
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

/// The independently observed draft names required by explicit draft-only planning.
#[must_use]
pub fn draft_reads(edits: &[bigip_planner::Edit]) -> Vec<ObjectRef> {
    edits
        .iter()
        .filter_map(|edit| {
            let bigip_planner::Edit::Activation {
                key,
                mode: Mode::Draft | Mode::PublishDraft,
            } = edit
            else {
                return None;
            };
            cycle_of(&key.kind)?.draft_of(key)
        })
        .collect()
}

/// The kinds that a read of a member reads in full, so that its owner is in
/// the view: the owner kind, and each member kind with a link to a member.
/// None for an owner or a kind outside every cycle.
#[must_use]
pub fn reach(kind: &Kind) -> Vec<Kind> {
    let Some(cycle) = cycle_of(kind) else {
        return vec![];
    };
    // The owner of a `run` is a state of the device, not an object.
    if cycle.owner == *kind || cycle.apply == Apply::Run {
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
            known
                .fields
                .iter()
                .any(|field| linked_kinds(field).iter().any(|t| cycle.covers(t)))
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
    let mut users = Vec::new();
    for observation in baselines.values() {
        if observation.presence != Presence::Present {
            continue;
        }
        let links = links_of(observation);
        if links
            .iter()
            .any(|(kinds, linked)| *linked == name && kinds.iter().any(|kind| target.kind.is(kind)))
        {
            users.push(observation.key.clone());
        }
    }
    users
}

/// The kinds that a field can name, also as the key of its nested blocks.
fn linked_kinds(field: &'static Field) -> &'static [Kind] {
    let known = crate::schema();
    match &field.form {
        Form::Link(kinds) | Form::Links(kinds) => kinds,
        Form::Blocks(inner) => known
            .get(inner)
            .and_then(|block| block.get(block.key.as_deref()?))
            .map_or(&[], |key| match &key.form {
                Form::Link(kinds) => kinds,
                _ => &[],
            }),
        _ => &[],
    }
}

/// The names that an observation and its nested blocks link to, each with the
/// kinds that it can have. A baseline of an earlier version has a list of names
/// where the catalogue now has blocks.
fn links_of(observation: &Observation) -> Vec<(&'static [Kind], &str)> {
    let mut found = vec![];
    if let Some(known) = crate::schema().get(&observation.key.kind) {
        for (field, state) in &observation.fields {
            let kinds = known.get(field).map_or(&[][..], linked_kinds);
            if !kinds.is_empty() {
                found.extend(names(state).map(|name| (kinds, name)));
            }
        }
    }
    found.extend(observation.blocks.values().flatten().flat_map(links_of));
    found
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
        Some(step) if step.is_tmsh() => Driver::Tmsh,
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
    arrange_with(baselines, units, tmsh, &Choices::default())
}

/// What the program chose for the owners of a change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    /// The activation of an owner, in place of the setting of the catalogue.
    pub activations: BTreeMap<ObjectRef, Mode>,
    /// The copy that traffic uses, for each object that gets traffic back.
    pub switch_back: BTreeMap<ObjectRef, ObjectRef>,
}

/// [`arrange`], with the choices of the program.
///
/// # Errors
/// As [`arrange`].
pub fn arrange_with(
    baselines: &BTreeMap<ObjectRef, Observation>,
    units: Vec<Unit>,
    tmsh: bool,
    choices: &Choices,
) -> Result<Vec<Unit>, Problem> {
    let by_copy = |owner: &ObjectRef, cycle: &Cycle| {
        let chosen = choices.activations.get(owner).copied();
        chosen.unwrap_or(cycle.activation) == Mode::Copy
    };
    let mut out: Vec<Unit> = Vec::new();
    // Each owner with a revision, with the index after its last store.
    let mut applies: Vec<(ObjectRef, &Cycle, Driver, usize)> = Vec::new();
    // The digest of the changes of each access profile that traffic uses.
    let mut copies = Copies {
        baselines,
        digests: access_digests(baselines, &units),
        list: Vec::new(),
    };
    let is_copied = |unit: &Unit, cycle: &Cycle| {
        cycle.apply == Apply::Task
            && unit.route == crate::codec::asm::ROUTE
            && !unit.operations.is_empty()
            && baselines.get(&unit.key).is_some_and(crate::copy::attached)
            && by_copy(&unit.key, cycle)
    };
    let mut rules = draft::Rules::default();
    for unit in &units {
        if cycle_of(&unit.key.kind).is_some_and(|cycle| is_copied(unit, cycle)) {
            rules.copied(&unit.key, &waf_copy(unit));
        }
    }
    for mut unit in units {
        let Some(cycle) = cycle_of(&unit.key.kind) else {
            out.push(unit);
            continue;
        };
        let inside = cycle.waits(&unit);
        match cycle.apply {
            Apply::Publish => {
                rules.write(&mut unit);
                let mode = choices.activations.get(&unit.key).copied();
                out.extend(drafted(baselines, cycle, unit, mode)?);
            }
            // The WAF service takes the apply as the last request of the
            // bulk task of the stores, so both commit together.
            Apply::Task
                if unit.route == crate::codec::asm::ROUTE && !unit.operations.is_empty() =>
            {
                pending(baselines, cycle, &unit.key)?;
                if is_copied(&unit, cycle) {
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
                // A change of an access profile that traffic uses goes to a
                // staged copy.
                if let Some(owner) = copies
                    .attached(&owners)
                    .filter(|owner| by_copy(owner, cycle))
                {
                    let copy = copies.store(cycle, &owners, &owner, unit, tmsh, &mut out)?;
                    match applies.iter_mut().find(|(o, ..)| *o == copy) {
                        Some(entry) => entry.3 = out.len(),
                        None => applies.push((copy, cycle, driver, out.len())),
                    }
                    continue;
                }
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
    compiled(baselines, &mut out, tmsh)?;
    insert_applies(baselines, &mut out, applies, &copies.list)?;
    out.extend(switches(baselines, &copies.list, choices, tmsh)?);
    draft::join(&mut out, &rules);
    Ok(out)
}

/// Inserts the apply of each owner with a revision after its last store.
fn insert_applies(
    baselines: &BTreeMap<ObjectRef, Observation>,
    out: &mut Vec<Unit>,
    mut applies: Vec<(ObjectRef, &Cycle, Driver, usize)>,
    copies: &[AccessCopy],
) -> Result<(), Problem> {
    for (owner, cycle, ..) in &applies {
        // A copy that a stopped run left has stores of this same change, and
        // no traffic uses it.
        if !copies.iter().any(|copy| copy.copy == *owner) {
            pending(baselines, cycle, owner)?;
        }
    }
    // From the end, so the indexes hold.
    applies.sort_by_key(|entry| std::cmp::Reverse(entry.3));
    for (owner, cycle, driver, at) in applies {
        // A staged copy starts at generation 0.
        let staged = copies.iter().any(|c| c.copy == owner);
        let active = baselines
            .get(&owner)
            .and_then(|o| o.activation.as_ref().and_then(|a| a.active))
            .or_else(|| active_field(baselines, cycle, &owner))
            .or(staged.then_some(0));
        let apply = match driver {
            Driver::Rest => crate::codec::rest::access_apply_unit(owner.clone(), active),
            Driver::Tmsh => tmsh_increment(owner.clone(), active),
        };
        out.insert(at, apply);
        exposed_after(out, &owner, at);
    }
    Ok(())
}

/// The switch of each copy, and of each object that gets traffic back: the
/// users, and the record of the generations.
fn switches(
    baselines: &BTreeMap<ObjectRef, Observation>,
    copies: &[AccessCopy],
    choices: &Choices,
    tmsh: bool,
) -> Result<Vec<Unit>, Problem> {
    let mut out = Vec::new();
    for copy in copies {
        out.extend(access_switch(baselines, &copy.source, &copy.copy, tmsh));
    }
    for (original, copy) in &choices.switch_back {
        if let Some(cycle) = cycle_of(&original.kind) {
            pending(baselines, cycle, original)?;
        }
        if crate::codec::asm::is_policy(&original.kind) {
            out.extend(waf_switch(baselines, copy, original, tmsh)?);
        } else {
            out.extend(access_switch(baselines, copy, original, tmsh));
        }
    }
    Ok(out)
}

/// Adds the apply of the firewall after the last store that waits for one.
/// The compiler also takes what other writers stored, so nothing can wait.
fn compiled(
    baselines: &BTreeMap<ObjectRef, Observation>,
    units: &mut Vec<Unit>,
    tmsh: bool,
) -> Result<(), Problem> {
    let mut found: Option<(usize, &Cycle)> = None;
    let mut automatic = false;
    for (index, unit) in units.iter().enumerate() {
        let Some(cycle) = cycle_of(&unit.key.kind).filter(|cycle| cycle.apply == Apply::Run) else {
            continue;
        };
        let activation = baselines.get(&unit.key).and_then(|o| o.activation.as_ref());
        // Without the firewall module, no compiler owns the object.
        if !cycle.waits(unit) || activation.is_some_and(|a| a.owner == unit.key) {
            continue;
        }
        pending(baselines, cycle, &unit.key)?;
        automatic |= activation.is_some_and(|a| a.applier == Applier::Device);
        found = Some((index, cycle));
    }
    if let Some((index, cycle)) = found {
        let apply = crate::codec::firewall::apply_unit(&cycle.owner, automatic, tmsh);
        units.insert(index + 1, apply);
    }
    Ok(())
}

/// The digest of the changes of each access profile that traffic uses,
/// over every unit that changes it. It names the copy.
fn access_digests(
    baselines: &BTreeMap<ObjectRef, Observation>,
    units: &[Unit],
) -> BTreeMap<ObjectRef, String> {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;
    let mut texts: BTreeMap<ObjectRef, String> = BTreeMap::new();
    for unit in units {
        let Some(cycle) = cycle_of(&unit.key.kind) else {
            continue;
        };
        if cycle.apply != Apply::Increment {
            continue;
        }
        for owner in owners_of(baselines, cycle, &unit.key) {
            let name = owner.name.as_deref().unwrap_or_default();
            if crate::copy::access::access_users(baselines, name).is_empty() {
                continue;
            }
            let content = |key: &ObjectRef| {
                baselines
                    .get(key)
                    .map_or_else(String::new, crate::port::content_digest)
            };
            let source = content(&owner);
            let text = texts.entry(owner).or_insert(source);
            text.push_str(&content(&unit.key));
            let _ = write!(text, "{:?}", unit.operations);
        }
    }
    texts
        .into_iter()
        .map(|(owner, text)| (owner, hex::encode(Sha256::digest(text.as_bytes()))))
        .collect()
}

/// The staged copies of the access profiles that traffic uses.
struct Copies<'a> {
    baselines: &'a BTreeMap<ObjectRef, Observation>,
    digests: BTreeMap<ObjectRef, String>,
    list: Vec<AccessCopy>,
}

impl Copies<'_> {
    /// The owner that traffic uses, if any.
    fn attached(&self, owners: &[ObjectRef]) -> Option<ObjectRef> {
        owners
            .iter()
            .find(|o| self.digests.contains_key(*o))
            .cloned()
    }

    /// Puts a store unit of an attached profile into its copy: the stage of
    /// the copy before the first store, then the unit with the names of the
    /// copy. Gives the key of the copy, whose apply follows.
    fn store(
        &mut self,
        cycle: &Cycle,
        owners: &[ObjectRef],
        owner: &ObjectRef,
        unit: Unit,
        tmsh: bool,
        out: &mut Vec<Unit>,
    ) -> Result<ObjectRef, Problem> {
        if owners.len() > 1 {
            return Err(blocker(
                "bigip.copy.shared",
                format!(
                    "{} is in more than one access profile, and {owner} is attached to traffic, so its change goes to a copy; change it in each profile apart",
                    unit.key
                ),
                &unit.key,
            ));
        }
        if tmsh {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.copy.driver",
                format!(
                    "{owner} is attached to traffic, so its change goes to a copy, and a copy of an access profile goes through iControl REST; use a REST profile"
                ),
            )
            .target(owner.to_string()));
        }
        let partition = crate::lock::partition(owner);
        if !owner
            .name
            .as_deref()
            .is_some_and(|name| in_partition(name, &partition))
        {
            return Err(blocker(
                "bigip.activation.kind",
                format!(
                    "{owner} is in a folder of the partition {partition}, and a copy works only for an access profile directly in a partition; choose the activation in place"
                ),
                owner,
            ));
        }
        let at = if let Some(at) = self.list.iter().position(|c| c.source == *owner) {
            at
        } else {
            pending(self.baselines, cycle, owner)?;
            let copy = AccessCopy::new(self.baselines, cycle, owner, &self.digests[owner]);
            out.push(crate::copy::access::access_copy_unit(owner, &copy.copy));
            self.list.push(copy);
            self.list.len() - 1
        };
        let copy = &mut self.list[at];
        copy.add_keys(cycle, &unit);
        out.push(crate::copy::access::renamed(unit, &copy.renames));
        Ok(copy.copy.clone())
    }
}

/// A staged copy of an access profile: the new names of the objects that it
/// holds, by full path.
struct AccessCopy {
    source: ObjectRef,
    copy: ObjectRef,
    digest: String,
    renames: crate::copy::access::Renames,
}

impl AccessCopy {
    /// The copy of an owner: the names of the profile and of each object of
    /// its policy in the view, in the partition of the profile.
    fn new(
        baselines: &BTreeMap<ObjectRef, Observation>,
        cycle: &Cycle,
        owner: &ObjectRef,
        digest: &str,
    ) -> Self {
        let partition = crate::lock::partition(owner);
        let mut renames = crate::copy::access::Renames::new();
        let mut next = vec![owner.clone()];
        while let Some(key) = next.pop() {
            let Some(name) = key.name.as_deref() else {
                continue;
            };
            if renames.contains_key(name) || !in_partition(name, &partition) {
                continue;
            }
            renames.insert(name.to_owned(), slash_copy(name, digest));
            let Some(observation) = baselines.get(&key) else {
                continue;
            };
            for (kinds, linked) in links_of(observation) {
                next.extend(
                    baselines
                        .keys()
                        .filter(|k| {
                            k.name.as_deref() == Some(linked)
                                && kinds.iter().any(|kind| k.kind.is(kind))
                                && cycle.covers(&k.kind)
                        })
                        .cloned(),
                );
            }
        }
        let copy = ObjectRef::new(
            owner.kind.clone(),
            &renames[owner.name.as_deref().unwrap_or_default()],
        );
        Self {
            source: owner.clone(),
            copy,
            digest: digest.to_owned(),
            renames,
        }
    }

    /// Adds the objects that a unit changes, in the partition of the
    /// profile, such as an agent that the view did not read.
    fn add_keys(&mut self, cycle: &Cycle, unit: &Unit) {
        let partition = crate::lock::partition(&self.source);
        for op in &unit.operations {
            let owner = op.owner();
            if let Some(name) = owner.name.as_deref()
                && cycle.covers(&owner.kind)
                && in_partition(name, &partition)
            {
                self.renames
                    .entry(name.to_owned())
                    .or_insert_with(|| slash_copy(name, &self.digest));
            }
        }
    }
}

/// The units of a switch of an access profile: each virtual server moves
/// from one generation to the other, and the data group records them.
fn access_switch(
    baselines: &BTreeMap<ObjectRef, Observation>,
    from: &ObjectRef,
    to: &ObjectRef,
    tmsh: bool,
) -> Vec<Unit> {
    let source = from.name.as_deref().unwrap_or_default();
    let target = to.name.as_deref().unwrap_or_default();
    let route = if tmsh {
        crate::codec::tmsh::ROUTE
    } else {
        crate::codec::rest::OBJECT_ROUTE
    };
    let mut out: Vec<Unit> = crate::copy::access::access_users(baselines, source)
        .into_iter()
        .map(|server| {
            let baseline = baselines.get(&server);
            let digest = format!("{target} {}", baseline.map_or(0, |o| o.fields.len()));
            Unit {
                fence: fence_name(&server, &digest),
                steps: crate::copy::access::retarget_steps(&server, source, target, tmsh),
                footprint: vec![server.to_string()],
                baseline: baseline.and_then(|o| o.provenance.revision),
                route: route.into(),
                driver: None,
                guarantee: Guarantee::AtomicFenced,
                guard: vec![],
                joined: vec![],
                baseline_digest: digest,
                additional_baseline: None,
                expect: vec![],
                needs: vec![Need {
                    kind: server.kind.path(),
                    operation: "set-field".into(),
                    route: route.into(),
                }],
                operations: vec![],
                key: server,
            }
        })
        .collect();
    out.push(crate::copy::generation_unit(from, target, source, tmsh));
    out
}

/// True for a full path in the partition.
fn in_partition(name: &str, partition: &str) -> bool {
    name.strip_prefix('/')
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(p, short)| p == partition && !short.contains('/'))
}

/// The full path of the copy of a full path.
fn slash_copy(name: &str, digest: &str) -> String {
    let (folder, short) = name.rsplit_once('/').unwrap_or(("", name));
    format!("{folder}/{}", crate::copy::copy_name(short, digest))
}

/// The copy that a change of a WAF policy goes to.
fn waf_copy(unit: &Unit) -> ObjectRef {
    let source = unit.key.name.as_deref().unwrap_or_default();
    let name = crate::copy::copy_name(source, &unit.baseline_digest);
    ObjectRef::new(unit.key.kind.clone(), &name)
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
    if crate::copy::waf_users(baselines, &source_name).is_empty() {
        return Err(blocker(
            "bigip.copy.cascade",
            format!(
                "{source} is attached to traffic, so a change goes to a copy, and the switch changes the LTM policies that enable it; load each LTM policy that enables {source}"
            ),
            &source,
        ));
    }
    let copy = waf_copy(&unit);
    let mut out = vec![crate::copy::waf_copy_unit(&source, &copy)];
    out.push(applied_in_task(rekeyed(unit, &source, &copy)));
    out.extend(waf_switch(baselines, &source, &copy, tmsh)?);
    Ok(out)
}

/// The units of a switch of a WAF policy: each LTM policy that enables one
/// generation enables the other, and the data group records them.
fn waf_switch(
    baselines: &BTreeMap<ObjectRef, Observation>,
    from: &ObjectRef,
    to: &ObjectRef,
    tmsh: bool,
) -> Result<Vec<Unit>, Problem> {
    let source_name = from.name.as_deref().unwrap_or_default();
    let copy_name = to.name.as_deref().unwrap_or_default();
    let users = crate::copy::waf_users(baselines, source_name);
    let mut out = Vec::new();
    let ltm = owned_by(&Kind::new("ltm/policy"));
    let mut policies: Vec<&ObjectRef> = users.iter().map(|(p, ..)| p).collect();
    policies.dedup();
    for policy in policies {
        let steps = users
            .iter()
            .filter(|(p, ..)| p == policy)
            .map(|(_, rule, action)| {
                crate::copy::retarget_step(policy, rule, action, copy_name, tmsh)
            })
            .collect();
        let baseline = baselines.get(policy);
        let digest = format!("{copy_name} {}", baseline.map_or(0, |o| o.parts.len()));
        // The steps change the draft, which the switch publishes.
        let route = if tmsh {
            crate::codec::tmsh::ROUTE
        } else {
            crate::codec::rest::OBJECT_ROUTE
        };
        let retarget = Unit {
            key: policy.clone(),
            route: route.into(),
            driver: None,
            guarantee: Guarantee::AtomicFenced,
            baseline: baseline.and_then(|o| o.provenance.revision),
            fence: fence_name(policy, &digest),
            guard: vec![],
            joined: vec![],
            baseline_digest: digest,
            additional_baseline: None,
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
            Some(cycle) => out.extend(drafted(baselines, cycle, retarget, None)?),
            None => out.push(retarget),
        }
    }
    out.push(crate::copy::generation_unit(
        from,
        copy_name,
        source_name,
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

/// A WAF bulk unit with the apply of its policy as its last request.
fn applied_in_task(mut unit: Unit) -> Unit {
    unit.steps.push(crate::codec::asm::apply_step());
    unit.needs.push(Need {
        operation: "apply".into(),
        kind: unit.key.kind.path(),
        route: unit.route.clone(),
    });
    unit
}

/// Refuses an owner whose stored changes, made by no plan of this session,
/// are not in effect: the apply would put them into effect too. With no
/// marker, the cycle counts as pending. An owner that the change makes has
/// nothing stored.
fn pending(
    baselines: &BTreeMap<ObjectRef, Observation>,
    cycle: &Cycle,
    owner: &ObjectRef,
) -> Result<(), Problem> {
    let Some(observation) = baselines.get(owner) else {
        return Ok(());
    };
    // The state of the firewall is known for a new object too.
    if observation.presence != Presence::Present && observation.activation.is_none() {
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
/// and publishes it, with one fence. BIG-IP refuses a new draft with rules and its
/// publish in one transaction (LAB-122), so a new policy with rules has its own unit
/// for the draft.
fn drafted(
    baselines: &BTreeMap<ObjectRef, Observation>,
    cycle: &Cycle,
    mut unit: Unit,
    mode: Option<Mode>,
) -> Result<Vec<Unit>, Problem> {
    let draft_only = mode == Some(Mode::Draft);
    let publication = mode == Some(Mode::PublishDraft);
    let owner = unit.key.clone();
    let deletes = unit.operations.iter().any(|op| {
        op.change == bigip_planner::Change::Delete && op.target == owner && op.field.is_none()
    });
    if deletes && !(draft_only || publication) {
        return Ok(vec![unit]);
    }
    let draft = cycle.draft_of(&owner).ok_or_else(|| {
        blocker(
            "bigip.cycle.folder",
            format!("{owner} is in a folder; a draft of it is not supported"),
            &owner,
        )
    })?;
    if publication {
        return Ok(vec![publish_exact_draft(baselines, &owner, &draft, unit)?]);
    }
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
    if draft_only
        && [owner.clone(), draft.clone()].iter().any(|key| {
            !baselines
                .get(key)
                .is_some_and(|seen| seen.presence == Presence::Absent)
        })
    {
        return Err(blocker(
            "bigip.cycle.pending",
            format!("{owner} and its draft must both be proven absent before storing a new draft"),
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
    if draft_only {
        return Ok(vec![stored_draft(&mut unit)]);
    }
    let has_rules = |unit: &Unit| {
        let mut all = unit.operations.iter();
        all.any(|op| op.target.kind.path() == bigip_planner::policy_text::RULE)
    };
    if !present && has_rules(&unit) {
        out.push(stored_draft(&mut unit));
    }
    unit.steps.push(publish_step(driver, &owner, &draft_name));
    unit.needs.push(Need {
        kind: owner.kind.path(),
        operation: "publish".into(),
        route: object_route(driver).into(),
    });
    unit.needs.sort();
    unit.needs.dedup();
    out.push(unit);
    Ok(out)
}

fn publish_step(driver: Driver, owner: &ObjectRef, draft_name: &str) -> Step {
    match driver {
        Driver::Rest => Step::Rest {
            method: "POST".into(),
            path: format!("/mgmt/tm/{}", owner.kind.path()),
            body: json!({"command": "publish", "name": draft_name}),
        },
        Driver::Tmsh => Step::Tmsh {
            command: format!("publish {} {}", owner.kind.as_str(), quote(draft_name)),
        },
    }
}

fn publish_exact_draft(
    baselines: &BTreeMap<ObjectRef, Observation>,
    owner: &ObjectRef,
    draft: &ObjectRef,
    mut unit: Unit,
) -> Result<Unit, Problem> {
    let changed = || {
        blocker(
            "bigip.cycle.pending",
            format!("the draft of {owner} must contain exactly the reviewed WAF routing rule"),
            owner,
        )
    };
    if !baselines
        .get(owner)
        .is_some_and(|seen| seen.presence == Presence::Absent)
    {
        return Err(changed());
    }
    let before = baselines.get(draft).ok_or_else(changed)?;
    if !waf_draft_matches(before, &unit.operations, owner) {
        return Err(changed());
    }
    let driver = driver_of(&unit);
    let draft_name = draft.name.as_deref().ok_or_else(changed)?;
    unit.steps = vec![publish_step(driver, owner, draft_name)];
    unit.needs = vec![Need {
        kind: owner.kind.path(),
        operation: "publish".into(),
        route: object_route(driver).into(),
    }];
    let digest = baseline_digest(before);
    unit.fence = fence_name(owner, &format!("publish-draft {digest}"));
    unit.additional_baseline = Some(BeforeImage {
        key: draft.clone(),
        revision: before.provenance.revision,
        digest,
    });
    Ok(unit)
}

fn waf_draft_matches(
    draft: &Observation,
    operations: &[bigip_planner::Operation],
    owner: &ObjectRef,
) -> bool {
    use bigip_planner::{Change, policy_text};

    let [base, rule] = operations else {
        return false;
    };
    let (Change::Create(base_fields), Change::Create(rule_fields)) = (&base.change, &rule.change)
    else {
        return false;
    };
    let Some(Value::Text(actions)) = rule_fields.get(policy_text::ACTIONS) else {
        return false;
    };
    let shape = policy_text::parse(policy_text::ACTIONS, actions).is_ok_and(|terms| {
        matches!(terms.as_slice(), [term] if term.flags() == ["asm", "enable"]
        && term.settings().len() == 1 && term.settings().get("policy").is_some_and(|values| {
            matches!(values.as_slice(), [name] if name.starts_with('/'))
        }))
    });
    let mut parts = draft.parts.values();
    let (Some(actual), None) = (parts.next(), parts.next()) else {
        return false;
    };
    let specified_strategy = Value::from("/Common/first-match");
    let actual_actions = actual.field(policy_text::ACTIONS);
    base.target == *owner
        && base.field.is_none()
        && rule.target.parent.as_deref() == Some(owner)
        && rule.target.kind.path() == policy_text::RULE
        && rule.target.name == actual.key.name
        && rule.field.is_none()
        && base_fields.len() == 1
        && base_fields.get("strategy") == Some(&specified_strategy)
        && rule_fields
            .keys()
            .all(|field| matches!(field.as_ref(), "ordinal" | policy_text::ACTIONS))
        && rule_fields
            .get("ordinal")
            .is_none_or(|value| *value == Value::Integer(0))
        && shape
        && draft.presence == Presence::Present
        && draft.field("status").value() == Some(&Value::from("draft"))
        && draft.field("strategy").value() == Some(&specified_strategy)
        && actual.presence == Presence::Present
        && actual.field(policy_text::CONDITIONS) == FieldState::Unset
        && matches!(actual_actions.value(), Some(Value::Text(text)) if policy_text::same(policy_text::ACTIONS, text, actions))
}

/// Takes the steps that make a draft into a unit with a fence of its own. The
/// unit that stays keeps the operations and the after-image, because the publish puts
/// them into effect.
fn stored_draft(unit: &mut Unit) -> Unit {
    let digest = format!("store-draft {}", unit.baseline_digest);
    Unit {
        fence: fence_name(&unit.key, &digest),
        guard: vec![],
        joined: vec![],
        steps: std::mem::take(&mut unit.steps),
        expect: vec![],
        needs: std::mem::take(&mut unit.needs),
        operations: vec![],
        ..unit.clone()
    }
}

/// The route of a write of an object, which is also that of its draft.
fn object_route(driver: Driver) -> &'static str {
    match driver {
        Driver::Rest => crate::codec::rest::OBJECT_ROUTE,
        Driver::Tmsh => crate::codec::tmsh::ROUTE,
    }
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
                crate::codec::rest::RestCodec::<crate::preview::NoExchange>::object_path(owner)
            ),
            body: json!({}),
        },
        Driver::Tmsh => Step::Tmsh {
            command: format!(
                "modify {} {} create-draft",
                owner.kind.as_str(),
                quote(owner_name)
            ),
        },
    };
    let digest = format!("create-draft {}", unit.baseline_digest);
    Unit {
        key: owner.clone(),
        route: unit.route.clone(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: unit.baseline,
        fence: fence_name(owner, &digest),
        guard: vec![],
        joined: vec![],
        baseline_digest: unit.baseline_digest.clone(),
        additional_baseline: None,
        steps: vec![step],
        footprint: unit.footprint.clone(),
        expect: vec![],
        needs: vec![Need {
            kind: owner.kind.path(),
            operation: "create-draft".into(),
            route: object_route(driver).into(),
        }],
        operations: vec![],
    }
}

/// Points one step of the owner at its draft.
fn to_draft(step: &mut Step, owner: &ObjectRef, owner_name: &str, draft_name: &str, folder: &str) {
    match step {
        Step::Rest { method, path, body } => {
            let owner_path =
                crate::codec::rest::RestCodec::<crate::preview::NoExchange>::object_path(owner);
            if let Some(rest) = path.strip_prefix(&owner_path) {
                let draft = ObjectRef::new(owner.kind.clone(), draft_name);
                *path = format!(
                    "{}{rest}",
                    crate::codec::rest::RestCodec::<crate::preview::NoExchange>::object_path(
                        &draft
                    )
                );
            } else if method == "POST"
                && let Some(object) = body.as_object_mut()
                && object.get("subPath").is_none()
                && object.contains_key("partition")
            {
                object.insert("subPath".into(), json!(folder));
            }
        }
        Step::Tmsh { command } | Step::TmshSecret { command, .. } => {
            let words = format!(" {}", quote(owner_name));
            if let Some(at) = command.find(&words) {
                let end = at + words.len();
                if command[end..].is_empty() || command[end..].starts_with(' ') {
                    command.replace_range(at + 1..end, &quote(draft_name));
                }
            }
        }
        Step::TmshMerge { .. } | Step::Shell { .. } | Step::Form { .. } => {}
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
                "modify {} {} generation-action increment",
                owner.kind.as_str(),
                quote(&name)
            ),
        }],
        route: crate::codec::tmsh::ROUTE.into(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: active,
        baseline_digest: digest,
        additional_baseline: None,
        expect: vec![],
        needs: vec![Need {
            kind: owner.kind.path(),
            operation: "apply".into(),
            route: crate::codec::tmsh::ROUTE.into(),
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
        Some(m) if m.starts_with("show:") => {
            let label = &m["show:".len()..];
            let read = show.map(bigip_conf_tree::tmsh::show::pretty);
            read.as_ref()
                .and_then(|show| show.field(label))
                .map_or(Unapplied::Unknown, required)
        }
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Pure planning for one authority. The planner gives semantic operations,
//! such as "set the ratio of this member". It never gives REST or tmsh: the
//! codec of each driver encodes an operation.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use bigip_call::secret::{SecretToken, is_secret};
use bigip_call::{Class, Problem};
use bigip_object::{
    FieldState, Form, Kind, ObjectRef, Observation, Origin, Presence, Schema, UnreadReason, Value,
};

pub mod as3;
pub mod baseline;
pub mod iapps;
pub mod iapps_lx;
pub mod lifecycle;
pub mod names;
pub mod order;
pub mod parents;
pub mod parts;
pub mod policy_text;
pub mod rule_text;
pub mod variables;
pub mod waf;

/// A path in an object, such as `members` / `/P/web1:8443` / `ratio`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldPath(pub Vec<Box<str>>);

impl FieldPath {
    /// A path from its parts.
    #[must_use]
    pub fn new<'a>(parts: impl IntoIterator<Item = &'a str>) -> Self {
        Self(parts.into_iter().map(Into::into).collect())
    }
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("."))
    }
}

/// What a host says that one field of an object must be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Desired {
    /// This value.
    Value(Value),
    /// An explicit null, where the kind permits it.
    Null,
    /// A value that is known only after another resource applies, such as an
    /// address from a cloud provider. The text says where it comes from.
    Pending(Box<str>),
}

/// One edit of a draft, as the program made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Set a field at a path.
    Set {
        /// The object.
        key: ObjectRef,
        /// The path in the object.
        path: FieldPath,
        /// The new value.
        value: Value,
    },
    /// Set a field to a value that is known only after apply. The preview
    /// shows the step; `qualify` refuses it until the host gives the value.
    Pending {
        /// The object.
        key: ObjectRef,
        /// The path in the object.
        path: FieldPath,
        /// Where the value comes from.
        source: Box<str>,
    },
    /// Return a field to its default. This is not an empty value.
    Clear {
        /// The object.
        key: ObjectRef,
        /// The path in the object.
        path: FieldPath,
    },
    /// Make an object with these fields.
    Add {
        /// The object.
        key: ObjectRef,
        /// The fields that the program sets.
        fields: BTreeMap<Box<str>, Value>,
    },
    /// Make an object that a delete of this library removed, for its revert. A
    /// field that the catalogue does not describe has the name and the text that
    /// the source gave before the delete.
    Restore {
        /// The object.
        key: ObjectRef,
        /// The fields that it had.
        fields: BTreeMap<Box<str>, Value>,
    },
    /// Delete an object.
    Delete {
        /// The object.
        key: ObjectRef,
    },
    /// Write a secret field from a token. The value exists only in the driver.
    Secret {
        /// The object.
        key: ObjectRef,
        /// The path in the object.
        path: FieldPath,
        /// The secret, and maybe its version.
        token: SecretToken,
        /// The token that the journal says this library last wrote to the
        /// field, given only when the object did not change after that write:
        /// the digest of the readback of the write equals that of the
        /// baseline. `tx.load()` fills it.
        recorded: Option<SecretToken>,
    },
    /// Make the edits that give each field in `managed` its value in
    /// `desired`. A managed field without a value in `desired` is cleared.
    /// A field that is not managed does not change. If the object is absent,
    /// it is added.
    Converge {
        /// The object.
        key: ObjectRef,
        /// What the fields must be.
        desired: BTreeMap<Box<str>, Desired>,
        /// The fields that the host manages.
        managed: BTreeSet<Box<str>>,
    },
    /// Make an object or an entry that is absent. One that is present must
    /// have these values, and it never changes: a different value is a
    /// blocker. So an entry in an object that others share is made one time.
    Ensure {
        /// The object or the entry.
        key: ObjectRef,
        /// Its fields.
        fields: BTreeMap<Box<str>, Value>,
    },
    /// Verify that a dependency is present without claiming or changing it.
    RequirePresent {
        /// The borrowed object.
        key: ObjectRef,
    },
    /// Verify that a field of an object, or of an entry in it, names another
    /// object, without claiming or changing either.
    RequireLink {
        /// The object or the entry that has the field.
        key: ObjectRef,
        /// The field.
        field: Box<str>,
        /// The full name that the field must contain.
        name: Box<str>,
    },
    /// Put the change of the owner of an apply cycle into effect this way,
    /// in place of the setting of the catalogue. It changes no field.
    Activation {
        /// The owner of the cycle.
        key: ObjectRef,
        /// The activation.
        mode: Activation,
    },
    /// Give traffic back to an object that a switch replaced with a copy. It
    /// changes no field.
    SwitchBack {
        /// The object that traffic used before the switch.
        key: ObjectRef,
        /// The copy that traffic must use now.
        copy: ObjectRef,
    },
    /// Write the names in the edits of an object as they are, also the name of
    /// an original in the place of the copy that traffic uses. A revert needs
    /// it. For a WAF policy that changes in place, it says that the edits are a
    /// revert. It changes no field.
    AsNamed {
        /// The object.
        key: ObjectRef,
    },
    /// The edits of the copy were given under the name of the original. The
    /// records of the SDK must name this copy, and traffic must use it. It
    /// changes no field.
    UseCopy {
        /// The original.
        key: ObjectRef,
        /// The copy in effect.
        copy: ObjectRef,
    },
}

/// How the change of the owner of an apply cycle goes into effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Activation {
    /// A staged copy, which the switch attaches. Atomic for traffic.
    Copy,
    /// The store and the apply of the owner, before the switch. Traffic
    /// sees the change when the apply ends.
    InPlace,
    /// Store a new LTM policy under its native draft name for a separate publication.
    Draft,
    /// Publish the exact LTM draft prepared by a prior native run.
    PublishDraft,
}

impl Activation {
    /// The wire spelling of the activation mode.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::InPlace => "in-place",
            Self::Draft => "draft",
            Self::PublishDraft => "publish-draft",
        }
    }

    /// The activation of a wire spelling.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "copy" => Some(Self::Copy),
            "in-place" => Some(Self::InPlace),
            "draft" => Some(Self::Draft),
            "publish-draft" => Some(Self::PublishDraft),
            _ => None,
        }
    }
}

impl Edit {
    /// Puts an edit at the end of a draft. A field that it sets or clears in
    /// an object or a part that the same draft makes goes into that `Add`,
    /// because the object is not on the device yet.
    pub fn record(self, edits: &mut Vec<Self>) {
        let (path, value) = match &self {
            Self::Set { path, value, .. } => (path, Some(value)),
            Self::Clear { path, .. } => (path, None),
            _ => return edits.push(self),
        };
        let key = self.key();
        let (made, field) = match path.0.as_slice() {
            [field] => (key.clone(), field),
            [parts, part, field] => (
                key.clone()
                    .part(format!("{}/{parts}", key.kind.path()).as_str(), part),
                field,
            ),
            _ => return edits.push(self),
        };
        let last = edits.iter_mut().rfind(|edit| *edit.key() == made);
        let Some(Self::Add { fields, .. }) = last else {
            return edits.push(self);
        };
        match value {
            Some(value) => fields.insert(field.clone(), value.clone()),
            None => fields.remove(field),
        };
    }

    /// The object of the edit.
    #[must_use]
    pub fn key(&self) -> &ObjectRef {
        match self {
            Self::Set { key, .. }
            | Self::Pending { key, .. }
            | Self::Clear { key, .. }
            | Self::Add { key, .. }
            | Self::Restore { key, .. }
            | Self::Delete { key }
            | Self::Secret { key, .. }
            | Self::Converge { key, .. }
            | Self::Activation { key, .. }
            | Self::SwitchBack { key, .. }
            | Self::Ensure { key, .. }
            | Self::RequireLink { key, .. }
            | Self::AsNamed { key }
            | Self::UseCopy { key, .. }
            | Self::RequirePresent { key } => key,
        }
    }

    /// As [`Self::key`], to change the object.
    pub fn key_mut(&mut self) -> &mut ObjectRef {
        match self {
            Self::Set { key, .. }
            | Self::Pending { key, .. }
            | Self::Clear { key, .. }
            | Self::Add { key, .. }
            | Self::Restore { key, .. }
            | Self::Delete { key }
            | Self::Secret { key, .. }
            | Self::Converge { key, .. }
            | Self::Activation { key, .. }
            | Self::SwitchBack { key, .. }
            | Self::Ensure { key, .. }
            | Self::RequireLink { key, .. }
            | Self::AsNamed { key }
            | Self::UseCopy { key, .. }
            | Self::RequirePresent { key } => key,
        }
    }

    /// Whether the edit only checks a dependency, and changes nothing.
    #[must_use]
    pub fn is_requirement(&self) -> bool {
        matches!(self, Self::RequirePresent { .. } | Self::RequireLink { .. })
    }

    /// The object to read for the edit. A device gives a part only in the
    /// object that has it, so an edit of a part needs the read of its owner.
    #[must_use]
    pub fn read_key(&self) -> &ObjectRef {
        root(self.key())
    }
}

/// The object that the device stores: the owner of a part, or the object
/// itself.
#[must_use]
pub fn root(mut key: &ObjectRef) -> &ObjectRef {
    while let Some(parent) = key.parent.as_deref() {
        key = parent;
    }
    key
}

/// The name under which an observation keeps the code of a kind with code.
const CODE: &str = "code";

/// The field of an observed Declarative API application that names the
/// protected inputs which its readback does not give. It is absent when there
/// is none.
pub const DECLARED_PROTECTED: &str = "protected-inputs";

/// How a plan knows which version of a secret is on the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretEvidence {
    /// The journal says that this library wrote this version, and the object
    /// did not change after.
    Recorded,
    /// Nothing proves the version, so the plan writes it again. This is safe
    /// to repeat.
    Unknown,
}

/// A native-independent change of one field or one object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Give the field this value.
    Set(Value),
    /// Give the field an explicit null.
    Null,
    /// Return the field to its default.
    Clear,
    /// Make the object with these fields.
    Create(BTreeMap<Box<str>, Value>),
    /// Delete the object.
    Delete,
    /// Write the secret of this token to the field.
    Secret(SecretToken),
    /// Only as an inverse: the earlier value is not known, such as a secret
    /// that no record names. A revert refuses it.
    Irreversible,
}

/// What a difference proposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proposed {
    /// This value.
    Value(Value),
    /// An explicit null.
    Null,
    /// The default of the field.
    Default,
    /// A value known after apply, from this source.
    Pending(Box<str>),
    /// The object exists.
    Present,
    /// The object does not exist.
    Absent,
    /// The secret of this token, and how the plan knows what is there.
    Secret(SecretToken, SecretEvidence),
}

/// How a difference relates to the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classification {
    /// The edit changes a managed field.
    ManagedChange,
    /// The field already has the value.
    NoChange,
    /// The value is known only after apply.
    Pending,
}

/// One difference of a preview: the portable form, with no endpoint, command
/// or credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The object.
    pub key: ObjectRef,
    /// The path. It is empty for an object that is added or deleted.
    pub path: FieldPath,
    /// The state before.
    pub before: FieldState,
    /// What the edit asks for.
    pub proposed: Proposed,
    /// Its classification.
    pub classification: Classification,
    /// The revision of the baseline it was compared with.
    pub baseline: Option<u64>,
}

/// One semantic operation, with its inverse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    /// The object that the operation changes: a pool member is a part of its
    /// pool.
    pub target: ObjectRef,
    /// The field, or `None` for a change of the whole object.
    pub field: Option<Box<str>>,
    /// The change.
    pub change: Change,
    /// The change that restores the baseline.
    pub inverse: Change,
}

impl Operation {
    /// The object that the device stores, and that a write of this operation
    /// protects: the owner of a part.
    #[must_use]
    pub fn owner(&self) -> &ObjectRef {
        root(&self.target)
    }
}

/// An input that the plan needs and the baseline does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Requirement {
    /// Read this object.
    Read(ObjectRef),
}

/// The pure result of planning.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The differences.
    pub differences: Vec<Difference>,
    /// The semantic operations, in order.
    pub operations: Vec<Operation>,
    /// Inputs to read first.
    pub requirements: Vec<Requirement>,
    /// Reasons that the plan cannot go on.
    pub blockers: Vec<Problem>,
    /// The steps that have no inverse, each with its reason. The plan
    /// declares them, and a revert of the run refuses them.
    pub irreversible: Vec<Problem>,
    /// The entries that the plan leaves alone, next to the ones that a table
    /// of the edits lists: the members of a pool or the records of a group.
    pub preserved: Vec<ObjectRef>,
}

impl Plan {
    /// True when a value is known only after apply.
    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.differences
            .iter()
            .any(|d| d.classification == Classification::Pending)
    }
}

/// Plans the edits against the baselines. No I/O.
#[must_use]
pub fn plan(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Plan {
    plan_with(baselines, edits, None)
}

/// As [`plan`], with the catalogue, so that a blocker can tell a field that was
/// not read from a name that is not in the catalogue.
#[must_use]
pub fn plan_with(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    schema: Option<&Schema>,
) -> Plan {
    if edits
        .iter()
        .any(|edit| baseline::step::is_step(&edit.key().kind))
    {
        return baseline::step::plan(baselines, edits);
    }
    if edits
        .iter()
        .any(|edit| edit.key().kind.path() == baseline::network::KIND)
    {
        return baseline::network::plan(baselines, edits);
    }
    if edits
        .iter()
        .any(|edit| edit.key().kind.path() == baseline::software_boot::KIND)
    {
        return baseline::software_boot::plan(baselines, edits);
    }
    if edits
        .iter()
        .any(|edit| edit.key().kind.path() == baseline::software::KIND)
    {
        return baseline::software::plan(baselines, edits);
    }
    if edits
        .iter()
        .any(|edit| edit.key().kind.path() == baseline::first_contact::KIND)
    {
        return baseline::first_contact::plan(edits);
    }
    if let Some(plan) = plan_engine(baselines, edits) {
        return plan;
    }
    let mut planner = Planner {
        baselines,
        schema,
        plan: Plan::default(),
    };
    let made = parts::made(edits);
    // The secret of a new object comes after its create.
    let (later, first): (Vec<&Edit>, Vec<&Edit>) = edits
        .iter()
        .partition(|edit| parts::made_owner(baselines, &made, edit).is_some());
    for edit in first.into_iter().chain(later) {
        let key = edit.key();
        if key.parent.is_some()
            && parts::makes(edit)
            && baselines
                .get(root(key))
                .is_some_and(|owner| owner.presence == Presence::Absent)
            && !made.contains(root(key))
        {
            planner.plan.blockers.push(parts::no_owner(key));
            continue;
        }
        if let (Edit::Secret { path, token, .. }, Some(target)) =
            (edit, parts::made_owner(baselines, &made, edit))
        {
            planner.new_secret(target, path, token);
            continue;
        }
        planner.edit(edit);
    }
    waf::delete_with_url(baselines, &mut planner.plan);
    waf::clear_details(baselines, &mut planner.plan);
    check(baselines, edits, &mut planner.plan);
    planner.plan.preserved = parts::preserved(baselines, edits);
    planner.plan
}

/// The plan of a kind that a service of the device owns, and not mcpd.
fn plan_engine(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Option<Plan> {
    if edits
        .iter()
        .any(|edit| edit.key().kind.path() == baseline::onboarding::KIND)
    {
        return Some(baseline::onboarding::plan(baselines, edits));
    }
    if edits
        .iter()
        .any(|edit| edit.key().kind.path() == baseline::extensions::KIND)
    {
        return Some(baseline::extensions::plan(baselines, edits));
    }
    if let Some(edit) = edits
        .iter()
        .find(|edit| edit.key().kind.path() == baseline::PROVISION)
    {
        return Some(baseline::plan_provisioning(baselines, edits, edit));
    }
    if let Some(edit) = edits.iter().find(|edit| {
        !edit.is_requirement()
            && matches!(
                edit.key().kind.path().as_str(),
                iapps::SERVICE | iapps::TEMPLATE
            )
    }) {
        return Some(iapps::plan(baselines, edits, edit));
    }
    if edits
        .iter()
        .any(|edit| !edit.is_requirement() && edit.key().kind.path() == as3::KIND)
    {
        return Some(as3::plan(baselines, edits));
    }
    if let Some(edit) = edits
        .iter()
        .find(|edit| !edit.is_requirement() && edit.key().kind.path() == iapps_lx::KIND)
    {
        return Some(iapps_lx::plan(baselines, edits, edit.key()));
    }
    None
}

fn check(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit], plan: &mut Plan) {
    names::check(baselines, edits, plan);
    parts::check_places(baselines, plan);
    parts::check_waf_rules(baselines, plan);
    parts::check_web_security(baselines, plan);
    parts::check_servers(plan);
}

/// The part of an object that a field path names: by the field and the name
/// where the object has more than one collection of parts, else by the name.
#[must_use]
pub fn part_of<'b>(owner: &'b Observation, parts: &str, part: &str) -> Option<&'b Observation> {
    owner
        .parts
        .get(format!("{parts}/{part}").as_str())
        .or_else(|| owner.parts.get(part))
        .filter(|found| found.key.name.as_deref() == Some(part))
}

/// The word for one part of a collection, such as `member` for `members`.
fn singular(parts: &str) -> &str {
    parts.strip_suffix('s').unwrap_or(parts)
}

/// The observation of a part that the parent's read covers: present when
/// the parent has it, absent when the read covered every part.
fn part_baseline(
    baselines: &BTreeMap<ObjectRef, Observation>,
    key: &ObjectRef,
) -> Option<Observation> {
    let parent = baselines.get(key.parent.as_deref()?)?;
    if parent.presence != Presence::Present {
        return None;
    }
    if let Some(found) = parent.parts.values().find(|p| p.key == *key) {
        return Some(found.clone());
    }
    parent.provenance.complete.then(|| absent_part(parent, key))
}

fn absent_part(owner: &Observation, key: &ObjectRef) -> Observation {
    let mut absent = Observation::present(&owner.authority, key.clone(), owner.provenance.clone());
    absent.presence = Presence::Absent;
    absent
}

/// The blocker for an object that the read gave neither as present nor as
/// absent, such as one in a partition that the account does not see.
fn unproved(key: &ObjectRef, presence: &Presence) -> Problem {
    let mut text = format!("the read did not prove if {key} is present or absent");
    if let Presence::Unknown(UnreadReason::Failed(reason)) = presence {
        text = format!("{text}: {reason}");
    }
    blocker(Class::Stale, "bigip.preview.incomplete-baseline", text, key)
}

struct Planner<'a> {
    baselines: &'a BTreeMap<ObjectRef, Observation>,
    schema: Option<&'a Schema>,
    plan: Plan,
}

/// One field edit, after `converge` was expanded.
pub(crate) enum FieldEdit<'e> {
    Set(&'e Value),
    Null,
    Clear,
    Pending(&'e str),
}

impl Planner<'_> {
    fn edit(&mut self, edit: &Edit) {
        let key = edit.key();
        let derived;
        let baseline = if let Some(baseline) = self.baselines.get(key) {
            baseline
        } else {
            let with_owner = || {
                let owner = self.baselines.get(root(key))?;
                (key.parent.is_some() && owner.presence == Presence::Absent)
                    .then(|| absent_part(owner, key))
            };
            if let Some(field) = parts::hidden(self.baselines, key) {
                self.plan.blockers.push(blocker(
                    Class::Unsupported,
                    "bigip.preview.opaque",
                    format!(
                        "this read gives {} {field} only as text, so {key} is not known",
                        root(key)
                    ),
                    key,
                ));
                return;
            }
            if let Some(owner) = self.baselines.get(root(key))
                && matches!(owner.presence, Presence::Unknown(_))
            {
                self.plan
                    .blockers
                    .push(unproved(&owner.key, &owner.presence));
                return;
            }
            if let (Some(owner), Some(schema)) = (
                key.parent
                    .as_deref()
                    .and_then(|one| self.baselines.get(one)),
                self.schema,
            ) && let Some(problem) = parts::unlisted(owner, schema, key)
            {
                self.plan.blockers.push(problem);
                return;
            }
            let Some(part) = part_baseline(self.baselines, key).or_else(with_owner) else {
                self.plan.requirements.push(Requirement::Read(key.clone()));
                return;
            };
            derived = part;
            &derived
        };
        if matches!(baseline.presence, Presence::Unknown(_))
            && !matches!(edit, Edit::Activation { .. })
        {
            self.plan.blockers.push(unproved(key, &baseline.presence));
            return;
        }
        if !edit.is_requirement()
            && let Some(owner) = iapps::owner(self.baselines, baseline)
        {
            self.plan.blockers.push(blocker(
                Class::Conflict,
                "bigip.ownership.other",
                format!("{key} belongs to application service {owner}"),
                key,
            ));
            return;
        }
        match edit {
            Edit::Set { path, value, .. } => self.field(baseline, path, &FieldEdit::Set(value)),
            Edit::Pending { path, source, .. } => {
                self.field(baseline, path, &FieldEdit::Pending(source));
            }
            Edit::Clear { path, .. } => self.field(baseline, path, &FieldEdit::Clear),
            Edit::Add { .. } | Edit::Restore { .. } | Edit::Delete { .. }
                if variables::is_variable(&key.kind) =>
            {
                self.plan.blockers.push(variables::not_made(key));
            }
            Edit::Add { fields, .. } => self.add(baseline, fields),
            Edit::Restore { fields, .. } => self.make(baseline, fields, true),
            Edit::Delete { .. } => self.delete(baseline),
            Edit::Secret {
                path,
                token,
                recorded,
                ..
            } => self.secret(baseline, path, token, recorded.as_ref()),
            Edit::Converge {
                desired, managed, ..
            } => self.converge(baseline, desired, managed),
            Edit::Ensure { fields, .. } => self.ensure(baseline, fields),
            // The adaptor plans the switch back.
            Edit::RequirePresent { .. } | Edit::SwitchBack { .. } => {
                self.present(baseline);
            }
            Edit::RequireLink { field, name, .. } => self.link(baseline, field, name),
            // The adaptor reads it when it arranges the units.
            Edit::Activation { .. } | Edit::AsNamed { .. } | Edit::UseCopy { .. } => {}
        }
    }

    /// Checks that a field names an object. REST gives a collection that the
    /// catalogue does not describe under the name of its reference.
    fn link(&mut self, baseline: &Observation, field: &str, name: &str) {
        if !self.present(baseline) {
            return;
        }
        let key = &baseline.key;
        let native = format!("{field}Reference");
        let mut read = false;
        let mut objects = vec![baseline];
        while let Some(object) = objects.pop() {
            let mut state = object.field(field);
            if matches!(state, FieldState::Unread(_)) {
                state = object.field(&native);
            }
            read |= !matches!(state, FieldState::Unread(_));
            let found = match state {
                FieldState::Known { value, .. } => match value {
                    Value::Text(text) => *text == *name,
                    Value::List(names) => names.contains(&Value::from(name)),
                    _ => false,
                },
                FieldState::Opaque(text) => names_object(&text, name),
                _ => false,
            };
            if found {
                return;
            }
            objects.extend(object.parts.values());
        }
        self.plan.blockers.push(if read {
            blocker(
                Class::NotFound,
                "bigip.preview.absent",
                format!("{key} has no {field} {name}"),
                key,
            )
        } else {
            blocker(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                format!("{key} {field} was not read"),
                key,
            )
        });
    }

    fn ensure(&mut self, baseline: &Observation, fields: &BTreeMap<Box<str>, Value>) {
        if baseline.presence == Presence::Absent {
            self.add(baseline, fields);
            return;
        }
        let key = &baseline.key;
        for (field, value) in fields {
            let before = baseline.field(field);
            let same = rule_text::shows(&key.kind, field, &before, value);
            if !same {
                let blocker = if matches!(before, FieldState::Unread(_)) {
                    self.unread(key, &FieldPath::new([field.as_ref()]), key, field)
                } else {
                    blocker(
                        Class::Conflict,
                        "bigip.preview.exists",
                        format!(
                            "{key} is present with another {field}, and this plan only makes it when it is absent"
                        ),
                        key,
                    )
                };
                self.plan.blockers.push(blocker);
            }
            self.plan.differences.push(Difference {
                key: key.clone(),
                path: FieldPath::new([field.as_ref()]),
                before,
                proposed: Proposed::Value(value.clone()),
                classification: if same {
                    Classification::NoChange
                } else {
                    Classification::ManagedChange
                },
                baseline: baseline.provenance.revision,
            });
        }
    }

    fn converge(
        &mut self,
        baseline: &Observation,
        desired: &BTreeMap<Box<str>, Desired>,
        managed: &BTreeSet<Box<str>>,
    ) {
        if baseline.presence == Presence::Absent {
            let pending = desired
                .iter()
                .filter(|(field, _)| managed.contains(*field))
                .find_map(|(field, d)| match d {
                    Desired::Pending(source) => Some((field, source)),
                    _ => None,
                });
            if let Some((field, source)) = pending {
                self.pending(baseline, &FieldPath::new([field.as_ref()]), source);
                return;
            }
            let fields = desired
                .iter()
                .filter(|(field, _)| managed.contains(*field))
                .filter_map(|(field, desired)| match desired {
                    Desired::Value(value) => Some((field.clone(), value.clone())),
                    _ => None,
                })
                .collect();
            self.add(baseline, &fields);
            return;
        }
        for field in managed {
            let path = FieldPath::new([field.as_ref()]);
            let edit = match desired.get(field) {
                Some(Desired::Value(value)) => FieldEdit::Set(value),
                Some(Desired::Null) => FieldEdit::Null,
                Some(Desired::Pending(source)) => FieldEdit::Pending(source),
                None => FieldEdit::Clear,
            };
            self.field(baseline, &path, &edit);
        }
    }

    fn present(&mut self, baseline: &Observation) -> bool {
        if baseline.presence == Presence::Present {
            return true;
        }
        let key = &baseline.key;
        self.plan.blockers.push(blocker(
            Class::NotFound,
            "bigip.preview.absent",
            format!("{key} is not present"),
            key,
        ));
        false
    }

    /// The observation of the object or the part that a path names, and the
    /// field in it.
    fn target<'b>(
        &mut self,
        baseline: &'b Observation,
        path: &FieldPath,
    ) -> Option<(&'b Observation, Box<str>)> {
        let key = &baseline.key;
        let unlisted = path.0.first().is_some_and(|parts| {
            let known = self.schema.and_then(|schema| schema.get(&key.kind));
            let field = known.and_then(|known| known.get(parts));
            field.is_some_and(|field| matches!(field.form, Form::Parts(_)))
                && matches!(baseline.fields.get(parts), Some(FieldState::Unread(_)))
        });
        // One nested block has no name, so its field and a member are the path.
        if let [block, field] = path.0.as_slice()
            && let Some([one]) = baseline.blocks.get(block).map(Vec::as_slice)
            && one.key.name.is_none()
        {
            return Some((one, field.clone()));
        }
        match path.0.as_slice() {
            [field] => Some((baseline, field.clone())),
            [parts, part, field]
                if !baseline.parts.is_empty() || parts.as_ref() == "members" || unlisted =>
            {
                match part_of(baseline, parts, part) {
                    Some(member) => Some((member, field.clone())),
                    None if baseline.provenance.complete && !unlisted => {
                        self.plan.blockers.push(blocker(
                            Class::NotFound,
                            "bigip.preview.absent",
                            format!("{key} has no {} {part}", singular(parts)),
                            key,
                        ));
                        None
                    }
                    None => {
                        self.plan.blockers.push(blocker(
                            Class::Stale,
                            "bigip.preview.incomplete-baseline",
                            format!("the read of {key} did not cover {} {part}", singular(parts)),
                            key,
                        ));
                        None
                    }
                }
            }
            _ => {
                self.plan.blockers.push(blocker(
                    Class::Invalid,
                    "bigip.preview.path",
                    format!("{path} is not a field of {}", key.kind.path()),
                    key,
                ));
                None
            }
        }
    }

    /// Whether a kind of the catalogue has neither this field nor entries with
    /// its name. A later plan could not read back what a create gives it.
    fn unreadable(&self, kind: &Kind, field: &str) -> bool {
        self.schema.is_some_and(|schema| {
            schema.get(kind).is_some_and(|known| {
                known.get(field).is_none() && (field != CODE || known.code.is_none())
            }) && schema
                .get(&Kind::new(&format!("{}/{field}", kind.path())))
                .is_none()
        })
    }

    /// The blocker for a change of a field that the catalogue marks as only
    /// readable so far. `object` is the object or the part that has the field.
    fn unproven(
        &self,
        object: &ObjectRef,
        key: &ObjectRef,
        path: &str,
        field: &str,
    ) -> Option<Problem> {
        let known = self.schema?.get(&object.kind)?.get(field)?;
        let why = if known.form.block().is_some() {
            "has nested fields: change each of them on its own"
        } else if known.unproven_write {
            "can be read, but no lab result shows yet that BIG-IP keeps a change of it"
        } else {
            return None;
        };
        Some(blocker(
            Class::Unsupported,
            "bigip.preview.unproven-write",
            format!("{key} {path} {why}"),
            key,
        ))
    }

    /// The blocker for a field with no value in the baseline. `object` is the
    /// object or the part that has the field.
    fn unread(
        &self,
        key: &ObjectRef,
        path: &FieldPath,
        object: &ObjectRef,
        field: &str,
    ) -> Problem {
        let known = self.schema.and_then(|schema| schema.get(&object.kind));
        let known = known.filter(|known| known.get(field).is_none());
        let kind = object.kind.path();
        let native = known.and_then(|known| {
            let mut fields = known.fields.iter();
            fields.find(|one| [&*one.tmsh, &*one.rest].contains(&field))
        });
        if let Some(native) = native {
            return blocker(
                Class::Invalid,
                "bigip.preview.path",
                format!(
                    "{key} {path}: {field} is the name on the device, and the catalogue calls this field of {kind} {}",
                    native.name
                ),
                key,
            );
        }
        let reason = if known.is_some() {
            format!(", and the catalogue has no field {field} of {kind}")
        } else {
            String::new()
        };
        blocker(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            format!("{key} {path} was not read{reason}"),
            key,
        )
    }

    fn pending(&mut self, baseline: &Observation, path: &FieldPath, source: &str) {
        self.plan.differences.push(Difference {
            key: baseline.key.clone(),
            path: path.clone(),
            before: FieldState::Unread(UnreadReason::NotRequested),
            proposed: Proposed::Pending(source.into()),
            classification: Classification::Pending,
            baseline: baseline.provenance.revision,
        });
    }

    /// Why no edit can change the field: the read did not give a value to compare.
    fn without_value(
        &self,
        baseline: &Observation,
        path: &FieldPath,
        object: &Observation,
        field: &str,
        before: &FieldState,
    ) -> Option<Problem> {
        let key = &baseline.key;
        let opaque = |message: String| {
            let code = "bigip.preview.opaque";
            Some(blocker(Class::Unsupported, code, message, key))
        };
        if !matches!(before, FieldState::Unread(_) | FieldState::Opaque(_)) {
            return None;
        }
        let entry = bigip_object::Kind::new(&format!("{}/{field}", object.key.kind.path()));
        if object.parts.values().any(|part| part.key.kind == entry) {
            return opaque(format!(
                "{key} {path} is a collection that no edit replaces: add or delete each entry, of the kind {}",
                entry.path()
            ));
        }
        if matches!(before, FieldState::Unread(_)) {
            return Some(self.unread(key, path, &object.key, field));
        }
        opaque(format!(
            "{key} {path} has a value that the catalogue does not understand"
        ))
    }

    fn field(&mut self, baseline: &Observation, path: &FieldPath, edit: &FieldEdit<'_>) {
        if !self.present(baseline) {
            return;
        }
        let key = &baseline.key;
        let Some((object, field)) = self.target(baseline, path) else {
            return;
        };
        let kind = &object.key.kind;
        let (proposed, change) = match edit {
            FieldEdit::Pending(source) => {
                self.pending(baseline, path, source);
                return;
            }
            edit if variables::is_variable(&object.key.kind) => {
                match variables::change(object, &field, edit) {
                    Ok(change) => change,
                    Err(problem) => {
                        self.plan.blockers.push(problem);
                        return;
                    }
                }
            }
            FieldEdit::Set(value) => {
                let value = self.list_of(kind, &field, (*value).clone());
                let value = parts::writable(kind, &field, value);
                (Proposed::Value(value.clone()), Change::Set(value))
            }
            FieldEdit::Null => (Proposed::Null, Change::Null),
            FieldEdit::Clear => (Proposed::Default, Change::Clear),
        };
        if matches!(edit, FieldEdit::Set(_)) && variables::is_secret(object, &field) {
            self.plan.blockers.push(blocker(
                Class::Invalid,
                "bigip.preview.secret-value",
                format!("{key} {path} is a field for a secret: give a token, not a value"),
                key,
            ));
            return;
        }
        let before = object.field(&field);
        let shown = matches!(&change, Change::Set(value)
            if parts::same_list(kind, &field, &before, value) == Some(true));
        if !shown && let Some(blocker) = self.without_value(baseline, path, object, &field, &before)
        {
            self.plan.blockers.push(blocker);
            return;
        }
        let same = match &change {
            Change::Set(value) => rule_text::shows(kind, &field, &before, value),
            Change::Null => before == FieldState::ExplicitNull,
            _ => match &before {
                FieldState::Unset
                | FieldState::Known {
                    origin: Origin::Default { .. },
                    ..
                } => true,
                // A device can show a default as it shows a value.
                before => self
                    .schema
                    .and_then(|schema| schema.get(kind)?.get(&field))
                    .is_some_and(|known| rule_text::is_cleared(known, before)),
            },
        };
        if !same && let Some(problem) = self.unproven(&object.key, key, &path.to_string(), &field) {
            self.plan.blockers.push(problem);
        }
        if !same {
            let inverse = self.inverse(key, path, object, &field, &before);
            self.plan.operations.push(Operation {
                target: object.key.clone(),
                field: Some(field),
                change,
                inverse,
            });
        }
        self.plan.differences.push(Difference {
            key: key.clone(),
            path: path.clone(),
            before,
            proposed,
            classification: if same {
                Classification::NoChange
            } else {
                Classification::ManagedChange
            },
            baseline: baseline.provenance.revision,
        });
    }

    /// The change that gives a field its earlier state back.
    fn inverse(
        &mut self,
        key: &ObjectRef,
        path: &FieldPath,
        object: &Observation,
        field: &str,
        before: &FieldState,
    ) -> Change {
        let why = if object.fields.contains_key(DECLARED_PROTECTED) {
            format!(
                "the replacement of {key} cannot be undone: the observed application has protected inputs that a declaration cannot give back"
            )
        } else {
            match restore(before) {
                Change::Clear if waf::stays(object, field) => {
                    format!("{key} {path} cannot be undone: BIG-IP does not clear this value")
                }
                Change::Set(value) => {
                    return Change::Set(parts::writable(&object.key.kind, field, value));
                }
                other => return other,
            }
        };
        self.plan.irreversible.push(blocker(
            Class::Unsupported,
            "bigip.preview.irreversible",
            why,
            key,
        ));
        Change::Irreversible
    }

    /// A secret field of an object that this plan creates. The delete of the
    /// object is its inverse too.
    fn new_secret(&mut self, target: &ObjectRef, path: &FieldPath, token: &SecretToken) {
        let created =
            |op: &Operation| op.target == *target && matches!(op.change, Change::Create(_));
        let Some(field) = path.0.last() else { return };
        // A create that did not come into the plan has its own problem there.
        if !self.plan.operations.iter().any(created) {
            return;
        }
        if !is_secret(&target.kind.path(), field) {
            self.plan.blockers.push(no_secret_field(target, path));
            return;
        }
        if self.unreadable(&target.kind, field) {
            let problem = self.unread(target, path, target, field);
            self.plan.blockers.push(problem);
        }
        if let Some(problem) = self.unproven(target, target, field, field) {
            self.plan.blockers.push(problem);
        }
        self.plan.operations.push(Operation {
            target: target.clone(),
            field: Some(field.clone()),
            change: Change::Secret(token.clone()),
            inverse: Change::Delete,
        });
        self.plan.differences.push(Difference {
            key: target.clone(),
            path: FieldPath::new([field.as_ref()]),
            before: FieldState::Unset,
            proposed: Proposed::Secret(token.clone(), SecretEvidence::Unknown),
            classification: Classification::ManagedChange,
            baseline: None,
        });
    }

    /// A secret field: written again unless the journal records this token
    /// and the object did not change after.
    fn secret(
        &mut self,
        baseline: &Observation,
        path: &FieldPath,
        token: &SecretToken,
        recorded: Option<&SecretToken>,
    ) {
        if !self.present(baseline) {
            return;
        }
        let key = &baseline.key;
        let Some((object, field)) = self.target(baseline, path) else {
            return;
        };
        if !variables::is_secret(object, &field) {
            self.plan.blockers.push(no_secret_field(key, path));
            return;
        }
        let current = recorded;
        let same = current.is_some_and(|r| r == token);
        if !same && let Some(problem) = self.unproven(&object.key, key, &path.to_string(), &field) {
            self.plan.blockers.push(problem);
        }
        if !same {
            if current.is_none() {
                self.plan.irreversible.push(blocker(
                    Class::Unsupported,
                    "bigip.preview.irreversible",
                    format!(
                        "the write of {key} {path} cannot be undone: no record gives the secret that it replaces"
                    ),
                    key,
                ));
            }
            self.plan.operations.push(Operation {
                target: object.key.clone(),
                field: Some(field),
                change: Change::Secret(token.clone()),
                inverse: current.map_or(Change::Irreversible, |r| Change::Secret(r.clone())),
            });
        }
        self.plan.differences.push(Difference {
            key: key.clone(),
            path: path.clone(),
            before: object.field(path.0.last().map_or("", AsRef::as_ref)),
            proposed: Proposed::Secret(
                token.clone(),
                if same {
                    SecretEvidence::Recorded
                } else {
                    SecretEvidence::Unknown
                },
            ),
            classification: if same {
                Classification::NoChange
            } else {
                Classification::ManagedChange
            },
            baseline: baseline.provenance.revision,
        });
    }

    /// The words of a list that an edit gives as one text.
    fn list_of(&self, kind: &Kind, field: &str, value: Value) -> Value {
        let known = self.schema.and_then(|schema| schema.get(kind)?.get(field));
        match (known.map(|field| &field.form), &value) {
            (Some(form @ Form::List(_)), Value::Text(text)) => form.read(text),
            _ => value,
        }
    }

    fn add(&mut self, baseline: &Observation, fields: &BTreeMap<Box<str>, Value>) {
        self.make(baseline, fields, false);
    }

    /// `again` is for an object that a revert gives back: the read before its
    /// delete gave each of its fields.
    fn make(&mut self, baseline: &Observation, fields: &BTreeMap<Box<str>, Value>, again: bool) {
        let key = &baseline.key;
        if let Some(name) = fields.keys().find(|name| is_secret(&key.kind.path(), name)) {
            self.plan.blockers.push(blocker(
                Class::Invalid,
                "bigip.preview.secret-value",
                format!(
                    "{key} {name} is a field for a secret: give a token for it, and not a value"
                ),
                key,
            ));
            return;
        }
        match baseline.presence {
            Presence::Absent => {
                // The operation stays in the plan, so that the checks of the
                // adaptor report their problems too.
                let unknown = fields
                    .keys()
                    .filter(|f| !again && self.unreadable(&key.kind, f));
                let unknown: Vec<_> = unknown
                    .map(|f| self.unread(key, &FieldPath::new([f.as_ref()]), key, f))
                    .collect();
                self.plan.blockers.extend(unknown);
                // A revert gives back only what the device had.
                let unproven = fields.keys().filter(|_| !again);
                let unproven: Vec<_> = unproven
                    .filter_map(|name| self.unproven(key, key, name, name))
                    .collect();
                self.plan.blockers.extend(unproven);
                let mut fields = fields.clone();
                for (name, value) in &mut fields {
                    *value = self.list_of(&key.kind, name, value.clone());
                }
                if let Err(problem) =
                    parts::append(self.baselines, &self.plan.operations, key, &mut fields)
                {
                    self.plan.blockers.push(problem);
                    return;
                }
                self.plan.operations.push(Operation {
                    target: key.clone(),
                    field: None,
                    change: Change::Create(fields),
                    inverse: Change::Delete,
                });
                self.object_difference(baseline, Proposed::Present, true);
            }
            Presence::Present => self.plan.blockers.push(blocker(
                Class::Conflict,
                "bigip.preview.exists",
                format!("{key} exists already"),
                key,
            )),
            Presence::Unknown(_) => self.plan.blockers.push(unproved(key, &baseline.presence)),
        }
    }

    fn delete(&mut self, baseline: &Observation) {
        let key = &baseline.key;
        match baseline.presence {
            Presence::Present => {
                // A create cannot give back a secret, so such a delete has
                // no inverse.
                let sealed = baseline
                    .fields
                    .iter()
                    .find(|(name, state)| {
                        is_secret(&key.kind.path(), name) && !matches!(state, FieldState::Unset)
                    })
                    .map(|(name, _)| {
                        format!("{key} {name} is a secret that a create cannot give back")
                    });
                let inverse = if key.kind.path() == "sys/app-service" {
                    Err("the observed declaration cannot prove complete restoration".into())
                } else {
                    // The draft removes each entry too, so its own inverse
                    // gives the entry back. The device makes its own again.
                    let covered = baseline.parts.values().all(|part| {
                        parts::is_made(part)
                            || parts::is_in_text(&part.key.kind)
                            || parts::is_waf_profile(self.baselines, baseline, part)
                            || self
                                .plan
                                .operations
                                .iter()
                                .any(|op| op.target == part.key && op.change == Change::Delete)
                    });
                    sealed.map_or_else(|| restorable(baseline, covered, self.schema), Err)
                };
                let inverse = match inverse {
                    Ok(fields) => Change::Create(fields),
                    // The delete goes on, and the plan declares that it has
                    // no inverse.
                    Err(why) => {
                        self.plan.irreversible.push(blocker(
                            Class::Unsupported,
                            "bigip.preview.irreversible",
                            format!("the delete of {key} cannot be undone: {why}"),
                            key,
                        ));
                        Change::Irreversible
                    }
                };
                self.plan.operations.push(Operation {
                    target: key.clone(),
                    field: None,
                    change: Change::Delete,
                    inverse,
                });
                self.object_difference(baseline, Proposed::Absent, true);
            }
            Presence::Absent => self.object_difference(baseline, Proposed::Absent, false),
            Presence::Unknown(_) => self.plan.blockers.push(unproved(key, &baseline.presence)),
        }
    }

    fn object_difference(&mut self, baseline: &Observation, proposed: Proposed, change: bool) {
        self.plan.differences.push(Difference {
            key: baseline.key.clone(),
            path: FieldPath(vec![]),
            before: FieldState::Unset,
            proposed,
            classification: if change {
                Classification::ManagedChange
            } else {
                Classification::NoChange
            },
            baseline: baseline.provenance.revision,
        });
    }
}

/// The explicit fields of an object, if a create can restore it, or why
/// it cannot.
fn restorable(
    baseline: &Observation,
    parts_covered: bool,
    schema: Option<&Schema>,
) -> Result<BTreeMap<Box<str>, Value>, String> {
    let key = &baseline.key;
    let known = schema.and_then(|schema| schema.get(&key.kind));
    let set_by_device =
        |name: &str| known.is_some_and(|known| known.get(name).is_some_and(|field| field.device));
    if !parts_covered {
        return Err(format!(
            "{key} has parts that a create does not restore yet"
        ));
    }
    let mut fields = BTreeMap::new();
    let collections: BTreeSet<String> = baseline
        .parts
        .values()
        .filter(|part| !parts::is_in_text(&part.key.kind))
        .filter_map(|part| Some(part.key.kind.path().rsplit('/').next()?.to_owned()))
        .collect();
    for (name, state) in &baseline.fields {
        // The entries of a covered collection come back with their own
        // creates.
        if is_secret(&key.kind.path(), name)
            || collections.contains(&**name)
            || parts::is_subcollection(&collections, name, state)
            || parts::is_reported(&key.kind, name, state)
        {
            continue;
        }
        match parts::needed_by_rules(baseline, name, state) {
            Some(true) => continue,
            Some(false) => {
                return Err(format!(
                    "{name} has a word that no rule needs, and a create does not give it back"
                ));
            }
            None => {}
        }
        if set_by_device(name) {
            // An operator can force a node down, but a create gives no state.
            if matches!(state.value(), Some(Value::Text(text)) if &**text == "user-down") {
                return Err(format!(
                    "{name} is user-down, which a create does not give back"
                ));
            }
            continue;
        }
        // The catalogue describes some lists as text.
        let text = match state {
            FieldState::Opaque(text)
            | FieldState::Known {
                value: Value::Text(text),
                origin: Origin::Explicit,
            } => Some(&**text),
            _ => None,
        };
        if text.is_some_and(|text| parts::is_short_name(key, text)) {
            return Err(format!(
                "{name} looks like a name without its first slash, which a create cannot give back"
            ));
        }
        // A read hides a secret in the text of a block.
        if text.is_some_and(|text| text.contains("<clear>") || text.contains("<encrypted>")) {
            return Err(format!(
                "{name} has a secret that a create cannot give back"
            ));
        }
        if let Some(value) = text.and_then(|text| parts::block(&key.kind, name, text)) {
            fields.insert(name.clone(), value);
            continue;
        }
        if text.is_some_and(|text| parts::is_unknown_list(&key.kind, text)) {
            return Err(format!("{name} has a list that a create cannot give back"));
        }
        match state {
            FieldState::Known {
                value,
                origin: Origin::Explicit,
            } => {
                if parts::is_untested_list(&key.kind, name, value) {
                    return Err(format!("{name} has a list that a create cannot give back"));
                }
                fields.insert(name.clone(), value.clone());
            }
            FieldState::Opaque(text) if parts::implied(&key.kind, name, text) => {}
            // A field that the catalogue does not describe keeps the
            // native name and the text of the source that read it. One
            // word goes back as it was, through the same route.
            FieldState::Opaque(text) if is_word(text) => {
                fields.insert(name.clone(), Value::Text(text.clone()));
            }
            FieldState::Unread(_) | FieldState::Opaque(_) => {
                return Err(format!("{name} has a value that a create cannot give back"));
            }
            _ => {}
        }
    }
    parents::keep_none(baseline, &mut fields);
    Ok(fields)
}

/// Whether opaque text is one plain word, which a codec can write back as
/// it was read.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-./:%,+=@~".contains(&b))
}

/// The change that gives a field its state in the baseline again.
fn restore(before: &FieldState) -> Change {
    match before {
        FieldState::Known {
            value,
            origin: Origin::Explicit | Origin::Inherited { .. },
        } => Change::Set(value.clone()),
        FieldState::ExplicitNull => Change::Null,
        _ => Change::Clear,
    }
}

fn no_secret_field(key: &ObjectRef, path: &FieldPath) -> Problem {
    blocker(
        Class::Invalid,
        "bigip.preview.secret-field",
        format!("{key} {path} is not a field for a secret, so it takes no token"),
        key,
    )
}

fn blocker(class: Class, code: &str, message: String, key: &ObjectRef) -> Problem {
    Problem::new(class, code, message).target(key.to_string())
}

/// Whether text that the catalogue does not describe has a name as one of its
/// words. tmsh shows a name from its folder, so without the first slash or as the
/// short name of an object of `/Common`, and the JSON of a REST reply does not.
fn names_object(text: &str, name: &str) -> bool {
    let shown = text.trim_start();
    let of_tmsh = shown.starts_with('{') && !shown.starts_with("{\"");
    let relative =
        [name.strip_prefix('/'), name.strip_prefix("/Common/")].map(|n| n.filter(|_| of_tmsh));
    text.split(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '"'))
        .any(|word| word == name || (!word.is_empty() && relative.contains(&Some(word))))
}

#[cfg(test)]
mod tests {
    use bigip_object::{Field, KindSchema, Provenance};

    use super::*;

    #[test]
    fn a_name_in_text_of_tmsh_can_start_at_the_root_folder() {
        let tmsh = "{\n    P/portal {\n        context all\n    }\n    http { }\n}";
        for (name, found) in [
            ("/P/portal", true),
            ("/Common/http", true),
            ("/Q/portal", false),
            ("/P/port", false),
        ] {
            assert_eq!(names_object(tmsh, name), found, "{name}");
        }
        let rest = r#"{"items": [{"name": "P/portal", "fullPath": "/P/web"}]}"#;
        assert!(names_object(rest, "/P/web"));
        assert!(!names_object(rest, "/P/portal"));
    }

    fn provenance(complete: bool) -> Provenance {
        Provenance {
            source: "rest".into(),
            revision: Some(7),
            complete,
        }
    }

    fn pool(complete: bool, ratio: FieldState) -> (ObjectRef, Observation) {
        let key = ObjectRef::new("ltm/pool", "/P/checkout");
        let mut pool = Observation::present("east-a", key.clone(), provenance(complete));
        let member_key = key.clone().part("ltm/pool/members", "/P/web1:8443");
        let mut member = Observation::present("east-a", member_key, provenance(complete));
        member.fields.insert("ratio".into(), ratio);
        pool.parts.insert("/P/web1:8443".into(), member);
        (key, pool)
    }

    fn set(key: &ObjectRef, member: &str, ratio: i64) -> Edit {
        Edit::Set {
            key: key.clone(),
            path: FieldPath::new(["members", member, "ratio"]),
            value: Value::Integer(ratio),
        }
    }

    #[test]
    fn a_ratio_edit_gives_one_operation_with_its_inverse() {
        let (key, pool) = pool(true, FieldState::explicit(2));
        let plan = plan(
            &BTreeMap::from([(key.clone(), pool)]),
            &[set(&key, "/P/web1:8443", 5)],
        );
        assert_eq!(plan.blockers, vec![]);
        assert_eq!(plan.operations[0].inverse, Change::Set(Value::Integer(2)));
        assert_eq!(plan.operations[0].owner(), &key);
        assert_eq!(plan.differences[0].baseline, Some(7));
    }

    #[test]
    fn an_incomplete_baseline_blocks() {
        let (key, partial) = pool(false, FieldState::explicit(2));
        let result = plan(
            &BTreeMap::from([(key.clone(), partial)]),
            &[set(&key, "/P/web9:8443", 5)],
        );
        assert_eq!(result.blockers[0].code, "bigip.preview.incomplete-baseline");
        let (key, unread) = pool(true, FieldState::Unread(UnreadReason::Truncated));
        let result = plan(
            &BTreeMap::from([(key.clone(), unread)]),
            &[set(&key, "/P/web1:8443", 5)],
        );
        assert_eq!(result.blockers[0].class, Class::Stale);
    }

    fn monitor(password: FieldState) -> (ObjectRef, Observation) {
        let key = ObjectRef::new("ltm/monitor/http", "/P/probe");
        let mut monitor = Observation::present("east-a", key.clone(), provenance(true));
        monitor.fields.insert("password".into(), password);
        monitor
            .fields
            .insert("interval".into(), FieldState::explicit(5));
        (key, monitor)
    }

    fn token(name: &str) -> SecretToken {
        SecretToken::new(name).expect("a valid token")
    }

    fn secret(key: &ObjectRef, name: &str, recorded: Option<&str>) -> Edit {
        Edit::Secret {
            key: key.clone(),
            path: FieldPath::new(["password"]),
            token: token(name),
            recorded: recorded.map(token),
        }
    }

    #[test]
    fn an_edit_of_a_new_object_goes_into_its_add() {
        let pool = ObjectRef::new("ltm/pool", "/P/new");
        let member = pool.clone().part("ltm/pool/members", "/P/web:80");
        let add = |key: &ObjectRef| Edit::Add {
            key: key.clone(),
            fields: BTreeMap::new(),
        };
        let set = |key: &ObjectRef, path: &[&str]| Edit::Set {
            key: key.clone(),
            path: FieldPath::new(path.iter().copied()),
            value: 3.into(),
        };
        let other = set(&ObjectRef::new("ltm/pool", "/P/old"), &["min-up-members"]);
        let clear = Edit::Clear {
            key: pool.clone(),
            path: FieldPath::new(["slow-ramp-time"]),
        };
        let absent = set(&pool, &["members", "/P/other:80", "ratio"]);
        let mut edits = vec![];
        for edit in [
            add(&pool),
            add(&member),
            set(&pool, &["min-up-members"]),
            set(&pool, &["slow-ramp-time"]),
            clear,
            set(&pool, &["members", "/P/web:80", "ratio"]),
            other.clone(),
            absent.clone(),
        ] {
            edit.record(&mut edits);
        }
        let made = |key: &ObjectRef, field: &str| Edit::Add {
            key: key.clone(),
            fields: BTreeMap::from([(field.into(), 3.into())]),
        };
        let first = [made(&pool, "min-up-members"), made(&member, "ratio")];
        assert_eq!(edits, [&first[..], &[other, absent]].concat());

        // After a delete, the object is not new.
        let mut edits = vec![add(&pool), Edit::Delete { key: pool.clone() }];
        let late = set(&pool, &["min-up-members"]);
        late.clone().record(&mut edits);
        assert_eq!(edits.last(), Some(&late));
    }

    #[test]
    fn a_secret_with_no_record_is_written_and_has_no_inverse() {
        let (key, monitor) = monitor(FieldState::Opaque("<encrypted>".into()));
        let plan = plan(
            &BTreeMap::from([(key.clone(), monitor)]),
            &[secret(&key, "probe-v2", None)],
        );
        assert_eq!(plan.blockers, vec![]);
        assert_eq!(plan.operations[0].change, Change::Secret(token("probe-v2")));
        assert_eq!(plan.operations[0].inverse, Change::Irreversible);
        assert_eq!(plan.irreversible[0].code, "bigip.preview.irreversible");
        assert_eq!(
            plan.differences[0].proposed,
            Proposed::Secret(token("probe-v2"), SecretEvidence::Unknown)
        );
    }

    #[test]
    fn a_recorded_secret_on_an_unchanged_object_is_no_change() {
        let (key, monitor) = monitor(FieldState::Opaque("<encrypted>".into()));
        let baselines = BTreeMap::from([(key.clone(), monitor)]);
        let plan = plan(&baselines, &[secret(&key, "probe-v2", Some("probe-v2"))]);
        assert_eq!(plan.operations, vec![]);
        assert_eq!(plan.differences[0].classification, Classification::NoChange);
        assert_eq!(
            plan.differences[0].proposed,
            Proposed::Secret(token("probe-v2"), SecretEvidence::Recorded)
        );
        // A new token over a current record can go back to the recorded one.
        let next = super::plan(&baselines, &[secret(&key, "probe-v3", Some("probe-v2"))]);
        assert_eq!(
            next.operations[0].inverse,
            Change::Secret(token("probe-v2"))
        );
    }

    #[test]
    fn a_secret_field_takes_only_a_token() {
        let (key, monitor) = monitor(FieldState::Opaque("<encrypted>".into()));
        let baselines = BTreeMap::from([(key.clone(), monitor)]);
        let literal = Edit::Set {
            key: key.clone(),
            path: FieldPath::new(["password"]),
            value: Value::Text("hunter2".into()),
        };
        assert_eq!(
            plan(&baselines, &[literal]).blockers[0].code,
            "bigip.preview.secret-value"
        );
        let elsewhere = Edit::Secret {
            key: key.clone(),
            path: FieldPath::new(["interval"]),
            token: token("probe-v2"),
            recorded: None,
        };
        assert_eq!(
            plan(&baselines, &[elsewhere]).blockers[0].code,
            "bigip.preview.secret-field"
        );
        let new = ObjectRef::new("ltm/monitor/http", "/P/other");
        let mut absent = Observation::present("east-a", new.clone(), provenance(true));
        absent.presence = Presence::Absent;
        let add = Edit::Add {
            key: new.clone(),
            fields: BTreeMap::from([("password".into(), Value::Text("hunter2".into()))]),
        };
        let blockers = plan(&BTreeMap::from([(new, absent)]), &[add]).blockers;
        assert_eq!(blockers[0].code, "bigip.preview.secret-value");
        assert!(!blockers[0].message.contains("hunter2"));
    }

    #[test]
    fn the_delete_of_an_object_with_a_secret_cannot_be_reverted() {
        let (key, monitor) = monitor(FieldState::Opaque("<encrypted>".into()));
        let plan = plan(
            &BTreeMap::from([(key.clone(), monitor)]),
            &[Edit::Delete { key: key.clone() }],
        );
        assert_eq!(plan.operations[0].change, Change::Delete);
        assert_eq!(plan.operations[0].inverse, Change::Irreversible);
        assert!(plan.irreversible[0].message.contains("secret"));
        let (key, monitor) = self::monitor(FieldState::Unset);
        let plan = super::plan(
            &BTreeMap::from([(key.clone(), monitor)]),
            &[Edit::Delete { key }],
        );
        let Change::Create(fields) = &plan.operations[0].inverse else {
            panic!("a create");
        };
        assert!(!fields.contains_key("password"));
    }

    #[test]
    fn a_missing_baseline_is_a_requirement() {
        let key = ObjectRef::new("ltm/pool", "/P/checkout");
        let plan = plan(&BTreeMap::new(), &[set(&key, "/P/web1:8443", 5)]);
        assert_eq!(plan.requirements, vec![Requirement::Read(key)]);
    }

    fn rule(source: Option<&str>) -> (ObjectRef, Observation) {
        let key = ObjectRef::new("ltm/rule", "/P/redirect");
        let mut rule = Observation::present("east-a", key.clone(), provenance(true));
        rule.fields.insert(
            "source".into(),
            source.map_or(FieldState::Unset, FieldState::explicit),
        );
        (key, rule)
    }

    /// Each edit that writes a field with the mark is refused. An edit that
    /// changes nothing is not, and a delete keeps its way back.
    #[test]
    fn a_field_with_an_unproven_write_can_only_be_read() {
        let mut known = KindSchema::new("ltm/rule");
        known.fields = vec![
            Field::new("source", Form::Text).unproven_write(),
            Field::new("description", Form::Text),
        ];
        let schema = Schema::new([known]);
        let (key, rule) = rule(Some("old"));
        let there = BTreeMap::from([(key.clone(), rule)]);
        let mut absent = Observation::present("east-a", key.clone(), provenance(true));
        absent.presence = Presence::Absent;
        let absent = BTreeMap::from([(key.clone(), absent)]);
        let path = FieldPath::new(["source"]);
        let set = |value: &str| Edit::Set {
            key: key.clone(),
            path: path.clone(),
            value: value.into(),
        };
        let fields = BTreeMap::from([("source".into(), "old".into())]);
        let clear = Edit::Clear {
            key: key.clone(),
            path: path.clone(),
        };
        let add = Edit::Add {
            key: key.clone(),
            fields: fields.clone(),
        };
        let codes = |baselines, edit: &Edit| {
            let plan = plan_with(baselines, std::slice::from_ref(edit), Some(&schema));
            let codes = plan.blockers.iter().map(|b| b.code.clone());
            codes.collect::<Vec<_>>()
        };
        for (baselines, edit) in [(&there, set("new")), (&there, clear), (&absent, add)] {
            let expected = ["bigip.preview.unproven-write"];
            assert_eq!(codes(baselines, &edit), expected, "{edit:?}");
        }
        assert_eq!(codes(&there, &set("old")), Vec::<String>::new());

        let delete = Edit::Delete { key: key.clone() };
        let plan = plan_with(&there, &[delete], Some(&schema));
        assert_eq!(plan.blockers, []);
        assert_eq!(plan.operations[0].inverse, Change::Create(fields));
    }

    #[test]
    fn a_clear_restores_the_value_before() {
        let (key, written) = rule(Some("when HTTP_REQUEST {}"));
        let path = FieldPath::new(["source"]);
        let result = plan(
            &BTreeMap::from([(key.clone(), written)]),
            &[Edit::Clear {
                key: key.clone(),
                path,
            }],
        );
        assert_eq!(result.operations[0].change, Change::Clear);
        assert_eq!(
            result.operations[0].inverse,
            Change::Set(Value::Text("when HTTP_REQUEST {}".into()))
        );
        let (key, unset) = rule(None);
        let cleared = plan(
            &BTreeMap::from([(key.clone(), unset)]),
            &[Edit::Clear {
                key,
                path: FieldPath::new(["source"]),
            }],
        );
        assert_eq!(cleared.operations, vec![]);
        assert_eq!(
            cleared.differences[0].classification,
            Classification::NoChange
        );
    }

    #[test]
    fn converge_sets_managed_fields_and_clears_the_rest() {
        let (key, mut rule) = rule(Some("old"));
        rule.fields
            .insert("description".into(), FieldState::explicit("kept"));
        rule.fields
            .insert("app_service".into(), FieldState::explicit("managed"));
        let edit = Edit::Converge {
            key: key.clone(),
            desired: BTreeMap::from([("source".into(), Desired::Value(Value::Text("new".into())))]),
            managed: BTreeSet::from(["source".into(), "app_service".into()]),
        };
        let result = plan(&BTreeMap::from([(key, rule)]), &[edit]);
        let changes: Vec<_> = result
            .operations
            .iter()
            .map(|op| (op.field.as_deref().unwrap_or_default(), &op.change))
            .collect();
        assert_eq!(
            changes,
            vec![
                ("app_service", &Change::Clear),
                ("source", &Change::Set(Value::Text("new".into())))
            ]
        );
    }

    #[test]
    fn converge_adds_an_absent_object_and_pending_waits() {
        let key = ObjectRef::new("ltm/rule", "/P/new");
        let absent = Observation {
            presence: Presence::Absent,
            ..Observation::present("east-a", key.clone(), provenance(true))
        };
        let managed = BTreeSet::from(["source".into()]);
        let edit = Edit::Converge {
            key: key.clone(),
            desired: BTreeMap::from([("source".into(), Desired::Value(Value::Text("x".into())))]),
            managed: managed.clone(),
        };
        let baselines = BTreeMap::from([(key.clone(), absent)]);
        let result = plan(&baselines, &[edit]);
        assert!(
            matches!(&result.operations[0].change, Change::Create(fields) if fields.len() == 1)
        );
        assert_eq!(result.operations[0].inverse, Change::Delete);
        let pending = Edit::Converge {
            key,
            desired: BTreeMap::from([("source".into(), Desired::Pending("cloud.address".into()))]),
            managed,
        };
        let result = plan(&baselines, &[pending]);
        assert!(result.has_pending());
        assert_eq!(result.operations, vec![]);
    }

    #[test]
    fn a_delete_keeps_the_fields_for_its_inverse() {
        let (key, rule) = rule(Some("when HTTP_REQUEST {}"));
        let result = plan(
            &BTreeMap::from([(key.clone(), rule)]),
            &[Edit::Delete { key }],
        );
        assert_eq!(result.operations[0].change, Change::Delete);
        assert!(
            matches!(&result.operations[0].inverse, Change::Create(fields) if fields.contains_key("source"))
        );
    }

    #[test]
    fn a_delete_restores_an_opaque_word_and_declares_other_opaque_text_irreversible() {
        let (key, mut rule) = rule(Some("when HTTP_REQUEST {}"));
        rule.fields
            .insert("allowNat".into(), FieldState::Opaque("yes".into()));
        let words = plan(
            &BTreeMap::from([(key.clone(), rule.clone())]),
            &[Edit::Delete { key: key.clone() }],
        );
        assert!(
            matches!(&words.operations[0].inverse, Change::Create(fields) if fields.get("allowNat") == Some(&Value::Text("yes".into())))
        );
        rule.fields.insert(
            "fqdn".into(),
            FieldState::Opaque("{ autopopulate disabled }".into()),
        );
        // Other opaque text cannot be given back: the delete goes on, and
        // the plan declares that it has no inverse.
        let nested = plan(
            &BTreeMap::from([(key.clone(), rule)]),
            &[Edit::Delete { key }],
        );
        assert_eq!(nested.blockers, vec![]);
        assert_eq!(nested.operations[0].inverse, Change::Irreversible);
        assert_eq!(nested.irreversible[0].code, "bigip.preview.irreversible");
        assert!(nested.irreversible[0].message.contains("fqdn"));
    }

    #[test]
    fn each_step_without_an_inverse_is_declared() {
        let (key, monitor) = monitor(FieldState::Opaque("<encrypted>".into()));
        let baselines = BTreeMap::from([(key.clone(), monitor)]);
        for edits in [
            vec![secret(&key, "probe-v2", None)],
            vec![Edit::Delete { key: key.clone() }],
        ] {
            let plan = plan(&baselines, &edits);
            let undeclared = plan
                .operations
                .iter()
                .filter(|op| op.inverse == Change::Irreversible)
                .count();
            assert_eq!(undeclared, plan.irreversible.len());
        }
    }

    #[test]
    fn an_opaque_field_refuses_an_edit() {
        let (key, mut rule) = rule(None);
        rule.fields
            .insert("source".into(), FieldState::Opaque("?".into()));
        let result = plan(
            &BTreeMap::from([(key.clone(), rule)]),
            &[Edit::Set {
                key,
                path: FieldPath::new(["source"]),
                value: Value::Text("x".into()),
            }],
        );
        assert_eq!(result.blockers[0].code, "bigip.preview.opaque");
    }
}

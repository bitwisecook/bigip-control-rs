// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Pure planning for one authority. The planner gives semantic operations,
//! such as "set the ratio of this member". It never gives REST or tmsh: the
//! codec of each driver encodes an operation.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, ObjectRef, Observation, Origin, Presence, UnreadReason, Value};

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
    /// Delete an object.
    Delete {
        /// The object.
        key: ObjectRef,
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
}

impl Edit {
    /// The object of the edit.
    #[must_use]
    pub fn key(&self) -> &ObjectRef {
        match self {
            Self::Set { key, .. }
            | Self::Pending { key, .. }
            | Self::Clear { key, .. }
            | Self::Add { key, .. }
            | Self::Delete { key }
            | Self::Converge { key, .. } => key,
        }
    }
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
        let mut key = &self.target;
        while let Some(parent) = key.parent.as_deref() {
            key = parent;
        }
        key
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
    let mut planner = Planner {
        baselines,
        plan: Plan::default(),
    };
    for edit in edits {
        planner.edit(edit);
    }
    planner.plan
}

struct Planner<'a> {
    baselines: &'a BTreeMap<ObjectRef, Observation>,
    plan: Plan,
}

/// One field edit, after `converge` was expanded.
enum FieldEdit<'e> {
    Set(&'e Value),
    Null,
    Clear,
    Pending(&'e str),
}

impl Planner<'_> {
    fn edit(&mut self, edit: &Edit) {
        let key = edit.key();
        let Some(baseline) = self.baselines.get(key) else {
            self.plan.requirements.push(Requirement::Read(key.clone()));
            return;
        };
        match edit {
            Edit::Set { path, value, .. } => self.field(baseline, path, &FieldEdit::Set(value)),
            Edit::Pending { path, source, .. } => {
                self.field(baseline, path, &FieldEdit::Pending(source));
            }
            Edit::Clear { path, .. } => self.field(baseline, path, &FieldEdit::Clear),
            Edit::Add { fields, .. } => self.add(baseline, fields),
            Edit::Delete { .. } => self.delete(baseline),
            Edit::Converge {
                desired, managed, ..
            } => self.converge(baseline, desired, managed),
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
        match path.0.as_slice() {
            [field] => Some((baseline, field.clone())),
            [parts, part, field] if parts.as_ref() == "members" => match baseline.parts.get(part) {
                Some(member) => Some((member, field.clone())),
                None if baseline.provenance.complete => {
                    self.plan.blockers.push(blocker(
                        Class::NotFound,
                        "bigip.preview.absent",
                        format!("{key} has no member {part}"),
                        key,
                    ));
                    None
                }
                None => {
                    self.plan.blockers.push(blocker(
                        Class::Stale,
                        "bigip.preview.incomplete-baseline",
                        format!("the read of {key} did not cover member {part}"),
                        key,
                    ));
                    None
                }
            },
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

    fn field(&mut self, baseline: &Observation, path: &FieldPath, edit: &FieldEdit<'_>) {
        if !self.present(baseline) {
            return;
        }
        let key = &baseline.key;
        let Some((object, field)) = self.target(baseline, path) else {
            return;
        };
        let (proposed, change) = match edit {
            FieldEdit::Pending(source) => {
                self.pending(baseline, path, source);
                return;
            }
            FieldEdit::Set(value) => (
                Proposed::Value((*value).clone()),
                Change::Set((*value).clone()),
            ),
            FieldEdit::Null => (Proposed::Null, Change::Null),
            FieldEdit::Clear => (Proposed::Default, Change::Clear),
        };
        let before = object.field(&field);
        match &before {
            FieldState::Unread(_) => {
                self.plan.blockers.push(blocker(
                    Class::Stale,
                    "bigip.preview.incomplete-baseline",
                    format!("{key} {path} was not read"),
                    key,
                ));
                return;
            }
            FieldState::Opaque(_) => {
                self.plan.blockers.push(blocker(
                    Class::Unsupported,
                    "bigip.preview.opaque",
                    format!("{key} {path} has a value that the catalogue does not understand"),
                    key,
                ));
                return;
            }
            _ => {}
        }
        let same = match &change {
            Change::Set(value) => before.value() == Some(value),
            Change::Null => before == FieldState::ExplicitNull,
            _ => matches!(
                before,
                FieldState::Unset
                    | FieldState::Known {
                        origin: Origin::Default { .. },
                        ..
                    }
            ),
        };
        if !same {
            self.plan.operations.push(Operation {
                target: object.key.clone(),
                field: Some(field),
                change,
                inverse: restore(&before),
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

    fn add(&mut self, baseline: &Observation, fields: &BTreeMap<Box<str>, Value>) {
        let key = &baseline.key;
        match baseline.presence {
            Presence::Absent => {
                self.plan.operations.push(Operation {
                    target: key.clone(),
                    field: None,
                    change: Change::Create(fields.clone()),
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
            Presence::Unknown(_) => self.plan.blockers.push(blocker(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                format!("the read did not prove that {key} is absent"),
                key,
            )),
        }
    }

    fn delete(&mut self, baseline: &Observation) {
        let key = &baseline.key;
        match baseline.presence {
            Presence::Present => {
                let Some(fields) = self.restorable(baseline) else {
                    return;
                };
                self.plan.operations.push(Operation {
                    target: key.clone(),
                    field: None,
                    change: Change::Delete,
                    inverse: Change::Create(fields),
                });
                self.object_difference(baseline, Proposed::Absent, true);
            }
            Presence::Absent => self.object_difference(baseline, Proposed::Absent, false),
            Presence::Unknown(_) => self.plan.blockers.push(blocker(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                format!("the read did not prove that {key} is present"),
                key,
            )),
        }
    }

    /// The explicit fields of an object, if a create can restore it.
    fn restorable(&mut self, baseline: &Observation) -> Option<BTreeMap<Box<str>, Value>> {
        let key = &baseline.key;
        let refuse = |planner: &mut Self, why: String| {
            planner.plan.blockers.push(blocker(
                Class::Unsupported,
                "bigip.preview.inverse",
                why,
                key,
            ));
            None
        };
        if !baseline.parts.is_empty() {
            return refuse(
                self,
                format!("{key} has parts that a delete cannot restore yet"),
            );
        }
        let mut fields = BTreeMap::new();
        for (name, state) in &baseline.fields {
            match state {
                FieldState::Known {
                    value,
                    origin: Origin::Explicit,
                } => {
                    fields.insert(name.clone(), value.clone());
                }
                // A field that the catalogue does not describe keeps the
                // native name and the text of the source that read it. One
                // word goes back as it was, through the same route.
                FieldState::Opaque(text) if is_word(text) => {
                    fields.insert(name.clone(), Value::Text(text.clone()));
                }
                FieldState::Unread(_) | FieldState::Opaque(_) => {
                    return refuse(
                        self,
                        format!("{key} {name} cannot be restored after a delete"),
                    );
                }
                _ => {}
            }
        }
        Some(fields)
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

fn blocker(class: Class, code: &str, message: String, key: &ObjectRef) -> Problem {
    Problem::new(class, code, message).target(key.to_string())
}

#[cfg(test)]
mod tests {
    use bigip_object::Provenance;

    use super::*;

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
    fn a_delete_restores_an_opaque_word_and_refuses_other_opaque_text() {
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
        let nested = plan(
            &BTreeMap::from([(key.clone(), rule)]),
            &[Edit::Delete { key }],
        );
        assert_eq!(nested.blockers[0].code, "bigip.preview.inverse");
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

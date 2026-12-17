// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Pure planning for one authority. The planner gives semantic operations,
//! such as "set the ratio of this member". It never gives REST or tmsh: the
//! codec of each driver encodes an operation.

use std::collections::BTreeMap;
use std::fmt;

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, ObjectRef, Observation, Presence, Value};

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
}

/// How a difference relates to the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classification {
    /// The edit changes a managed field.
    ManagedChange,
    /// The field already has the value.
    NoChange,
}

/// One difference of a preview: the portable form, with no endpoint, command
/// or credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The object.
    pub key: ObjectRef,
    /// The path.
    pub path: FieldPath,
    /// The state before.
    pub before: FieldState,
    /// The value that the edit asks for.
    pub desired: Value,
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
    /// The field.
    pub field: Box<str>,
    /// The new value.
    pub value: Value,
    /// The value that restores the baseline.
    pub inverse: Value,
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

/// Plans the edits against the baselines. No I/O.
#[must_use]
pub fn plan(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Plan {
    let mut result = Plan::default();
    for edit in edits {
        let Edit::Set { key, path, value } = edit;
        let Some(baseline) = baselines.get(key) else {
            result.requirements.push(Requirement::Read(key.clone()));
            continue;
        };
        if baseline.presence != Presence::Present {
            result.blockers.push(blocker(
                Class::NotFound,
                "bigip.preview.absent",
                format!("{key} is not present"),
                key,
            ));
            continue;
        }
        let (object, field) = match path.0.as_slice() {
            [field] => (baseline, field.clone()),
            [parts, part, field] if parts.as_ref() == "members" => match baseline.parts.get(part) {
                Some(member) => (member, field.clone()),
                None if baseline.provenance.complete => {
                    result.blockers.push(blocker(
                        Class::NotFound,
                        "bigip.preview.absent",
                        format!("{key} has no member {part}"),
                        key,
                    ));
                    continue;
                }
                None => {
                    result.blockers.push(blocker(
                        Class::Stale,
                        "bigip.preview.incomplete-baseline",
                        format!("the read of {key} did not cover member {part}"),
                        key,
                    ));
                    continue;
                }
            },
            _ => {
                result.blockers.push(blocker(
                    Class::Invalid,
                    "bigip.preview.path",
                    format!("{path} is not a field of {}", key.kind.path()),
                    key,
                ));
                continue;
            }
        };
        let before = object.field(&field);
        if !before.is_read() {
            result.blockers.push(blocker(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                format!("{key} {path} was not read"),
                key,
            ));
            continue;
        }
        let classification = if before.value() == Some(value) {
            Classification::NoChange
        } else {
            Classification::ManagedChange
        };
        if classification == Classification::ManagedChange {
            result.operations.push(Operation {
                target: object.key.clone(),
                field: field.clone(),
                value: value.clone(),
                inverse: before.value().cloned().unwrap_or(Value::Integer(1)),
            });
        }
        result.differences.push(Difference {
            key: key.clone(),
            path: path.clone(),
            before,
            desired: value.clone(),
            classification,
            baseline: baseline.provenance.revision,
        });
    }
    result
}

fn blocker(class: Class, code: &str, message: String, key: &ObjectRef) -> Problem {
    Problem::new(class, code, message).target(key.to_string())
}

#[cfg(test)]
mod tests {
    use bigip_object::Provenance;

    use super::*;

    fn pool(complete: bool, ratio: FieldState) -> (ObjectRef, Observation) {
        let key = ObjectRef::new("ltm/pool", "/P/checkout");
        let provenance = Provenance {
            source: "rest".into(),
            revision: Some(7),
            complete,
        };
        let mut pool = Observation::present("east-a", key.clone(), provenance.clone());
        let member_key = key.clone().part("ltm/pool/members", "/P/web1:8443");
        let mut member = Observation::present("east-a", member_key, provenance);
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
        assert_eq!(plan.operations[0].inverse, Value::Integer(2));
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
        let (key, unread) = pool(
            true,
            FieldState::Unread(bigip_object::UnreadReason::Truncated),
        );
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
}

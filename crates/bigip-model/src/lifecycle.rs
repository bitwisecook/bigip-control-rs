// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Guardrails shared by estate apply, compensation and retirement.

mod fence;

pub use fence::{CooperativeFence, FenceError, QueueReceipt};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The sort of object that a change or an observation is about.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A health monitor.
    Monitor,
    /// An LTM pool.
    Pool,
    /// An iRule.
    Rule,
    /// A virtual server.
    Virtual,
    /// A profile of any type.
    Profile,
    /// A firewall policy.
    FirewallPolicy,
    /// A web application firewall policy.
    WafPolicy,
    /// A virtual server as a DNS server object lists it.
    DnsServerVirtual,
    /// A DNS pool.
    DnsPool,
    /// A wide IP.
    WideIp,
}

/// A native object ID within one configuration authority, distinct from a device ID.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ObjectId {
    /// The configuration authority that holds the object.
    pub authority: String,
    /// The partition that the object is in.
    pub partition: String,
    /// The sort of object.
    pub kind: Kind,
    /// The full path, for example `/Common/checkout`.
    pub name: String,
}

impl ObjectId {
    /// Whether the name is a full path inside this ID's own partition.
    #[must_use]
    pub fn qualified_in_partition(&self) -> bool {
        self.name
            .strip_prefix('/')
            .and_then(|path| path.split_once('/'))
            .is_some_and(|(partition, name)| {
                partition == self.partition
                    && name
                        .split('/')
                        .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
            })
    }
}

/// What one read established about an object.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Observation {
    /// Absence independently verified by the authority's supported mechanism.
    Absent,
    /// Absence with an authoritative lifecycle revision that advances on
    /// recreation and deletion. An inventory timestamp is only freshness.
    VersionedAbsent {
        /// The authority's revision at which the object was absent.
        revision: String,
    },
    /// The object exists.
    Present {
        /// The authority's revision of the object.
        revision: String,
        /// Who manages the object, when the authority says.
        owner: Option<String>,
        /// The fields that were asked for.
        value: Value,
        /// Whether `value` is enough to put the object back.
        restorable: bool,
    },
    /// The read did not settle whether the object exists.
    Unknown,
}

impl Observation {
    /// Whether the read proved that the object does not exist.
    #[must_use]
    pub fn is_absent(&self) -> bool {
        matches!(self, Self::Absent | Self::VersionedAbsent { .. })
    }

    /// Whether the object is present with exactly the desired fields.
    #[must_use]
    pub fn matches(&self, desired: &Value) -> bool {
        matches!(self, Self::Present { value, .. } if value == desired)
    }

    /// Whether the object is present and `owner` manages it.
    #[must_use]
    pub fn owned_by(&self, owner: &str) -> bool {
        matches!(self, Self::Present { owner: Some(actual), .. } if actual == owner)
    }

    /// Whether a change can be checked against this observation.
    #[must_use]
    pub fn usable(&self) -> bool {
        match self {
            Self::Present { revision, .. } | Self::VersionedAbsent { revision } => {
                !revision.trim().is_empty()
            }
            Self::Absent => true,
            Self::Unknown => false,
        }
    }

    /// Whether `owner` could undo a change made from this observation.
    #[must_use]
    pub fn reversible(&self, owner: &str) -> bool {
        self.usable()
            && match self {
                Self::Absent | Self::VersionedAbsent { .. } => true,
                Self::Present { restorable, .. } => *restorable && self.owned_by(owner),
                Self::Unknown => false,
            }
    }

    /// Whether two reads agree on the fields and the owner. Revisions can differ.
    #[must_use]
    pub fn same_object(&self, other: &Self) -> bool {
        match (self, other) {
            (left, right) if left.is_absent() && right.is_absent() => true,
            (
                Self::Present { value, owner, .. },
                Self::Present {
                    value: other_value,
                    owner: other_owner,
                    ..
                },
            ) => value == other_value && owner == other_owner,
            _ => false,
        }
    }
}

/// A checked write carries the exact observation on which the operation depends.
#[derive(Clone, Copy, Debug)]
pub struct CheckedChange<'a> {
    /// The object to change.
    pub object: &'a ObjectId,
    /// What the object must still look like when the change runs.
    pub expected: &'a Observation,
    /// Who makes the change.
    pub owner: &'a str,
    /// The change itself.
    pub change: Change<'a>,
}

/// One operation on the managed fields of an object. A driver can turn an
/// update into several field or link operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectMutation<T> {
    /// Create the object with these fields.
    Create(T),
    /// Change an existing object to these fields.
    Update(T),
    /// Remove the object.
    Delete,
}

/// An operation and the one that undoes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObjectTransition<T> {
    /// The operation that the plan asks for.
    pub forward: ObjectMutation<T>,
    /// The operation that puts the original fields back.
    pub inverse: ObjectMutation<T>,
}

impl CheckedChange<'_> {
    /// Resolve the forward operation and its inverse from the observed state.
    /// The adapter must still qualify both operations and the before-image.
    /// Unknown state and deletion of an absent object yield no transition.
    #[must_use]
    pub fn operations(&self) -> Option<ObjectTransition<&Value>> {
        use ObjectMutation::{Create, Delete, Update};

        let current = match self.expected {
            Observation::Present { value, .. } => Some(value),
            Observation::Absent | Observation::VersionedAbsent { .. } => None,
            Observation::Unknown => return None,
        };
        let desired = match self.change {
            Change::Ensure(value) | Change::Restore(Observation::Present { value, .. }) => {
                Some(value)
            }
            Change::Restore(Observation::Unknown) => return None,
            Change::Restore(_) | Change::Delete => None,
        };
        let (forward, inverse) = match (current, desired) {
            (None, Some(after)) => (Create(after), Delete),
            (Some(before), None) => (Delete, Create(before)),
            (Some(before), Some(after)) => (Update(after), Update(before)),
            (None, None) => return None,
        };
        Some(ObjectTransition { forward, inverse })
    }
}

/// What a checked write should achieve.
#[derive(Clone, Copy, Debug)]
pub enum Change<'a> {
    /// Create the object, or change it, so that it has these fields.
    Ensure(&'a Value),
    /// Put the object back as it was observed.
    Restore(&'a Observation),
    /// Remove the object.
    Delete,
}

/// How a write ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WriteResult {
    /// The change is in place.
    Applied,
    /// The change did not happen, with the reason.
    Refused(String),
    /// The change may have happened. Read the object before another write.
    Uncertain(String),
}

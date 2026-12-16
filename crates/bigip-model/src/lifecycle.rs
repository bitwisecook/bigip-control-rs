// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Observations and checked changes, to apply, undo and retire objects.

mod fence;

pub use fence::{CooperativeFence, FenceError, QueueReceipt};

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The sort of object in a change or an observation.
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

impl Kind {
    /// Returns the name that manifests and all language bindings use.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monitor => "monitor",
            Self::Pool => "pool",
            Self::Rule => "rule",
            Self::Virtual => "virtual",
            Self::Profile => "profile",
            Self::FirewallPolicy => "firewall_policy",
            Self::WafPolicy => "waf_policy",
            Self::DnsServerVirtual => "dns_server_virtual",
            Self::DnsPool => "dns_pool",
            Self::WideIp => "wide_ip",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The ID of an object in one configuration authority. It does not identify a
/// device.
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
    /// Returns true if the name is a full path in the partition of this ID.
    #[must_use]
    pub fn is_qualified(&self) -> bool {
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

impl fmt::Display for ObjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} {} on {}",
            self.kind, self.name, self.authority
        )
    }
}

/// The result of one read of an object.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Observation {
    /// The object does not exist, and the authority proved that fact.
    Absent,
    /// The object does not exist, and the authority gave a revision for that
    /// fact.
    ///
    /// The revision must advance when the object is created and when it is
    /// deleted. The time of an inventory is not such a revision.
    VersionedAbsent {
        /// The authority's revision at which the object was absent.
        revision: String,
    },
    /// The object exists.
    Present {
        /// The authority's revision of the object.
        revision: String,
        /// The manager of the object, when the authority gives one.
        owner: Option<String>,
        /// The fields that the caller asked for.
        value: Value,
        /// True if `value` is sufficient to put the object back.
        restorable: bool,
    },
    /// The read did not show if the object exists.
    Unknown,
}

impl Observation {
    /// Returns true if the read proved that the object does not exist.
    #[must_use]
    pub fn is_absent(&self) -> bool {
        matches!(self, Self::Absent | Self::VersionedAbsent { .. })
    }

    /// Returns true if the object is present and `owner` manages it.
    #[must_use]
    pub fn is_owned_by(&self, owner: &str) -> bool {
        matches!(self, Self::Present { owner: Some(actual), .. } if actual == owner)
    }

    /// Returns true if a change can depend on this observation.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        match self {
            Self::Present { revision, .. } | Self::VersionedAbsent { revision } => {
                !revision.trim().is_empty()
            }
            Self::Absent => true,
            Self::Unknown => false,
        }
    }

    /// Returns true if `owner` can undo a change that starts from this
    /// observation.
    #[must_use]
    pub fn is_reversible_by(&self, owner: &str) -> bool {
        self.is_usable()
            && match self {
                Self::Absent | Self::VersionedAbsent { .. } => true,
                Self::Present { restorable, .. } => *restorable && self.is_owned_by(owner),
                Self::Unknown => false,
            }
    }

    /// Returns true if two reads agree on the fields and the owner. Revisions
    /// can differ.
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

/// A change, with the exact observation on which it depends.
#[derive(Clone, Copy, Debug)]
pub struct CheckedChange<'a> {
    /// The object to change.
    pub object: &'a ObjectId,
    /// The state that the object must still have when the change runs.
    pub expected: &'a Observation,
    /// The manager that makes the change.
    pub owner: &'a str,
    /// The change itself.
    pub change: Change<'a>,
}

/// One operation on the managed fields of an object. A driver can divide an
/// update into field or link operations.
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
    /// Returns the operation and its inverse, from the observed state.
    ///
    /// Returns `None` if the state is unknown, or if the change deletes an
    /// absent object. The driver must still qualify the two operations and the
    /// original fields.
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

/// The result that a checked write must give.
#[derive(Clone, Copy, Debug)]
pub enum Change<'a> {
    /// Create the object, or change it, so that it has these fields.
    Ensure(&'a Value),
    /// Put the object back as it was observed.
    Restore(&'a Observation),
    /// Remove the object.
    Delete,
}

/// The result of a write.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WriteResult {
    /// The change is in place.
    Applied,
    /// The change is not in place. The text gives the reason.
    Refused(String),
    /// The change is possibly in place. Read the object before another write.
    Uncertain(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_has_the_same_name_as_text_and_in_json() {
        for kind in [
            Kind::Monitor,
            Kind::Pool,
            Kind::Rule,
            Kind::Virtual,
            Kind::Profile,
            Kind::FirewallPolicy,
            Kind::WafPolicy,
            Kind::DnsServerVirtual,
            Kind::DnsPool,
            Kind::WideIp,
        ] {
            assert_eq!(serde_json::json!(kind), kind.as_str());
        }
    }
}

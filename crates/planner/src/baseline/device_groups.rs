// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Creates, changes or removes one device group of a trust domain.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{Kind, ObjectRef};
use serde::{Deserialize, Serialize};

use super::network_objects::{differ, full_path};
use super::step::{DeviceStep, Review, incomplete};

/// The journal kind of the device groups of a device.
pub const KIND: &str = "cm/device-group/step";
/// The route of one device-group command.
pub const ROUTE: &str = "route:tmsh-device-group:1";

/// The kind of a device group. A group keeps its kind.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroupKind {
    /// A group that synchronises configuration only.
    SyncOnly,
    /// A group that synchronises configuration and can move traffic groups.
    SyncFailover,
}

impl GroupKind {
    /// The native word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SyncOnly => "sync-only",
            Self::SyncFailover => "sync-failover",
        }
    }
}

/// The desired state of one device group. An omitted setting is not managed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnsureGroup {
    /// The full path of the group.
    pub name: String,
    /// The kind of the group.
    pub kind: GroupKind,
    /// The complete set of members, as full device names.
    pub members: BTreeSet<String>,
    /// Whether a change goes to the other members without a command.
    pub auto_sync: Option<bool>,
    /// Whether each sync sends the whole configuration.
    pub full_load_on_sync: Option<bool>,
    /// Whether members use the network for failover. Only a sync-failover
    /// group has this setting.
    pub network_failover: Option<bool>,
}

/// One change of a device group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum GroupStep {
    /// Creates the group, or changes the settings and members that differ.
    Ensure(EnsureGroup),
    /// Deletes a group that has no members.
    Remove {
        /// The full path of the group.
        name: String,
    },
}

/// The device's record of one group. A missing value is unknown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// The kind.
    pub kind: Option<GroupKind>,
    /// The members.
    pub members: BTreeSet<String>,
    /// The automatic sync setting.
    pub auto_sync: Option<bool>,
    /// The full load setting.
    pub full_load_on_sync: Option<bool>,
    /// The network failover setting.
    pub network_failover: Option<bool>,
    /// Whether the system manages the group.
    pub system: bool,
    /// Whether an application service owns the group.
    pub owned: Option<bool>,
}

/// The observed device groups and the devices that can join one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    /// The name of this device.
    pub local: String,
    /// The members of the trust domain.
    pub trusted: BTreeSet<String>,
    /// Each device group.
    pub groups: BTreeMap<String, Group>,
}

/// The key of the device groups. One key keeps two group changes of a device
/// apart, because a device can be in one sync-failover group only.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(Kind::new(KIND), "/device")
}

/// Whether the system creates and fills a group with this name.
#[must_use]
pub fn reserved(name: &str) -> bool {
    name.strip_prefix("/Common/").is_some_and(|name| {
        matches!(name, "device_trust_group" | "gtm" | "dos-global-dg")
            || name.starts_with("datasync-")
    })
}

fn conflict(message: String) -> Problem {
    Problem::new(Class::Conflict, "bigip.preview.exists", message)
}

fn list<'a>(names: impl IntoIterator<Item = &'a String>) -> String {
    let names: Vec<_> = names.into_iter().map(String::as_str).collect();
    names.join(", ")
}

/// Refuses a change of a group that the operator does not own.
fn writable(name: &str, group: &Group) -> Result<(), Problem> {
    let other = |owner: &str| {
        Err(Problem::new(
            Class::Conflict,
            "bigip.ownership.other",
            format!("{name} belongs to {owner}"),
        ))
    };
    match (group.system, group.owned) {
        (true, _) => other("the system"),
        (false, Some(true)) => other("an application service"),
        (false, Some(false)) => Ok(()),
        (false, None) => Err(incomplete(
            "the device did not report the owner of the group",
        )),
    }
}

impl EnsureGroup {
    /// The settings whose observed value differs, by native name.
    ///
    /// # Errors
    /// The device did not report a managed setting.
    pub fn differences(&self, group: &Group) -> Result<Vec<&'static str>, Problem> {
        let mut out = Vec::new();
        differ(
            &mut out,
            "devices",
            Some(&self.members),
            Some(&group.members),
        )?;
        for (field, wanted, now) in [
            ("auto-sync", &self.auto_sync, &group.auto_sync),
            (
                "full-load-on-sync",
                &self.full_load_on_sync,
                &group.full_load_on_sync,
            ),
            (
                "network-failover",
                &self.network_failover,
                &group.network_failover,
            ),
        ] {
            differ(&mut out, field, wanted.as_ref(), now.as_ref())?;
        }
        Ok(out)
    }

    fn effect(&self, before: Option<&Group>) -> String {
        let verb = if before.is_some() {
            "changing"
        } else {
            "creating"
        };
        let mut affected = self.members.clone();
        let mut leaving = BTreeSet::new();
        if let Some(group) = before {
            affected.extend(group.members.iter().cloned());
            leaving = group.members.difference(&self.members).cloned().collect();
        }
        let split = if leaving.is_empty() || self.kind == GroupKind::SyncOnly {
            String::new()
        } else {
            format!(
                "; {} stops failing over with the group and can become active for the same addresses",
                list(&leaving)
            )
        };
        format!(
            "{verb} the {} device group {} affects {}: the trust group carries the change to every trusted device, and a later sync can replace the configuration of a member{split}; the step does not sync or save the configuration",
            self.kind.as_str(),
            self.name,
            if affected.is_empty() {
                "no member".into()
            } else {
                list(&affected)
            },
        )
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        let before = state.groups.get(&self.name);
        if let Some(group) = before {
            match group.kind {
                Some(kind) if kind == self.kind => {}
                Some(kind) => {
                    return Err(Problem::new(
                        Class::Unsupported,
                        "bigip.preview.opaque",
                        format!(
                            "{} is a {} group; this step does not replace the group",
                            self.name,
                            kind.as_str()
                        ),
                    ));
                }
                None => {
                    return Err(incomplete(
                        "the device did not report the kind of the group",
                    ));
                }
            }
            if self.differences(group)?.is_empty() {
                return Ok(Review::Satisfied);
            }
            writable(&self.name, group)?;
        }
        let strangers: Vec<_> = self.members.difference(&state.trusted).collect();
        if !strangers.is_empty() {
            return Err(conflict(format!(
                "{} is not in the trust domain of {}",
                list(strangers),
                state.local
            )));
        }
        if self.kind == GroupKind::SyncFailover {
            for (name, group) in &state.groups {
                if *name == self.name || group.system {
                    continue;
                }
                let shared: Vec<_> = self.members.intersection(&group.members).collect();
                match group.kind {
                    Some(GroupKind::SyncOnly) => {}
                    _ if shared.is_empty() => {}
                    Some(GroupKind::SyncFailover) => {
                        return Err(conflict(format!(
                            "{} is in the sync-failover group {name}, and a device can be in one only",
                            list(shared)
                        )));
                    }
                    None => {
                        return Err(incomplete(format!(
                            "the device did not report the kind of {name}"
                        )));
                    }
                }
            }
        }
        Ok(Review::Change(self.effect(before)))
    }
}

impl DeviceStep for GroupStep {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        key()
    }

    fn validate(&self) -> Result<(), Problem> {
        let invalid =
            |message: &str| Err(Problem::new(Class::Invalid, "bigip.preview.path", message));
        let (Self::Ensure(EnsureGroup { name, .. }) | Self::Remove { name }) = self;
        if !full_path(name) || reserved(name) {
            return invalid("a device group needs a full path that the system does not reserve");
        }
        if let Self::Ensure(group) = self {
            if !group.members.iter().all(|name| full_path(name)) {
                return invalid("a device group needs the full path of each member");
            }
            if group.kind == GroupKind::SyncOnly && group.network_failover.is_some() {
                return invalid("only a sync-failover group has a network failover setting");
            }
        }
        Ok(())
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        let name = match self {
            Self::Ensure(group) => return group.review(state),
            Self::Remove { name } => name,
        };
        let Some(group) = state.groups.get(name) else {
            return Ok(Review::Satisfied);
        };
        writable(name, group)?;
        if !group.members.is_empty() {
            return Err(conflict(format!(
                "{name} still has the members {}; remove them first",
                list(&group.members)
            )));
        }
        Ok(Review::Change(format!(
            "removing the empty device group {name} affects {}: the trust group carries the change to every trusted device; the step does not save the configuration",
            list(&state.trusted)
        )))
    }
}

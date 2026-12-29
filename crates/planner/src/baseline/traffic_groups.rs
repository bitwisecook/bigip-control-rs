// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Creates, changes or removes one floating traffic group, with the order in
//! which the devices take it.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{Kind, ObjectRef};
use serde::{Deserialize, Serialize};

use super::network_objects::{differ, full_path};
use super::step::{DeviceStep, Review, incomplete};

/// The journal kind of the traffic groups of a device.
pub const KIND: &str = "cm/traffic-group/step";
/// The route of one traffic-group command.
pub const ROUTE: &str = "route:tmsh-traffic-group:1";

/// The group that stays on its device.
const LOCAL_ONLY: &str = "/Common/traffic-group-local-only";
/// The group that the device makes.
const FIRST: &str = "/Common/traffic-group-1";

/// How the devices choose the next one for a traffic group.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Method {
    /// The HA order, then the load of each device.
    HaOrder,
    /// The score of the HA group of each device.
    HaScore,
}

/// The desired state of one traffic group. An omitted setting is not managed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnsureTrafficGroup {
    /// The full path of the group.
    pub name: String,
    /// The devices in the order in which they take the group, as full names.
    /// An empty list has no preferred device.
    pub ha_order: Option<Vec<String>>,
    /// Whether the group goes back to the first device of the order when that
    /// device is available again.
    pub auto_failback: Option<bool>,
    /// The seconds before the group goes back, at most 300.
    pub auto_failback_time: Option<u16>,
    /// The load of this group, from 1 to 1000, compared with the other groups.
    pub ha_load_factor: Option<u16>,
}

/// One change of the traffic groups.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum TrafficGroupStep {
    /// Creates the group, or changes the settings that differ.
    Ensure(EnsureTrafficGroup),
    /// Deletes a group. The device refuses this while an object uses it.
    Remove {
        /// The full path of the group.
        name: String,
    },
}

/// The device's record of one traffic group. A missing value is unknown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrafficGroup {
    /// The devices in order.
    pub ha_order: Option<Vec<String>>,
    /// The method that chooses the next device.
    pub method: Option<Method>,
    /// Whether the group goes back to the first device.
    pub auto_failback: Option<bool>,
    /// The seconds before the group goes back.
    pub auto_failback_time: Option<u16>,
    /// The load of the group.
    pub ha_load_factor: Option<u16>,
    /// Whether an application service owns the group.
    pub owned: Option<bool>,
}

/// The observed traffic groups, and the devices that can take one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    /// The name of this device.
    pub local: String,
    /// The members of the sync-failover group of this device.
    pub members: BTreeSet<String>,
    /// Each floating traffic group.
    pub groups: BTreeMap<String, TrafficGroup>,
}

/// The key of the traffic groups. One key keeps two changes of a device apart,
/// because the load of one group changes the next device of another.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(Kind::new(KIND), "/device")
}

fn conflict(message: String) -> Problem {
    Problem::new(Class::Conflict, "bigip.preview.exists", message)
}

fn list<'a>(names: impl IntoIterator<Item = &'a String>) -> String {
    let names: Vec<_> = names.into_iter().map(String::as_str).collect();
    names.join(", ")
}

/// Refuses a change of a group that the operator does not own.
fn writable(name: &str, group: &TrafficGroup) -> Result<(), Problem> {
    match group.owned {
        Some(false) => Ok(()),
        Some(true) => Err(Problem::new(
            Class::Conflict,
            "bigip.ownership.other",
            format!("{name} belongs to an application service"),
        )),
        None => Err(incomplete(
            "the device did not report the owner of the traffic group",
        )),
    }
}

impl EnsureTrafficGroup {
    /// The settings whose observed value differs, by native name.
    ///
    /// # Errors
    /// The device did not report a managed setting.
    pub fn differences(&self, group: &TrafficGroup) -> Result<Vec<&'static str>, Problem> {
        let mut out = Vec::new();
        differ(
            &mut out,
            "ha-order",
            self.ha_order.as_ref(),
            group.ha_order.as_ref(),
        )?;
        differ(
            &mut out,
            "auto-failback-enabled",
            self.auto_failback.as_ref(),
            group.auto_failback.as_ref(),
        )?;
        differ(
            &mut out,
            "auto-failback-time",
            self.auto_failback_time.as_ref(),
            group.auto_failback_time.as_ref(),
        )?;
        differ(
            &mut out,
            "ha-load-factor",
            self.ha_load_factor.as_ref(),
            group.ha_load_factor.as_ref(),
        )?;
        Ok(out)
    }

    fn validate(&self) -> Result<(), &'static str> {
        let order = self.ha_order.as_deref().unwrap_or_default();
        let unique: BTreeSet<_> = order.iter().collect();
        if unique.len() != order.len() || !order.iter().all(|name| full_path(name)) {
            return Err("an HA order needs the full path of each device, one time");
        }
        if self.auto_failback_time.is_some_and(|time| time > 300) {
            return Err("the time of the automatic failback is 0 to 300 seconds");
        }
        if self
            .ha_load_factor
            .is_some_and(|load| !(1..=1000).contains(&load))
        {
            return Err("the HA load factor is 1 to 1000");
        }
        Ok(())
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        let name = &self.name;
        let before = state.groups.get(name);
        if let Some(group) = before {
            if self.differences(group)?.is_empty() {
                return Ok(Review::Satisfied);
            }
            writable(name, group)?;
        }
        if state.members.is_empty() {
            return Err(conflict(format!(
                "{} is in no sync-failover group, so no other device can take {name}",
                state.local
            )));
        }
        let order = self.ha_order.as_deref().unwrap_or_default();
        let strangers: Vec<_> = order
            .iter()
            .filter(|device| !state.members.contains(*device))
            .collect();
        if !strangers.is_empty() {
            return Err(conflict(format!(
                "{} is not in the sync-failover group of {}",
                list(strangers),
                state.local
            )));
        }
        match before.map(|group| group.method) {
            Some(None) if !order.is_empty() => {
                return Err(incomplete(
                    "the device did not report the failover method of the traffic group",
                ));
            }
            Some(Some(Method::HaScore)) if !order.is_empty() => {
                return Err(Problem::new(
                    Class::Unsupported,
                    "bigip.preview.opaque",
                    format!(
                        "{name} uses the score of an HA group, so an HA order has no effect; this step does not change the method"
                    ),
                ));
            }
            _ => {}
        }
        let failback = self
            .auto_failback
            .or_else(|| before.and_then(|group| group.auto_failback));
        let first = self
            .ha_order
            .as_ref()
            .or_else(|| before.and_then(|group| group.ha_order.as_ref()))
            .and_then(|order| order.first());
        if failback == Some(true) && first.is_none() {
            return Err(conflict(format!(
                "an automatic failback of {name} needs a first device in its HA order"
            )));
        }
        Ok(Review::Change(self.effect(state, before.is_some())))
    }

    fn effect(&self, state: &Observed, exists: bool) -> String {
        let verb = if exists { "changing" } else { "creating" };
        let order = match self.ha_order.as_deref() {
            None => String::new(),
            Some([]) => "; no device is preferred".into(),
            Some(order) => format!("; {} take it in this order", list(order)),
        };
        let moves = if exists {
            "it can move the group and its traffic to another device, now or at the next failover"
        } else {
            "the group has no address yet, and one device becomes active for it"
        };
        format!(
            "{verb} the traffic group {} affects {}{order}: {moves}; the step does not sync or save the configuration",
            self.name,
            list(&state.members),
        )
    }
}

impl DeviceStep for TrafficGroupStep {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        key()
    }

    fn validate(&self) -> Result<(), Problem> {
        let invalid =
            |message: &str| Err(Problem::new(Class::Invalid, "bigip.preview.path", message));
        let (Self::Ensure(EnsureTrafficGroup { name, .. }) | Self::Remove { name }) = self;
        if !full_path(name) || name == LOCAL_ONLY {
            return invalid("a traffic group needs the full path of a floating group");
        }
        match self {
            Self::Ensure(group) => group.validate().or_else(invalid),
            Self::Remove { .. } if name == FIRST => {
                invalid("the device makes traffic-group-1, so this step does not remove it")
            }
            Self::Remove { .. } => Ok(()),
        }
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
        let mut devices = state.members.clone();
        devices.insert(state.local.clone());
        Ok(Review::Change(format!(
            "removing the traffic group {name} affects {}: the device refuses it while an address or a folder uses the group; the step does not sync or save the configuration",
            list(&devices)
        )))
    }
}

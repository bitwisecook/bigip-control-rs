// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Moves a traffic group to a peer, or takes a device out of and back into
//! service for failover.

use std::collections::BTreeMap;

use bigip_call::{Class, Problem};
use bigip_object::{Kind, ObjectRef};
use serde::{Deserialize, Serialize};

use super::network_objects::full_path;
use super::step::{DeviceStep, Review, incomplete};

/// The journal kind of the failover state of a device.
pub const KIND: &str = "sys/failover/step";
/// The route of one failover command.
pub const ROUTE: &str = "route:tmsh-failover:1";

/// The failover mode of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Active for at least one traffic group.
    Active,
    /// Ready to become active.
    Standby,
    /// Held out of service by an operator.
    ForcedOffline,
}

/// One failover command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FailoverStep {
    /// Moves one traffic group from this device to a named standby peer.
    Standby {
        /// The full path of the traffic group.
        traffic_group: String,
        /// The full name of the device that becomes active.
        device: String,
    },
    /// Forces this device offline. The state remains after a restart.
    Offline,
    /// Releases this device from the forced offline state.
    Online,
}

/// The observed failover state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    /// The name of this device.
    pub local: String,
    /// The mode of this device. The value is `None` for a state that this
    /// step does not use, such as a start or a failed service.
    pub mode: Option<Mode>,
    /// The state of each device in each floating traffic group.
    pub traffic_groups: BTreeMap<String, BTreeMap<String, String>>,
}

/// The key of the failover state.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(Kind::new(KIND), "/device")
}

fn conflict(message: String) -> Problem {
    Problem::new(Class::Conflict, "bigip.preview.exists", message)
}

/// The only active device of a group whose other devices are all standby.
fn active(members: &BTreeMap<String, String>) -> Option<&str> {
    let mut found = None;
    for (name, state) in members {
        match state.as_str() {
            "active" if found.is_none() => found = Some(name.as_str()),
            "standby" => {}
            _ => return None,
        }
    }
    found
}

fn standby(state: &Observed, group: &str, device: &str) -> Result<Review, Problem> {
    let members = state
        .traffic_groups
        .get(group)
        .ok_or_else(|| incomplete(format!("the device did not report {group}")))?;
    let serving = active(members).ok_or_else(|| {
        incomplete(format!(
            "{group} needs one active device, with every other device on standby; the other devices get a new group only with a configuration sync"
        ))
    })?;
    if !members.contains_key(device) {
        return Err(conflict(format!("{device} is not a member of {group}")));
    }
    if serving == device {
        return Ok(Review::Satisfied);
    }
    if serving != state.local {
        return Err(conflict(format!(
            "{serving} is active for {group}; run the step on that device"
        )));
    }
    Ok(Review::Change(format!(
        "moving {group} affects {serving} and {device}: {device} takes its addresses and traffic, and a connection without mirroring ends; the group can move back by itself when automatic failback is on"
    )))
}

fn offline(state: &Observed) -> Result<Review, Problem> {
    match state.mode {
        Some(Mode::ForcedOffline) => return Ok(Review::Satisfied),
        Some(Mode::Active | Mode::Standby) => {}
        None => {
            return Err(incomplete(
                "the device did not report a usable failover mode",
            ));
        }
    }
    if state.traffic_groups.is_empty() {
        return Err(incomplete("the device did not report its traffic groups"));
    }
    let mut moves = Vec::new();
    for (group, members) in &state.traffic_groups {
        let mine = members.get(&state.local).map(String::as_str);
        if mine == Some("standby") {
            continue;
        }
        let peers: Vec<_> = members
            .iter()
            .filter(|(name, state_)| **name != state.local && *state_ == "standby")
            .map(|(name, _)| name.as_str())
            .collect();
        if mine != Some("active") {
            return Err(incomplete(format!(
                "the state of {} in {group} is not active or standby",
                state.local
            )));
        }
        if peers.is_empty() {
            return Err(conflict(format!(
                "no standby device can take {group} from {}",
                state.local
            )));
        }
        moves.push(format!("{group} moves to {}", peers.join(" or ")));
    }
    let moves = if moves.is_empty() {
        "no traffic group moves".into()
    } else {
        moves.join(", ")
    };
    Ok(Review::Change(format!(
        "forcing {} offline stops all its traffic: {moves}; the device stays offline after a restart until it is released",
        state.local
    )))
}

impl DeviceStep for FailoverStep {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        key()
    }

    fn validate(&self) -> Result<(), Problem> {
        match self {
            Self::Standby {
                traffic_group,
                device,
            } if !full_path(traffic_group) || !full_path(device) => Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "a failover needs the full paths of a traffic group and a device",
            )),
            _ => Ok(()),
        }
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        match self {
            Self::Standby {
                traffic_group,
                device,
            } => standby(state, traffic_group, device),
            Self::Offline => offline(state),
            Self::Online => match state.mode {
                Some(Mode::Active | Mode::Standby) => Ok(Review::Satisfied),
                Some(Mode::ForcedOffline) => Ok(Review::Change(format!(
                    "releasing {} lets it become active: a traffic group with automatic failback, or without another active device, can move to it",
                    state.local
                ))),
                None => Err(incomplete(
                    "the device did not report a usable failover mode",
                )),
            },
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Adds or removes one peer of the trust domain of a device.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use bigip_call::secret::SecretToken;
use bigip_call::{Class, Problem};
use bigip_object::{Kind, ObjectRef};
use serde::{Deserialize, Serialize};

use super::step::{DeviceStep, Review, incomplete};

/// The journal kind of the trust domain of a device.
pub const KIND: &str = "cm/device-trust";
/// The route of one trust command.
pub const ROUTE: &str = "route:tmsh-device-trust:1";

/// What the peer may do in the trust domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Authority {
    /// The peer can sign certificates for the domain.
    Certificate,
    /// The peer cannot sign certificates.
    Subordinate,
}

/// One peer to trust.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddPeer {
    /// The device name of the peer, such as `/Common/bigip2.example.net`.
    pub name: String,
    /// The management address of the peer.
    pub address: String,
    /// The role of the peer.
    pub authority: Authority,
    /// The SHA-1 fingerprint of the management certificate of the peer, as
    /// 40 lowercase hexadecimal digits. Read it over a trusted path.
    pub sha1_fingerprint: String,
    /// The administrator account on the peer.
    pub username: String,
    /// The password of the account.
    pub password: SecretToken,
}

/// One peer to remove from the trust domain. The address and the role must
/// match the observed peer, so a reused name does not remove another device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemovePeer {
    /// The device name of the peer, such as `/Common/bigip2.example.net`.
    pub name: String,
    /// The management address of the peer.
    pub address: String,
    /// The role of the peer.
    pub authority: Authority,
}

/// One change of the trust domain. The form of an addition has no tag, so a
/// journal from before the removal step stays readable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TrustStep {
    /// Adds a peer.
    Add(AddPeer),
    /// Removes a peer.
    Remove(RemovePeer),
}

/// The observed trust domain. A missing value is unknown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    /// The name of this device.
    pub local: String,
    /// The management address of each device record, by device name.
    pub devices: BTreeMap<String, Option<String>>,
    /// The members that can sign certificates.
    pub certificate: BTreeSet<String>,
    /// The members that cannot.
    pub subordinate: BTreeSet<String>,
    /// The members of each device group that the system does not manage, by
    /// group name. The value is `None` when the list was not complete.
    pub groups: Option<BTreeMap<String, BTreeSet<String>>>,
}

/// The key of the trust domain.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(Kind::new(KIND), "/device")
}

fn word(text: &str, extra: &[u8]) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || extra.contains(&byte))
}

fn invalid(message: &str) -> Problem {
    Problem::new(Class::Invalid, "bigip.preview.path", message)
}

fn conflict<T>(message: String) -> Result<T, Problem> {
    Err(Problem::new(
        Class::Conflict,
        "bigip.preview.exists",
        message,
    ))
}

fn peer(name: &str, address: &str) -> bool {
    name.strip_prefix("/Common/")
        .is_some_and(|name| word(name, b"_.-"))
        && address
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.to_string() == address)
}

impl Observed {
    /// The members with a role, and the members with the other role.
    fn roles(&self, authority: Authority) -> (&BTreeSet<String>, &BTreeSet<String>) {
        match authority {
            Authority::Certificate => (&self.certificate, &self.subordinate),
            Authority::Subordinate => (&self.subordinate, &self.certificate),
        }
    }
}

impl AddPeer {
    fn validate(&self) -> Result<(), Problem> {
        if peer(&self.name, &self.address)
            && self.sha1_fingerprint.len() == 40
            && self
                .sha1_fingerprint
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && word(&self.username, b"_.-")
        {
            return Ok(());
        }
        Err(invalid(
            "a trust step needs a device name in /Common, a canonical management address, a SHA-1 fingerprint and an account name",
        ))
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        if state.local == self.name {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "a device cannot add itself to its trust domain",
            ));
        }
        if state
            .devices
            .iter()
            .any(|(name, address)| *name != self.name && address.as_ref() == Some(&self.address))
        {
            return conflict(format!(
                "another device of the trust domain has the address {}",
                self.address
            ));
        }
        let (role, other) = state.roles(self.authority);
        match (
            state.devices.get(&self.name),
            role.contains(&self.name),
            other.contains(&self.name),
        ) {
            (None, false, false) => Ok(Review::Change(format!(
                "adding {} to the trust domain changes both devices: the peer joins this domain, its device certificates and trust settings are replaced, and both can save their configuration; the removal of the peer does not restore them",
                self.name
            ))),
            (Some(Some(address)), true, false) if *address == self.address => Ok(Review::Satisfied),
            (Some(Some(_)), true, false) => conflict(format!(
                "{} is a trusted device with another management address",
                self.name
            )),
            (_, _, true) => conflict(format!(
                "{} is a trusted device with another role",
                self.name
            )),
            _ => Err(incomplete(format!(
                "the device list and the trust domain do not agree about {}",
                self.name
            ))),
        }
    }
}

impl RemovePeer {
    fn validate(&self) -> Result<(), Problem> {
        if peer(&self.name, &self.address) {
            return Ok(());
        }
        Err(invalid(
            "a trust removal needs a device name in /Common and a canonical management address",
        ))
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        if state.local == self.name {
            return Err(invalid(
                "a device cannot remove itself from its trust domain; run the step on another member",
            ));
        }
        let (role, other) = state.roles(self.authority);
        let address = match (
            state.devices.get(&self.name),
            role.contains(&self.name),
            other.contains(&self.name),
        ) {
            (None, false, false) => return Ok(Review::Satisfied),
            (Some(address), true, false) => address.as_ref(),
            (Some(_), false, true) => {
                return conflict(format!(
                    "{} is a trusted device with another role",
                    self.name
                ));
            }
            _ => {
                return Err(incomplete(format!(
                    "the device list and the trust domain do not agree about {}",
                    self.name
                )));
            }
        };
        match address {
            Some(address) if *address == self.address => {}
            Some(_) => {
                return conflict(format!(
                    "{} is a trusted device with another management address",
                    self.name
                ));
            }
            None => {
                return Err(incomplete(format!(
                    "the device did not report the management address of {}",
                    self.name
                )));
            }
        }
        let groups = state
            .groups
            .as_ref()
            .ok_or_else(|| incomplete("the device did not report its device groups"))?;
        let holding: Vec<_> = groups
            .iter()
            .filter(|(_, members)| members.contains(&self.name))
            .map(|(group, _)| group.as_str())
            .collect();
        if !holding.is_empty() {
            return conflict(format!(
                "{} is a member of {}; remove it from each device group first",
                self.name,
                holding.join(", ")
            ));
        }
        let others: Vec<_> = state
            .devices
            .keys()
            .filter(|name| **name != self.name && **name != state.local)
            .map(String::as_str)
            .collect();
        let rest = if others.is_empty() {
            String::new()
        } else {
            format!(
                "; the trust group carries the change to {}",
                others.join(", ")
            )
        };
        Ok(Review::Change(format!(
            "removing {} from the trust domain changes {}: the two devices stop sharing configuration and failover state, and a new trust needs the password of the peer{rest}; {} can keep its own record of the old domain until the same step or a trust reset runs there",
            self.name, state.local, self.name
        )))
    }
}

impl DeviceStep for TrustStep {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        key()
    }

    fn validate(&self) -> Result<(), Problem> {
        match self {
            Self::Add(peer) => peer.validate(),
            Self::Remove(peer) => peer.validate(),
        }
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        match self {
            Self::Add(peer) => peer.review(state),
            Self::Remove(peer) => peer.review(state),
        }
    }
}

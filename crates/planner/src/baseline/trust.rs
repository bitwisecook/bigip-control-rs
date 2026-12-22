// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Adds one peer to the trust domain of a device.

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

impl DeviceStep for AddPeer {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        key()
    }

    fn validate(&self) -> Result<(), Problem> {
        let canonical = self
            .address
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.to_string() == self.address);
        if self
            .name
            .strip_prefix("/Common/")
            .is_some_and(|name| word(name, b"_.-"))
            && canonical
            && self.sha1_fingerprint.len() == 40
            && self
                .sha1_fingerprint
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && word(&self.username, b"_.-")
        {
            return Ok(());
        }
        Err(Problem::new(
            Class::Invalid,
            "bigip.preview.path",
            "a trust step needs a device name in /Common, a canonical management address, a SHA-1 fingerprint and an account name",
        ))
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        let conflict = |message: String| {
            Err(Problem::new(
                Class::Conflict,
                "bigip.preview.exists",
                message,
            ))
        };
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
        let (role, other) = match self.authority {
            Authority::Certificate => (&state.certificate, &state.subordinate),
            Authority::Subordinate => (&state.subordinate, &state.certificate),
        };
        match (
            state.devices.get(&self.name),
            role.contains(&self.name),
            other.contains(&self.name),
        ) {
            (None, false, false) => Ok(Review::Change(format!(
                "adding {} to the trust domain changes both devices: the peer joins this domain, its device certificates and trust settings are replaced, and both can save their configuration; this step cannot remove the trust",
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

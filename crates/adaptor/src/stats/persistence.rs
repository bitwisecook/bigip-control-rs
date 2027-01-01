// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Scoped persistence evidence for traffic observation and drain decisions.

use std::{net::IpAddr, num::NonZeroU16, time::SystemTime};

use bigip_call::{Class, Delivery, DeviceIdentity, Problem};
use bigip_conf_tree::{objects::quote, value::IPAddress};
use serde::{Deserialize, Serialize};

pub(super) const PERSISTENCE_TITLE: &str = "Sys::Persistent Connections";
pub(super) const RECORD_TOTAL: &str = "Total records returned: ";
pub(crate) const MAX_REPLY_BYTES: usize = 65_536;

/// An exact address with its optional BIG-IP route domain.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PersistenceAddress {
    /// The IP address.
    pub ip: IpAddr,
    /// The domain supplied to tmsh, including an explicit zero if given.
    pub route_domain: Option<u32>,
}

impl PersistenceAddress {
    fn native(self) -> String {
        IPAddress::new(self.ip, self.route_domain).to_string()
    }
}

/// A selector for a native persistence count. Every variant requires a filter.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum PersistenceQuery {
    /// Records associated with this client address.
    Client { address: PersistenceAddress },
    /// Records associated with this node address.
    Node { address: PersistenceAddress },
    /// Records associated with one member of a qualified pool.
    PoolMember {
        /// Full pool path, including partition and any folders.
        pool: String,
        address: PersistenceAddress,
        port: NonZeroU16,
    },
}

impl PersistenceQuery {
    pub(crate) fn command(&self) -> Result<String, Problem> {
        let options = match self {
            Self::Client { address } => format!("client-addr {}", address.native()),
            Self::Node { address } => format!("node-addr {}", address.native()),
            Self::PoolMember {
                pool,
                address,
                port,
            } => {
                let valid = pool.strip_prefix('/').is_some_and(|path| {
                    let mut parts = path.split('/');
                    parts.next().is_some_and(path_component)
                        && parts.clone().next().is_some()
                        && parts.all(path_component)
                });
                if !valid {
                    return Err(Problem::new(
                        Class::Invalid,
                        "bigip.transport.request",
                        "a persistence pool must be a full tmsh object path",
                    )
                    .delivered(Delivery::NotSent));
                }
                format!(
                    "pool {} node-addr {} node-port {port}",
                    quote(pool),
                    address.native()
                )
            }
        };
        Ok(format!(
            "cd / ; show ltm persistence persist-records {options}"
        ))
    }
}

fn path_component(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.chars().any(char::is_control)
}

/// A complete native summary attributed to a physical member and running build.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PersistenceCount {
    /// The device verified before and after the read.
    pub device: DeviceIdentity,
    /// The scope sent to tmsh.
    pub query: PersistenceQuery,
    /// When the caller started the read.
    pub read_started_at: SystemTime,
    /// The number of records reported in the complete response.
    pub records: u64,
}

/// Reads the complete envelope without returning native rows, which can
/// contain cookies, tokens or other persistence keys.
pub(crate) fn count(text: &str) -> Result<u64, Problem> {
    let bad_reply = || {
        Problem::new(
            Class::Integrity,
            "bigip.persistence.reply",
            "the persistence response did not prove a complete count",
        )
        .delivered(Delivery::Answered)
    };
    if text.len() > MAX_REPLY_BYTES {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.persistence.byte-limit",
            "the persistence response exceeded 64 KiB",
        )
        .delivered(Delivery::Answered));
    }
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    if lines.next() != Some(PERSISTENCE_TITLE) {
        return Err(bad_reply());
    }
    let end = lines.next_back().ok_or_else(bad_reply)?;
    let records = end
        .strip_prefix(RECORD_TOTAL)
        .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(bad_reply)?;
    let rows = lines.try_fold(0_u64, |seen, line| {
        if line == PERSISTENCE_TITLE || line.starts_with(RECORD_TOTAL) {
            return Err(bad_reply());
        }
        Ok(seen + 1)
    })?;
    if rows != records {
        return Err(bad_reply());
    }
    Ok(records)
}

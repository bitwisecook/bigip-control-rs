// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Device baseline intent for VLANs, self IPs and static routes.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use bigip_call::{Class, Problem};
use bigip_object::ObjectRef;
use serde::{Deserialize, Serialize};

use super::step::{DeviceStep, Review, incomplete};

/// The journal kind of one device network object.
pub const KIND: &str = "sys/network-object";
/// The route of one create or modify command.
pub const ROUTE: &str = "route:tmsh-network-object:1";

/// Whether an interface carries tagged frames of a VLAN.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tagging {
    /// 802.1Q frames.
    Tagged,
    /// Frames without a tag.
    Untagged,
}

impl Tagging {
    /// The native flag.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tagged => "tagged",
            Self::Untagged => "untagged",
        }
    }
}

/// The services that a self IP answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AllowService {
    /// No service. Also known as port lockdown.
    None,
    /// The default set of the device.
    Default,
    /// Every service.
    All,
    /// Exact `protocol:port` pairs with numeric ports.
    Only(BTreeSet<String>),
}

/// One network object. An omitted field is not managed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NetworkObject {
    /// A VLAN.
    Vlan {
        /// The full path.
        name: String,
        /// The 802.1Q tag. The device chooses one for a new VLAN without it.
        tag: Option<u16>,
        /// The complete set of interfaces and trunks.
        interfaces: Option<BTreeMap<String, Tagging>>,
        /// The MTU.
        mtu: Option<u16>,
    },
    /// A self IP.
    SelfIp {
        /// The full path.
        name: String,
        /// The address with its prefix length, such as `192.0.2.1/24`.
        address: String,
        /// The full path of the VLAN.
        vlan: String,
        /// The services that the address answers.
        allow_service: Option<AllowService>,
        /// The full path of the traffic group.
        traffic_group: Option<String>,
    },
    /// A static route through a gateway.
    Route {
        /// The full path.
        name: String,
        /// The destination with its prefix length, such as `0.0.0.0/0`.
        network: String,
        /// The next hop.
        gateway: String,
    },
}

/// The device's record of one object. A field that was absent, ambiguous or
/// unrecognised has no value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Observed {
    /// The device reported that the object does not exist.
    Absent,
    /// A VLAN.
    Vlan {
        /// The tag.
        tag: Option<u16>,
        /// The interfaces.
        interfaces: Option<BTreeMap<String, Tagging>>,
        /// The MTU.
        mtu: Option<u16>,
        /// Whether an application service owns the object.
        owned: Option<bool>,
    },
    /// A self IP.
    SelfIp {
        /// The address.
        address: Option<String>,
        /// The VLAN.
        vlan: Option<String>,
        /// The allowed services.
        allow_service: Option<AllowService>,
        /// The traffic group.
        traffic_group: Option<String>,
        /// Whether an application service owns the object.
        owned: Option<bool>,
    },
    /// A static route.
    Route {
        /// The destination.
        network: Option<String>,
        /// The next hop.
        gateway: Option<String>,
        /// Whether an application service owns the object.
        owned: Option<bool>,
    },
}

fn invalid(message: &str) -> Problem {
    Problem::new(Class::Invalid, "bigip.preview.path", message)
}

/// Whether a path has a partition and only characters that need no quoting.
pub(super) fn full_path(path: &str) -> bool {
    path.strip_prefix('/').is_some_and(|path| {
        path.contains('/')
            && path.split('/').all(|part| {
                part.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
            })
    })
}

fn interface(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-/".contains(&byte))
}

/// Splits an address into its IP and its optional route domain.
fn address(text: &str) -> Option<(IpAddr, Option<u16>)> {
    match text.split_once('%') {
        Some((ip, domain)) => Some((ip.parse().ok()?, Some(domain.parse().ok()?))),
        None => Some((text.parse().ok()?, None)),
    }
}

fn joined((ip, domain): (IpAddr, Option<u16>)) -> String {
    domain.map_or_else(|| ip.to_string(), |domain| format!("{ip}%{domain}"))
}

/// The canonical text of an address, with its route domain if it has one.
#[must_use]
pub fn canonical_address(text: &str) -> Option<String> {
    address(text).map(joined)
}

/// The canonical text of an address and prefix length. The words `default`
/// and `default-inet6` are the two default destinations.
#[must_use]
pub fn canonical_prefix(text: &str) -> Option<String> {
    let text = match text {
        "default" => "0.0.0.0/0",
        "default-inet6" => "::/0",
        text => text,
    };
    let (host, length) = text.rsplit_once('/')?;
    let host = address(host)?;
    let length: u8 = length.parse().ok()?;
    (length <= if host.0.is_ipv4() { 32 } else { 128 })
        .then(|| format!("{}/{length}", joined(host)))
}

/// Whether a destination has no address bits outside its prefix.
pub(crate) fn network(text: &str) -> bool {
    let Some((host, length)) = text.rsplit_once('/') else {
        return false;
    };
    let (Some((ip, _)), Ok(length)) = (address(host), length.parse::<u32>()) else {
        return false;
    };
    match ip {
        IpAddr::V4(ip) => u32::MAX.checked_shr(length).unwrap_or(0) & u32::from(ip) == 0,
        IpAddr::V6(ip) => u128::MAX.checked_shr(length).unwrap_or(0) & u128::from(ip) == 0,
    }
}

/// The canonical `protocol:port` pair, or `None` for a name this step does
/// not translate.
#[must_use]
pub fn canonical_service(text: &str) -> Option<String> {
    let (protocol, port) = text.split_once(':')?;
    if !matches!(protocol, "tcp" | "udp") {
        return None;
    }
    let port = match port {
        "ssh" => 22,
        "domain" => 53,
        "http" => 80,
        "snmp" => 161,
        "https" => 443,
        "f5-iquery" => 4353,
        port => port.parse::<u16>().ok()?,
    };
    Some(format!("{protocol}:{port}"))
}

impl NetworkObject {
    /// The full path of the object.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Vlan { name, .. } | Self::SelfIp { name, .. } | Self::Route { name, .. } => name,
        }
    }

    /// The native component.
    #[must_use]
    pub const fn component(&self) -> &'static str {
        match self {
            Self::Vlan { .. } => "vlan",
            Self::SelfIp { .. } => "self",
            Self::Route { .. } => "route",
        }
    }

    /// The managed fields whose observed value differs, by native name.
    ///
    /// # Errors
    /// The device did not report a managed field, or another kind answered.
    pub fn differences(&self, state: &Observed) -> Result<Vec<&'static str>, Problem> {
        let mut out = Vec::new();
        match (self, state) {
            (
                Self::Vlan {
                    tag,
                    interfaces,
                    mtu,
                    ..
                },
                Observed::Vlan {
                    tag: now_tag,
                    interfaces: now_interfaces,
                    mtu: now_mtu,
                    ..
                },
            ) => {
                if interfaces.is_some() && now_interfaces.is_none() {
                    return Err(incomplete(
                        "the device did not report usable interfaces; an interface with a tag-mode other than none is not supported, because a change would lose the mode",
                    ));
                }
                differ(
                    &mut out,
                    "interfaces",
                    interfaces.as_ref(),
                    now_interfaces.as_ref(),
                )?;
                differ(&mut out, "tag", tag.as_ref(), now_tag.as_ref())?;
                differ(&mut out, "mtu", mtu.as_ref(), now_mtu.as_ref())?;
            }
            (
                Self::SelfIp {
                    address,
                    vlan,
                    allow_service,
                    traffic_group,
                    ..
                },
                Observed::SelfIp {
                    address: now_address,
                    vlan: now_vlan,
                    allow_service: now_allow,
                    traffic_group: now_group,
                    ..
                },
            ) => {
                differ(&mut out, "address", Some(address), now_address.as_ref())?;
                differ(&mut out, "vlan", Some(vlan), now_vlan.as_ref())?;
                differ(
                    &mut out,
                    "allow-service",
                    allow_service.as_ref(),
                    now_allow.as_ref(),
                )?;
                differ(
                    &mut out,
                    "traffic-group",
                    traffic_group.as_ref(),
                    now_group.as_ref(),
                )?;
            }
            (
                Self::Route {
                    network, gateway, ..
                },
                Observed::Route {
                    network: now_network,
                    gateway: now_gateway,
                    ..
                },
            ) => {
                differ(&mut out, "network", Some(network), now_network.as_ref())?;
                differ(&mut out, "gw", Some(gateway), now_gateway.as_ref())?;
            }
            _ => return Err(incomplete("the device answered for another kind of object")),
        }
        Ok(out)
    }

    fn effect(&self, create: bool) -> String {
        let action = if create { "creating" } else { "changing" };
        format!(
            "{action} net {} {} changes running configuration without saving it and can interrupt traffic or the management connection; restoring the object does not undo that",
            self.component(),
            self.name(),
        )
    }
}

pub(super) fn differ<T: PartialEq>(
    out: &mut Vec<&'static str>,
    field: &'static str,
    wanted: Option<&T>,
    now: Option<&T>,
) -> Result<(), Problem> {
    let Some(wanted) = wanted else {
        return Ok(());
    };
    match now {
        Some(now) if now == wanted => {}
        Some(_) => out.push(field),
        None => {
            return Err(incomplete(format!(
                "the device did not report a usable {field}"
            )));
        }
    }
    Ok(())
}

impl DeviceStep for NetworkObject {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        ObjectRef::new(KIND, &format!("/{}{}", self.component(), self.name()))
    }

    fn validate(&self) -> Result<(), Problem> {
        if !full_path(self.name()) {
            return Err(invalid("a network object needs a full path"));
        }
        match self {
            Self::Vlan {
                tag,
                interfaces,
                mtu,
                ..
            } => {
                if tag.is_some_and(|tag| !(1..=4094).contains(&tag))
                    || mtu.is_some_and(|mtu| !(576..=9198).contains(&mtu))
                    || interfaces
                        .as_ref()
                        .is_some_and(|all| !all.keys().all(|name| interface(name)))
                {
                    return Err(invalid(
                        "a VLAN needs a tag from 1 to 4094, an MTU from 576 to 9198 and plain interface names",
                    ));
                }
            }
            Self::SelfIp {
                address,
                vlan,
                allow_service,
                traffic_group,
                ..
            } => {
                if canonical_prefix(address).as_ref() != Some(address)
                    || !full_path(vlan)
                    || traffic_group.as_ref().is_some_and(|path| !full_path(path))
                {
                    return Err(invalid(
                        "a self IP needs a canonical address with a prefix length, and full paths for its VLAN and traffic group",
                    ));
                }
                if let Some(AllowService::Only(services)) = allow_service
                    && (services.is_empty()
                        || services
                            .iter()
                            .any(|service| canonical_service(service).as_ref() != Some(service)))
                {
                    return Err(invalid(
                        "allowed services need tcp or udp with a numeric port, such as tcp:443",
                    ));
                }
            }
            Self::Route {
                network: destination,
                gateway,
                ..
            } => {
                let family = |text: &str| address(text).map(|(ip, _)| ip.is_ipv4());
                if canonical_prefix(destination).as_ref() != Some(destination)
                    || !network(destination)
                    || canonical_address(gateway).as_ref() != Some(gateway)
                    || destination
                        .rsplit_once('/')
                        .and_then(|(host, _)| family(host))
                        != family(gateway)
                {
                    return Err(invalid(
                        "a route needs a canonical destination network and a gateway of the same family",
                    ));
                }
            }
        }
        Ok(())
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        let owned = match state {
            Observed::Absent => {
                if matches!(
                    self,
                    Self::Vlan {
                        interfaces: None,
                        ..
                    }
                ) {
                    return Err(invalid("a new VLAN needs its set of interfaces"));
                }
                return Ok(Review::Change(self.effect(true)));
            }
            Observed::Vlan { owned, .. }
            | Observed::SelfIp { owned, .. }
            | Observed::Route { owned, .. } => *owned,
        };
        let differences = self.differences(state)?;
        if differences.is_empty() {
            return Ok(Review::Satisfied);
        }
        match owned {
            Some(false) => {}
            Some(true) => {
                return Err(Problem::new(
                    Class::Conflict,
                    "bigip.ownership.other",
                    format!("{} belongs to an application service", self.name()),
                ));
            }
            None => {
                return Err(incomplete(
                    "the device did not report the owner of the object",
                ));
            }
        }
        if let Some(field) = differences
            .iter()
            .find(|field| matches!(**field, "address" | "vlan" | "network"))
        {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.preview.opaque",
                format!(
                    "{} has another {field}; this step does not replace the object",
                    self.name()
                ),
            ));
        }
        Ok(Review::Change(self.effect(false)))
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What a DO deployment does to objects that the document does not name.
//!
//! At its first deployment, DO records the configuration of the device. A
//! later document replaces a class as a whole. If it names one VLAN, DO deletes
//! each other VLAN in Common, also a recorded one. For a class that it does not
//! name, DO puts the record back, so an object that another tool made after the
//! record is removed (LAB-07).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{Entry, Footprint};

/// The DO classes that the preview compares, with their native collections.
pub const COMPARED: [(&str, &str); 4] = [
    ("VLAN", "/mgmt/tm/net/vlan"),
    ("SelfIp", "/mgmt/tm/net/self"),
    ("Route", "/mgmt/tm/net/route"),
    ("Tunnel", "/mgmt/tm/net/tunnels/tunnel"),
];

/// The other DO classes with named objects, and their names in the record. No
/// test shows that DO deletes them, so the preview says that it is possible.
/// The inspection of DO gives the objects of the device.
pub const UNTESTED: [(&str, &str); 21] = [
    ("DNS_Resolver", "DNS_Resolver"),
    ("DeviceGroup", "DeviceGroup"),
    ("FirewallAddressList", "NetAddressList"),
    ("FirewallPortList", "NetPortList"),
    ("GSLBDataCenter", "GSLBDataCenter"),
    ("GSLBMonitor", "GSLBMonitor"),
    ("GSLBProberPool", "GSLBProberPool"),
    ("GSLBServer", "GSLBServer"),
    ("ManagementRoute", "ManagementRoute"),
    ("RemoteAuthRole", "RemoteAuthRole"),
    ("RouteDomain", "RouteDomain"),
    ("RouteMap", "RouteMap"),
    ("RoutingAccessList", "RoutingAccessList"),
    ("RoutingAsPath", "RoutingAsPath"),
    ("RoutingBGP", "RoutingBGP"),
    ("RoutingPrefixList", "RoutingPrefixList"),
    ("SnmpCommunity", "SnmpCommunity"),
    ("SnmpTrapDestination", "SnmpTrapDestination"),
    ("SnmpUser", "SnmpUser"),
    ("SyslogRemoteServer", "SyslogRemoteServer"),
    ("Trunk", "Trunk"),
];

/// Objects of BIG-IP itself, which it does not permit to delete.
fn is_built_in(class: &str, name: &str) -> bool {
    match class {
        "Tunnel" => matches!(name, "http-tunnel" | "socks-tunnel"),
        "RouteDomain" => name == "0",
        "GSLBMonitor" => matches!(
            name,
            "gateway_icmp" | "http" | "http_head_f5" | "https" | "https_head_f5" | "tcp" | "udp"
        ),
        "DeviceGroup" => matches!(name, "device_trust_group" | "gtm"),
        _ => false,
    }
}

/// The names of the objects in Common, and the level of each module.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    /// The names for each class of [`COMPARED`], and in a record also of
    /// [`UNTESTED`].
    pub objects: BTreeMap<String, BTreeSet<String>>,
    /// The level of each module, such as `nominal`.
    pub modules: BTreeMap<String, String>,
}

/// The configuration that DO recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Record {
    /// DO has no record, so this deployment makes it from the device.
    Absent,
    /// The record.
    Known(Inventory),
    /// The record cannot be read.
    #[default]
    Unknown,
}

/// What DO puts back, and what it can delete.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Original {
    /// What DO recorded.
    pub record: Record,
    /// What the device has.
    pub current: Inventory,
}

/// A change by DO that the document does not name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SideEffect {
    /// The object is on the device. The document names others of its class, or
    /// the record does not have it.
    Remove {
        /// The DO class.
        class: String,
        /// The name in Common.
        name: String,
    },
    /// As [`Self::Remove`], for a class of [`UNTESTED`].
    MayRemove {
        /// The DO class.
        class: String,
        /// The name in Common.
        name: String,
    },
    /// The object is in the record, and not on the device.
    Create {
        /// The DO class.
        class: String,
        /// The name in Common.
        name: String,
    },
    /// The module has another level than in the record.
    Module {
        /// The module, such as `pem`.
        module: String,
        /// The level on the device.
        from: String,
        /// The level in the record.
        to: String,
    },
}

impl fmt::Display for SideEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Remove { class, name } => write!(formatter, "remove {class} /Common/{name}"),
            Self::MayRemove { class, name } => {
                write!(formatter, "possibly remove {class} /Common/{name}")
            }
            Self::Create { class, name } => write!(formatter, "create {class} /Common/{name}"),
            Self::Module { module, from, to } => {
                write!(formatter, "change module {module} from {from} to {to}")
            }
        }
    }
}

impl Original {
    /// What DO can change outside the document. With an unknown record, only
    /// the classes that the document names are here.
    #[must_use]
    pub fn side_effects(
        &self,
        requested: &Footprint,
        observed: Option<&Footprint>,
    ) -> Vec<SideEffect> {
        let record = match &self.record {
            Record::Known(record) => Some(record),
            Record::Absent | Record::Unknown => None,
        };
        // The names that stay, and whether the document gives them.
        let kept = |class: &str, now: &BTreeSet<String>| {
            let in_document = names_of(requested, class);
            if !in_document.is_empty() {
                return (in_document, true);
            }
            let recorded = record.map(|record| record.objects.get(class).cloned());
            (
                recorded.map_or_else(|| now.clone(), Option::unwrap_or_default),
                false,
            )
        };
        let mut effects = vec![];
        for (class, _) in COMPARED {
            let now = self.current.objects.get(class).cloned().unwrap_or_default();
            let (kept, in_document) = kept(class, &now);
            let removed = now.difference(&kept);
            effects.extend(
                removed
                    .filter(|name| !is_built_in(class, name))
                    .map(|name| SideEffect::Remove {
                        class: class.into(),
                        name: name.clone(),
                    }),
            );
            if !in_document {
                effects.extend(kept.difference(&now).map(|name| SideEffect::Create {
                    class: class.into(),
                    name: name.clone(),
                }));
            }
        }
        for (class, _) in UNTESTED {
            let now = observed.map_or_else(BTreeSet::new, |observed| names_of(observed, class));
            let (kept, _) = kept(class, &now);
            let removed = now.difference(&kept);
            effects.extend(
                removed
                    .filter(|name| !is_built_in(class, name))
                    .map(|name| SideEffect::MayRemove {
                        class: class.into(),
                        name: name.clone(),
                    }),
            );
        }
        let Some(record) = record else {
            return effects;
        };
        let provisioned: BTreeSet<_> = requested
            .iter()
            .filter(
                |(entry, _)| matches!(entry, Entry::Object { class, .. } if class == "Provision"),
            )
            .flat_map(|(_, modules)| modules)
            .collect();
        for (module, from) in &self.current.modules {
            let to = record.modules.get(module).map_or("none", String::as_str);
            if from != to && !provisioned.contains(module) {
                effects.push(SideEffect::Module {
                    module: module.clone(),
                    from: from.clone(),
                    to: to.into(),
                });
            }
        }
        effects
    }
}

/// The names of the objects of a class.
fn names_of(footprint: &Footprint, class: &str) -> BTreeSet<String> {
    footprint
        .keys()
        .filter_map(|entry| match entry {
            Entry::Object { name, class: of } if of == class => {
                Some(name.strip_prefix("/Common/").unwrap_or(name).to_owned())
            }
            _ => None,
        })
        .collect()
}

/// The classes of the document that are in [`UNTESTED`].
pub(super) fn untested(requested: &Footprint) -> Vec<&'static str> {
    UNTESTED
        .iter()
        .map(|(class, _)| *class)
        .filter(|class| !names_of(requested, class).is_empty())
        .collect()
}

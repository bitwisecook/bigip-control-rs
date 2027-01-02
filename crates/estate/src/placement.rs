// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use ipnet::IpNet;
use serde::{Deserialize, Serialize};

use crate::{Amounts, Custom, Labels, Management, Tls};

pub mod qualification;

/// What one application asks for.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Demand {
    pub application: String,
    /// Roles, groups or devices, in the order of the traffic.
    pub roles: Vec<String>,
    /// The free capacity that a unit must have, for each role.
    pub needs: BTreeMap<String, Amounts>,
    /// Units of the previous plan. They are before all other units.
    pub keep: Vec<String>,
    /// Units that the planner excludes.
    pub avoid: Vec<String>,
    /// The addresses on the devices. If there is none, the host names give
    /// them.
    pub addresses: Vec<IpAddr>,
    /// Only units with these labels.
    pub labels: Labels,
    pub hosts: Vec<String>,
    /// Sites, groups and devices that must get no new clients.
    pub drain: Vec<String>,
}

impl Demand {
    pub fn new<R: Into<String>>(
        application: impl Into<String>,
        roles: impl IntoIterator<Item = R>,
    ) -> Self {
        Self {
            application: application.into(),
            roles: roles.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn addresses(mut self, addresses: impl IntoIterator<Item = IpAddr>) -> Self {
        self.addresses = addresses.into_iter().collect();
        self
    }

    #[must_use]
    pub fn hosts<H: Into<String>>(mut self, hosts: impl IntoIterator<Item = H>) -> Self {
        self.hosts = hosts.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn drain<N: Into<String>>(mut self, names: impl IntoIterator<Item = N>) -> Self {
        self.drain = names.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn keep<N: Into<String>>(mut self, units: impl IntoIterator<Item = N>) -> Self {
        self.keep = units.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn avoid<N: Into<String>>(mut self, units: impl IntoIterator<Item = N>) -> Self {
        self.avoid = units.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn need(mut self, role: impl Into<String>, amount: impl Into<String>, value: u64) -> Self {
        self.needs
            .entry(role.into())
            .or_default()
            .insert(amount.into(), value);
        self
    }

    #[must_use]
    pub fn label(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.labels.insert(name.into(), value.into());
        self
    }

    /// Returns true if the unit must get no new clients.
    pub(crate) fn is_drained(&self, unit: &Unit) -> bool {
        let site = unit.labels.get("site");
        self.drain
            .iter()
            .any(|name| unit.name == *name || site == Some(name))
    }
}

/// One part of one role for one application. The functions of `count` and
/// `choose` get it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Part {
    pub application: String,
    pub role: String,
    /// The value of the `per` label, such as the name of a site.
    pub part: Option<String>,
    /// Set if the role selects by address.
    pub address: Option<IpAddr>,
    /// The labels of the demand.
    #[serde(default)]
    pub labels: Labels,
    /// How many units the core will use. Only `choose` gets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// All possible units, the best first. Only `choose` gets them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<Unit>,
}

/// The smallest thing that a planner can select: a group, or a device without a
/// group.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Unit {
    pub name: String,
    pub devices: Vec<String>,
    pub labels: Labels,
    /// Capacity that is not in use.
    pub free: Amounts,
    #[serde(default)]
    pub application: String,
    /// The addresses of the application that this unit has.
    #[serde(default)]
    pub addresses: Vec<IpAddr>,
    /// Those of the addresses that this unit must advertise. A drained unit
    /// advertises none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub advertises: Vec<IpAddr>,
    /// The host names that select the application on a shared address.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub tls: Tls,
    /// The address that the active member has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floating: Option<IpAddr>,
    /// The source addresses that servers see.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<IpNet>,
    /// The addresses that clients use for each address, if a translation is
    /// between them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub published: BTreeMap<IpAddr, Vec<IpAddr>>,
    /// What a DNS unit answers for the application.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<DnsAnswer>,
    /// Where the objects of the application go on this unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Who can change the configuration for this role.
    #[serde(default, skip_serializing_if = "is_managed")]
    pub management: Management,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_domain: Option<u32>,
    /// The things of the user that are on this unit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub customs: Vec<Custom>,
    /// The selected units that this unit sends traffic to, by role.
    #[serde(default)]
    pub reaches: BTreeMap<String, Vec<String>>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
fn is_managed(management: &Management) -> bool {
    *management == Management::Managed
}

impl Unit {
    /// Returns true for the name of the unit, or of one of its devices.
    pub(crate) fn contains(&self, name: &str) -> bool {
        self.name == name || self.devices.iter().any(|device| device == name)
    }
}

/// An address that DNS gives to clients.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DnsAnswer {
    pub address: IpAddr,
    /// The address on the unit, if a device between them translates it. GTM
    /// must have it to find the state of the virtual server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<IpAddr>,
    pub units: Vec<String>,
    /// False if DNS must not give this address now.
    pub enabled: bool,
}

/// A function and a device gave different units for an address. The device is
/// correct, so the source of the function must change.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Correction {
    pub function: String,
    pub address: IpAddr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    pub returned: String,
    pub correct: String,
}

/// The sort of configuration that an authority holds.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorityKind {
    Ltm,
    Dns,
    Waf,
    Firewall,
}

/// Who writes one configuration, and which devices must confirm it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Authority {
    pub kind: AuthorityKind,
    pub writer: String,
    pub members: BTreeSet<String>,
}

/// The units for one application.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Placement {
    pub application: String,
    pub roles: BTreeMap<String, Vec<Unit>>,
    /// One entry for each unit that a plan writes to, or for each of its members
    /// if they do not synchronise.
    pub authorities: BTreeMap<String, Authority>,
    /// The units that can change at the same time, the far end first.
    pub waves: Vec<Vec<String>>,
    /// Units that must get an address for the application first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unaddressed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corrections: Vec<Correction>,
}

impl Placement {
    /// The units of a role. The list is empty if the role has no unit.
    #[must_use]
    pub fn units(&self, role: &str) -> &[Unit] {
        self.roles.get(role).map_or(&[], Vec::as_slice)
    }
}

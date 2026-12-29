// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An estate after its functions gave an answer, with the indexes that the
//! planners use.

mod build;
mod check;
mod place;
mod plane;
mod publish;
mod set;
mod trace;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    net::IpAddr,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    Amounts, Answer, Authority, AuthorityKind, Carries, Configures, Custom, Device, DnsZone, Error,
    Folder, Interface, Labels, Limit, Link, Listener, Lookup, Nat, Network, Over, Role, Route,
    Rule, Snat, Unit, Violation, call::Answers, field::Known,
};
use plane::Plane;
use set::Set;

/// The space of an item that gives none, and the space of the clients of an
/// application that no DNS zone names.
const DEFAULT_SPACE: &str = "default";
const INTERNET: &str = "internet";

/// An estate after all its functions gave an answer. It does not change, except
/// that it keeps the answers to later questions.
#[derive(Debug, Default)]
pub struct Snapshot {
    devices: Vec<Device>,
    /// The devices of each device, group and role.
    names: HashMap<String, Set>,
    labels: HashMap<String, BTreeMap<String, Set>>,
    ltm: Units,
    gtm: Units,
    sites: BTreeSet<String>,
    /// Each space and its route domain.
    spaces: BTreeMap<String, Option<u32>>,
    roles: BTreeMap<String, Role>,
    links: Vec<Link>,
    /// What a `targets` function returned, by link and device.
    targets: HashMap<(usize, usize), Set>,
    limits: Vec<Scoped<Limit>>,
    folders: Vec<Scoped<Folder>>,
    customs: Vec<Scoped<Custom>>,
    planes: HashMap<String, Plane>,
    networks: Vec<Network>,
    interfaces: Vec<Interface>,
    routes: Vec<Route>,
    nats: Vec<Nat>,
    snats: Vec<Scoped<Snat>>,
    listeners: Vec<Listener>,
    zones: Vec<DnsZone>,
    providers: Vec<crate::Provider>,
    rules: Vec<Rule>,
    lookups: Vec<Lookup>,
    /// Addresses that devices have on more units than a role permits.
    conflicts: Vec<(IpAddr, Violation)>,
    answers: Answers,
}

/// The units for one sort of configuration. One device can be in an LTM group
/// and in a GTM group that have different members.
#[derive(Debug, Default)]
struct Units {
    all: Vec<Members>,
    /// The unit of each device.
    of: Vec<usize>,
}

#[derive(Debug)]
struct Members {
    name: String,
    devices: Vec<usize>,
    /// `None` if each member has its own writer.
    writer: Option<String>,
    floating: Option<IpAddr>,
}

/// An item for some devices, or for all devices.
#[derive(Debug)]
struct Scoped<T> {
    item: T,
    on: Option<Set>,
}

impl<T> Scoped<T> {
    fn applies_to(&self, devices: &[usize]) -> bool {
        self.on
            .as_ref()
            .is_none_or(|on| devices.iter().any(|device| on.contains(*device)))
    }
}

/// The devices in tiers, and the links, for a drawing.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Architecture {
    pub tiers: Vec<Vec<String>>,
    pub links: Vec<Edge>,
}

/// A link between two devices, groups or roles.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub carries: Carries,
}

impl Snapshot {
    /// All answers so far. With the definition, they make the same snapshot
    /// again without the functions.
    #[must_use]
    pub fn answers(&self) -> Vec<Answer> {
        self.answers.all()
    }

    /// Adds the answers to the questions in [`Error::Asks`].
    pub fn answer(&self, answers: impl IntoIterator<Item = Answer>) {
        self.answers.add(answers);
    }

    /// Devices in definition order with resolved fields and inherited site labels.
    ///
    /// Includes non-BIG-IP devices so read-only consumers can use the same
    /// definition for topology and select the devices they know how to read.
    #[must_use]
    pub fn configured_devices(&self) -> &[Device] {
        &self.devices
    }

    /// Resolved source and destination pairs for each declared link.
    ///
    /// The declaration is retained for its title and other metadata. These are
    /// configured paths, independent of any observation of current traffic.
    pub fn configured_links(&self) -> impl Iterator<Item = (&Link, &str, &str)> {
        self.links
            .iter()
            .enumerate()
            .flat_map(move |(index, link)| {
                let from = &self.names[&link.from];
                let to = &self.names[&link.to];
                from.iter().flat_map(move |device| {
                    let one = [device].into_iter().collect();
                    self.link_reach(index, link, &one, to)
                        .iter()
                        .map(|target| (link, self.name(device), self.name(target)))
                        .collect::<Vec<_>>()
                })
            })
    }

    /// Declared IPAM and authentication providers.
    #[must_use]
    pub fn providers(&self) -> &[crate::Provider] {
        &self.providers
    }

    /// The names of the devices of a group or a role.
    #[must_use]
    pub fn devices(&self, name: &str) -> Vec<&str> {
        let devices = self.names.get(name).into_iter().flat_map(Set::iter);
        devices.map(|device| self.name(device)).collect()
    }

    /// The things of one kind of the user, in the order of the definition.
    pub fn customs(&self, kind: &str) -> impl Iterator<Item = &Custom> {
        let customs = self.customs.iter().map(|custom| &custom.item);
        customs.filter(move |custom| custom.kind == kind)
    }

    /// Asks a `lookup` function of the estate. Returns `None` if the estate has
    /// no such function, or if the function has no answer.
    ///
    /// # Errors
    /// Returns an error if the function fails, or if the host must answer first.
    pub fn lookup<T: DeserializeOwned>(
        &self,
        question: &str,
        input: &impl Serialize,
    ) -> Result<Option<T>, Error> {
        let mut lookups = self.lookups.iter();
        let Some(call) = lookups
            .find(|lookup| lookup.question == question)
            .and_then(|lookup| lookup.with.as_ref())
        else {
            return Ok(None);
        };
        let point = format!("lookup {question}");
        let answer = self.answers.ask::<Option<T>>(&point, call, input)?;
        self.answers.settle()?;
        Ok(answer.flatten())
    }

    /// The devices in tiers, and the links between them.
    #[must_use]
    pub fn architecture(&self) -> Architecture {
        let mut depth: HashMap<&str, i32> = HashMap::new();
        // A cycle of links has no order, so the number of passes has a limit.
        for _ in 0..self.links.len() {
            for link in &self.links {
                let next = depth.get(link.from.as_str()).copied().unwrap_or(0) + 1;
                let to = depth.entry(&link.to).or_default();
                *to = next.max(*to);
            }
        }
        let mut of = vec![0; self.devices.len()];
        for (name, tier) in depth {
            for device in self.names[name].iter() {
                of[device] = tier.max(of[device]);
            }
        }
        for role in self.roles.values() {
            if let Some(tier) = role.tier.known() {
                for device in self.names[&role.name].iter() {
                    of[device] = *tier;
                }
            }
        }
        let mut tiers: BTreeMap<i32, Vec<String>> = BTreeMap::new();
        for (device, tier) in self.devices.iter().zip(of) {
            let tier = device.tier.known().copied().unwrap_or(tier);
            tiers.entry(tier).or_default().push(device.name.clone());
        }
        let edge = |link: &Link| Edge {
            from: link.from.clone(),
            to: link.to.clone(),
            carries: link.carries.known().copied().unwrap_or_default(),
        };
        Architecture {
            tiers: tiers.into_values().collect(),
            links: self.links.iter().map(edge).collect(),
        }
    }

    fn name(&self, device: usize) -> &str {
        &self.devices[device].name
    }

    /// The index of a device. A group with one member also has one.
    fn device(&self, name: &str) -> Option<usize> {
        self.names.get(name)?.first()
    }

    fn device_labels(&self, device: usize) -> Option<&Labels> {
        self.devices[device].labels.known()
    }

    fn home(&self, device: usize) -> Option<&str> {
        self.devices[device].space.text()
    }

    fn units(&self, configures: Configures) -> &Units {
        match configures {
            Configures::Ltm => &self.ltm,
            Configures::Gtm => &self.gtm,
        }
    }

    /// The unit without the facts that depend on a placement.
    fn unit(&self, members: &Members, application: &str) -> Unit {
        let mut labels = self
            .device_labels(members.devices[0])
            .cloned()
            .unwrap_or_default();
        for device in &members.devices[1..] {
            let other = self.device_labels(*device);
            labels.retain(|name, value| other.and_then(|all| all.get(name)) == Some(value));
        }
        // Each member must be able to do the work of the full group.
        let mut free = Amounts::new();
        for device in &members.devices {
            let device = &self.devices[*device];
            for (amount, all) in device.capacity.known().into_iter().flatten() {
                let used = device.used.known().and_then(|used| used.get(amount));
                let left = all.saturating_sub(used.copied().unwrap_or(0));
                let least = free.entry(amount.clone()).or_insert(left);
                *least = left.min(*least);
            }
        }
        Unit {
            name: members.name.clone(),
            devices: members
                .devices
                .iter()
                .map(|device| self.name(*device).to_owned())
                .collect(),
            labels,
            free,
            application: application.to_owned(),
            floating: members.floating,
            customs: self
                .customs
                .iter()
                .filter(|custom| custom.applies_to(&members.devices))
                .map(|custom| custom.item.clone())
                .collect(),
            ..Unit::default()
        }
    }

    fn is_bigip(&self, device: usize) -> bool {
        matches!(self.devices[device].kind.text(), None | Some("bigip"))
    }

    /// Who writes the configuration of a unit. If its members do not
    /// synchronise, each member has its own writer.
    fn authorities(&self, members: &Members, kind: AuthorityKind) -> Vec<(String, Authority)> {
        let names = members
            .devices
            .iter()
            .map(|device| self.name(*device).to_owned());
        match &members.writer {
            Some(writer) => {
                let authority = Authority {
                    kind,
                    writer: writer.clone(),
                    members: names.collect(),
                };
                vec![(members.name.clone(), authority)]
            }
            None => names
                .map(|name| {
                    let members = BTreeSet::from([name.clone()]);
                    (
                        name.clone(),
                        Authority {
                            kind,
                            writer: name,
                            members,
                        },
                    )
                })
                .collect(),
        }
    }

    /// The values that some devices have of one label.
    fn values(&self, label: &str, devices: impl IntoIterator<Item = usize>) -> BTreeSet<&str> {
        devices
            .into_iter()
            .filter_map(|device| self.device_labels(device)?.get(label))
            .map(String::as_str)
            .collect()
    }

    /// The parts of a limit that some devices use: one for each value of its
    /// label, or one with no name.
    fn shares(&self, limit: &Scoped<Limit>, devices: &[usize]) -> BTreeSet<&str> {
        let on = |device: &usize| limit.on.as_ref().is_none_or(|on| on.contains(*device));
        let mut devices = devices.iter().copied().filter(on);
        match limit.item.per.text() {
            Some(label) => self.values(label, devices),
            None => devices.next().map(|_| "").into_iter().collect(),
        }
    }

    /// What the devices use now of one share of a limit. The members of a unit
    /// replace each other, so each unit counts one time.
    fn used(&self, limit: &Scoped<Limit>, value: &str, amount: &str) -> u64 {
        let used = |device: &usize| {
            let used = self.devices[*device].used.known()?.get(amount)?;
            self.shares(limit, &[*device])
                .contains(value)
                .then_some(*used)
        };
        let units = self.ltm.all.iter();
        units
            .filter_map(|unit| unit.devices.iter().filter_map(used).max())
            .sum()
    }

    /// Returns true if one end of a link is about a device, group or role. Two
    /// roles can have the same devices, so a link of a role is only for that
    /// role.
    fn is_end(&self, end: &str, name: &str) -> bool {
        end == name || (!self.roles.contains_key(end) && self.names[end].meets(&self.names[name]))
    }

    fn links_between(&self, from: &str, to: &str) -> impl Iterator<Item = (usize, &Link)> {
        self.links
            .iter()
            .enumerate()
            .filter(move |(_, link)| self.is_end(&link.from, from) && self.is_end(&link.to, to))
    }

    /// The devices of a role that links reach from some devices of another role.
    /// `None` means that no link goes between the two roles.
    fn reach(&self, from: &Set, role: &str, to: &str) -> Option<Set> {
        let mut found: Option<Set> = None;
        let target = &self.names[to];
        for (index, link) in self.links_between(role, to) {
            let (start, end) = (&self.names[&link.from], &self.names[&link.to]);
            let here = start.and(from);
            let end = end.and(target);
            found
                .get_or_insert_default()
                .extend(&self.link_reach(index, link, &here, &end));
        }
        found
    }

    fn link_reach(&self, index: usize, link: &Link, from: &Set, to: &Set) -> Set {
        if link.over.known() == Some(&Over::Virtual) {
            from.and(to)
        } else if link.targets.is_some() {
            let mut found = Set::default();
            for targets in from
                .iter()
                .filter_map(|device| self.targets.get(&(index, device)))
            {
                found.extend(&targets.and(to));
            }
            found
        } else if let Some(label) = link.within.text() {
            let values = self
                .labels
                .get(label)
                .into_iter()
                .flat_map(BTreeMap::values);
            let mut found = Set::default();
            for part in values.filter(|part| part.meets(from)) {
                found.extend(&to.and(part));
            }
            found
        } else if !from.is_empty() {
            to.clone()
        } else {
            Set::default()
        }
    }

    /// The devices that have all the labels.
    fn with_labels(&self, mut devices: Set, labels: Option<&Labels>) -> Set {
        for (name, value) in labels.into_iter().flatten() {
            let wanted = self.labels.get(name).and_then(|values| values.get(value));
            devices = wanted.map_or_default(|wanted| devices.and(wanted));
        }
        devices
    }

    /// The route domain of a space on one device.
    fn route_domain(&self, device: usize, space: &str) -> Option<u32> {
        let own = self.devices[device]
            .route_domains
            .known()
            .into_iter()
            .flatten()
            .find(|(_, name)| *name == space);
        own.and_then(|(id, _)| id.parse().ok())
            .or_else(|| self.spaces.get(space).copied().flatten())
    }

    /// The space of a route domain on one device. An address without a route
    /// domain is in the space of the device.
    fn space_of(&self, device: usize, route_domain: Option<u32>) -> Option<&str> {
        let Some(id) = route_domain else {
            return self.home(device);
        };
        let domains = self.devices[device].route_domains.known();
        if let Some(space) = domains.and_then(|domains| domains.get(&id.to_string())) {
            return Some(space);
        }
        let mut spaces = self.spaces.iter();
        let space = spaces.find(|(_, other)| **other == route_domain);
        space
            .map(|(space, _)| space.as_str())
            .or_else(|| self.home(device).filter(|_| id == 0))
    }
}

fn space_name(space: Option<&str>) -> &str {
    space.unwrap_or(DEFAULT_SPACE)
}

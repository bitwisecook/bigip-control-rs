// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Selects the units for one application, one role after the other.

mod connect;
mod rank;

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap},
    net::IpAddr,
};

use super::{Members, Set, Snapshot};
use crate::{
    Amounts, AuthorityKind, Carries, Configures, Demand, Error, LinkBy, Placement, Role, Unit,
    field::Known,
};
use rank::{Candidate, Lot};

/// More reasons than these make an error hard to read.
const REASONS: usize = 3;

impl Snapshot {
    /// Selects the units for one application.
    ///
    /// # Errors
    /// Returns an error if there are not sufficient units, if a name is wrong or
    /// if a function fails. Returns [`Error::Rules`] if a rule finds a fault, and
    /// [`Error::Asks`] if the host must answer questions first.
    pub fn place(&self, demand: &Demand) -> Result<Placement, Error> {
        let demand = self.with_addresses(demand)?;
        self.examine_demand(&demand)?;
        let mut placer = Placer {
            snapshot: self,
            demand: &demand,
            chosen: Vec::new(),
            spent: HashMap::new(),
            placement: Placement {
                application: demand.application.clone(),
                ..Placement::default()
            },
        };
        for name in &demand.roles {
            placer.select(name)?;
        }
        placer.connect();
        placer.order();
        let placement = placer.finish()?;
        self.examine_placement(&demand, &placement)?;
        Ok(placement)
    }

    /// Uses the host names if the demand has no address.
    fn with_addresses<'a>(&self, demand: &'a Demand) -> Result<Cow<'a, Demand>, Error> {
        if !demand.addresses.is_empty() || demand.hosts.is_empty() {
            return Ok(Cow::Borrowed(demand));
        }
        let mut known = demand.clone();
        for host in &demand.hosts {
            let Some((space, found)) = self.look_up(host)? else {
                continue;
            };
            for address in found {
                let address = self.arrive(space, address, host)?;
                if !known.addresses.contains(&address) {
                    known.addresses.push(address);
                }
            }
        }
        let mut roles = demand.roles.iter().filter_map(|name| self.roles.get(name));
        if known.addresses.is_empty() && !roles.any(|role| role.address.is_some()) {
            return Error::invalid(format!(
                "{} gives no address, and no dns-zone has records for {}",
                demand.application,
                demand.hosts.join(", ")
            ));
        }
        Ok(Cow::Owned(known))
    }

    fn examine_demand(&self, demand: &Demand) -> Result<(), Error> {
        let mut seen = BTreeSet::new();
        for name in &demand.roles {
            if !self.names.contains_key(name) {
                return Error::invalid(format!("no role, group or device has the name {name}"));
            }
            if !seen.insert(name) {
                return Error::invalid(format!("the role {name} is there twice"));
            }
        }
        for role in demand.needs.keys() {
            if !seen.contains(role) {
                return Error::invalid(format!(
                    "{} gives its needs for {role}, and does not use that role",
                    demand.application
                ));
            }
        }
        for name in &demand.drain {
            let device = self
                .device(name)
                .filter(|device| self.name(*device) == name);
            if let Some(device) = device {
                let group = &self.ltm.all[self.ltm.of[device]].name;
                if group != name {
                    return Error::invalid(format!(
                        "{name} is a member of {group}, so drain the group"
                    ));
                }
                continue;
            }
            let mut units = self.ltm.all.iter().chain(&self.gtm.all);
            if !self.sites.contains(name) && !units.any(|unit| unit.name == *name) {
                return Error::invalid(format!("no site, group or device has the name {name}"));
            }
        }
        Ok(())
    }

    /// The devices that have an address now.
    fn holders(&self, address: IpAddr) -> Set {
        self.listeners
            .iter()
            .filter(|listener| {
                listener
                    .address
                    .known()
                    .is_some_and(|at| at.ip() == address)
            })
            .filter_map(|listener| self.device(&listener.device))
            .collect()
    }
}

/// A role, group or device of the demand.
struct Job<'a> {
    name: &'a str,
    role: Cow<'a, Role>,
    configures: Configures,
    /// Clients arrive at the units of this role.
    is_entry: bool,
    needs: Option<&'a Amounts>,
    /// The devices that the application can use.
    devices: Set,
    /// The earlier role whose links limit the devices.
    before: Option<&'a str>,
}

/// The units that the application gets for one role.
struct Chosen<'a> {
    name: &'a str,
    configures: Configures,
    is_entry: bool,
    is_writable: bool,
    units: Vec<(usize, Unit)>,
}

struct Placer<'a> {
    snapshot: &'a Snapshot,
    demand: &'a Demand,
    chosen: Vec<Chosen<'a>>,
    /// What is used of each limit, by the value of its label and by amount.
    spent: HashMap<(usize, &'a str, &'a str), u64>,
    placement: Placement,
}

impl<'a> Placer<'a> {
    fn select(&mut self, name: &'a str) -> Result<(), Error> {
        let job = self.job(name);
        let mut lots = self.lots(&job)?;
        if lots
            .iter()
            .all(|lot| lot.candidates.is_empty() && lot.refused.is_empty())
        {
            return Err(self.nothing(&job));
        }
        let management = job.role.management.known().copied().unwrap_or_default();
        self.chosen.push(Chosen {
            name,
            configures: job.configures,
            is_entry: job.is_entry,
            is_writable: management.is_writable(),
            units: Vec::new(),
        });
        for lot in &mut lots {
            self.choose(&job, lot)?;
        }
        self.snapshot.answers.settle()?;
        let mut refused = Vec::new();
        for lot in lots {
            refused.extend(self.take(&job, lot)?);
        }
        let chosen = self
            .chosen
            .last()
            .is_some_and(|chosen| !chosen.units.is_empty());
        if !chosen && !refused.is_empty() {
            return Error::invalid(format!(
                "no unit with the role {name} is possible for {}{}",
                self.demand.application,
                reasons(&refused)
            ));
        }
        Ok(())
    }

    fn job(&self, name: &'a str) -> Job<'a> {
        let snapshot = self.snapshot;
        // A small estate has no roles, so the name can be a group or a device.
        let role = snapshot.roles.get(name);
        let role = role.map_or_else(|| Cow::Owned(Role::new(name)), Cow::Borrowed);
        let is_device = snapshot
            .device(name)
            .is_some_and(|device| snapshot.name(device) == name);
        let is_gtm_group = !is_device && snapshot.gtm.all.iter().any(|unit| unit.name == name);
        let configures = role.configures.known().copied().unwrap_or(if is_gtm_group {
            Configures::Gtm
        } else {
            Configures::Ltm
        });
        let (devices, before) = self.open(name);
        Job {
            name,
            role,
            configures,
            is_entry: configures == Configures::Ltm && self.is_entry(name),
            needs: self.demand.needs.get(name),
            devices,
            before,
        }
    }

    /// Clients arrive at the first role that has virtual servers, and at each
    /// role that a DNS answer names.
    fn is_entry(&self, name: &str) -> bool {
        let snapshot = self.snapshot;
        let mut chosen = self.chosen.iter();
        let is_first = !chosen
            .clone()
            .any(|chosen| chosen.configures == Configures::Ltm);
        is_first
            || chosen.any(|dns| {
                let mut links = snapshot.links_between(dns.name, name);
                links.any(|(_, link)| link.carries.known() == Some(&Carries::Dns))
            })
    }

    /// The devices with the labels of the demand, that links reach from the
    /// units of the earlier roles.
    fn open(&self, name: &'a str) -> (Set, Option<&'a str>) {
        let snapshot = self.snapshot;
        let mut devices = snapshot.names[name].clone();
        for (label, value) in &self.demand.labels {
            // If no device of the role has the label, it is not about devices.
            let Some(values) = snapshot.labels.get(label) else {
                continue;
            };
            if values.values().any(|all| all.meets(&devices)) {
                devices = values.get(value).map_or_default(|all| devices.and(all));
            }
        }
        let mut reached: Option<Set> = None;
        let mut before = None;
        for chosen in &self.chosen {
            let from = self.devices_of(chosen);
            if let Some(found) = snapshot.reach(&from, chosen.name, name) {
                reached.get_or_insert_default().extend(&found);
                before = Some(chosen.name);
            }
        }
        if let Some(reached) = reached {
            devices = devices.and(&reached);
        }
        (devices, before)
    }

    fn devices_of(&self, chosen: &Chosen) -> Set {
        let units = &self.snapshot.units(chosen.configures).all;
        let devices = chosen
            .units
            .iter()
            .flat_map(|(unit, _)| &units[*unit].devices);
        devices.copied().collect()
    }

    /// Takes units from a lot. Returns why other units were not possible.
    fn take(&mut self, job: &Job<'a>, lot: Lot<'a>) -> Result<Vec<String>, Error> {
        let units = &self.snapshot.units(job.configures).all;
        let mut refused = lot.refused;
        let mut spread = HashMap::new();
        let mut taken = 0;
        for candidate in lot.candidates {
            if lot.count == Some(taken) {
                break;
            }
            let members = &units[candidate.unit];
            let values = job.role.spread.text().map_or_default(|label| {
                self.snapshot.values(label, members.devices.iter().copied())
            });
            let other = values
                .iter()
                .find_map(|value| Some((value, spread.get(value)?)));
            if let (Some((value, other)), Some(label)) = (other, job.role.spread.text()) {
                refused.push(format!("{}: {other} uses {label} {value}", members.name));
                continue;
            }
            if !candidate.has_application
                && !self.uses(candidate.unit)
                && let Err(reason) = self.spend(job, members)
            {
                refused.push(reason);
                continue;
            }
            spread.extend(values.into_iter().map(|value| (value, &members.name)));
            taken += 1;
            self.add(job, candidate, lot.address);
        }
        if let Some(count) = lot.count.filter(|count| taken < *count) {
            let (units, taken) = match (count, taken) {
                (1, _) => ("1 unit".to_owned(), "none is".to_owned()),
                (_, 0) => (format!("{count} units"), "none is".to_owned()),
                (_, 1) => (format!("{count} units"), "only 1 is".to_owned()),
                _ => (format!("{count} units"), format!("only {taken} are")),
            };
            return Error::invalid(format!(
                "{} must have {units} with the role {}{}, and {taken} possible{}",
                self.demand.application,
                job.name,
                lot.part.map_or_default(|part| format!(" in {part}")),
                reasons(&refused)
            ));
        }
        Ok(if lot.count == Some(0) {
            Vec::new()
        } else {
            refused
        })
    }

    /// Returns true if the role has the unit, for another address or part.
    fn uses(&self, unit: usize) -> bool {
        let chosen = self.chosen.last();
        chosen.is_some_and(|chosen| chosen.units.iter().any(|(other, _)| *other == unit))
    }

    /// Takes the capacity from the limits that devices share, or says which
    /// limit is too small.
    fn spend(&mut self, job: &Job<'a>, members: &Members) -> Result<(), String> {
        let snapshot = self.snapshot;
        let mut all = Vec::new();
        for (index, limit) in snapshot.limits.iter().enumerate() {
            let Some(most) = limit.item.amounts.known() else {
                continue;
            };
            for value in snapshot.shares(limit, &members.devices) {
                for (amount, want) in job.needs.into_iter().flatten() {
                    let Some(most) = most.get(amount) else {
                        continue;
                    };
                    let spent = self
                        .spent
                        .entry((index, value, amount))
                        .or_insert_with(|| snapshot.used(limit, value, amount));
                    let left = most.saturating_sub(*spent);
                    if left < *want {
                        let place = limit
                            .item
                            .per
                            .text()
                            .map_or_default(|label| format!(" on {label} {value}"));
                        let Members { name, .. } = members;
                        let limit = &limit.item.name;
                        return Err(format!(
                            "{name}: limit {limit} leaves {left} {amount}{place}"
                        ));
                    }
                    all.push(((index, value, amount.as_str()), *want));
                }
            }
        }
        for (share, want) in all {
            *self.spent.entry(share).or_default() += want;
        }
        Ok(())
    }

    fn add(&mut self, job: &Job<'a>, candidate: Candidate, address: Option<IpAddr>) {
        let snapshot = self.snapshot;
        let members = &snapshot.units(job.configures).all[candidate.unit];
        let unit = self.unit(job, members, candidate.own, address);
        let Some(chosen) = self.chosen.last_mut() else {
            return;
        };
        let mut units = chosen.units.iter_mut();
        if let Some((_, unit)) = units.find(|(other, _)| *other == candidate.unit) {
            unit.addresses
                .extend(address.filter(|address| !unit.addresses.contains(address)));
            return;
        }
        if job.role.address.is_some() && candidate.own.is_none() {
            self.placement.unaddressed.push(members.name.clone());
        }
        chosen.units.push((candidate.unit, unit));
        if chosen.is_writable
            && members
                .devices
                .iter()
                .all(|device| snapshot.is_bigip(*device))
        {
            let (kind, word) = match job.configures {
                Configures::Ltm => (AuthorityKind::Ltm, "ltm"),
                Configures::Gtm => (AuthorityKind::Dns, "dns"),
            };
            for (mut name, authority) in snapshot.authorities(members, kind) {
                // One device can have both sorts of configuration.
                let other = self.placement.authorities.get(&name);
                if other.is_some_and(|other| other.kind != kind) {
                    name = format!("{name}/{word}");
                }
                self.placement.authorities.insert(name, authority);
            }
        }
    }

    fn unit(
        &self,
        job: &Job,
        members: &Members,
        own: Option<IpAddr>,
        address: Option<IpAddr>,
    ) -> Unit {
        let Self {
            snapshot, demand, ..
        } = self;
        let role = job.role.as_ref();
        let first = members.devices[0];
        let space = role.space.text();
        let by_host = snapshot.links.iter().any(|link| {
            let ends = [&link.from, &link.to];
            link.by.known() == Some(&LinkBy::Host)
                && ends.iter().any(|end| snapshot.is_end(end, job.name))
        });
        let snats = snapshot
            .snats
            .iter()
            .filter(|snat| snat.applies_to(&members.devices));
        let here = space.or_else(|| snapshot.home(first));
        Unit {
            addresses: if role.address.is_some() {
                own.into_iter().collect()
            } else if address.is_none() && job.is_entry {
                demand.addresses.clone()
            } else {
                address.into_iter().collect()
            },
            hosts: if by_host {
                demand.hosts.clone()
            } else {
                Vec::new()
            },
            tls: role.tls.known().copied().unwrap_or_default(),
            sources: snats
                .flat_map(|snat| snat.item.to.list())
                .map(|to| snapshot.source_range(here, *to))
                .collect(),
            folder: role.folder.text().map(str::to_owned),
            management: role.management.known().copied().unwrap_or_default(),
            space: space.map(str::to_owned),
            route_domain: space.and_then(|space| snapshot.route_domain(first, space)),
            ..snapshot.unit(members, &demand.application)
        }
    }

    fn nothing(&self, job: &Job) -> Error {
        let Demand {
            application,
            labels,
            ..
        } = self.demand;
        Error::Invalid(if let Some(before) = job.before {
            format!(
                "no unit with the role {} has a link from the {before} units of {application}",
                job.name
            )
        } else {
            let labels = labels
                .iter()
                .map(|(label, value)| format!(" with {label} {value}"));
            format!(
                "no unit has the role {}{}",
                job.name,
                labels.collect::<String>()
            )
        })
    }
}

fn reasons(refused: &[String]) -> String {
    let more = match refused.len() {
        0 => return String::new(),
        all if all > REASONS => format!(", and {} more", all - REASONS),
        _ => String::new(),
    };
    let first: Vec<_> = refused.iter().take(REASONS).map(String::as_str).collect();
    format!(": {}{more}", first.join(", "))
}

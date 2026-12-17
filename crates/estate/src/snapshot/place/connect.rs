// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What the selected units do together: who sends traffic to whom, in which order
//! they change, and what DNS answers.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use super::{super::DEFAULT_SPACE, Placer};
use crate::{Advertise, Configures, DnsAnswer, Error, Placement, field::Known};

impl Placer<'_> {
    /// Finds which units send traffic to which others.
    pub(super) fn connect(&mut self) {
        let snapshot = self.snapshot;
        for index in 0..self.chosen.len() {
            let (before, after) = self.chosen.split_at_mut(index + 1);
            let from = &mut before[index];
            for to in after {
                let mut links = snapshot.links_between(from.name, to.name);
                let same_address = links.any(|(_, link)| link.same_address);
                for (unit, from_unit) in &mut from.units {
                    let devices = &snapshot.units(from.configures).all[*unit].devices;
                    let devices = devices.iter().copied().collect();
                    let Some(found) = snapshot.reach(&devices, from.name, to.name) else {
                        break;
                    };
                    let ends = &snapshot.units(to.configures).all;
                    let mut names = Vec::new();
                    for (end, unit) in &mut to.units {
                        if !ends[*end]
                            .devices
                            .iter()
                            .any(|device| found.contains(*device))
                        {
                            continue;
                        }
                        names.push(unit.name.clone());
                        for address in from_unit.addresses.iter().filter(|_| same_address) {
                            if !unit.addresses.contains(address) {
                                unit.addresses.push(*address);
                            }
                        }
                    }
                    from_unit.reaches.insert(to.name.to_owned(), names);
                }
            }
        }
    }

    /// Puts the units in waves. Traffic must not arrive at a unit before the
    /// units behind it are ready, so the last role is first.
    pub(super) fn order(&mut self) {
        let snapshot = self.snapshot;
        let mut done = BTreeSet::new();
        for chosen in self.chosen.iter().rev().filter(|chosen| chosen.is_writable) {
            let units = &snapshot.units(chosen.configures).all;
            let mut waves: Vec<Wave> = Vec::new();
            for (index, unit) in &chosen.units {
                let devices = &units[*index].devices;
                // A device with two roles gets one change for both.
                let is_bigip = devices.iter().all(|device| snapshot.is_bigip(*device));
                if !is_bigip || !done.insert(&unit.name) {
                    continue;
                }
                let mut shares = Vec::new();
                for (index, limit) in snapshot.limits.iter().enumerate() {
                    let amounts = limit.item.amounts.known();
                    if let Some(most) = amounts.and_then(|amounts| amounts.get("changes")) {
                        let values = snapshot.shares(limit, devices).into_iter();
                        shares.extend(values.map(|value| ((index, value), *most)));
                    }
                }
                let mut open = waves.iter_mut();
                match open.find(|wave| wave.has_space(&shares)) {
                    Some(wave) => wave.add(&unit.name, &shares),
                    None => waves.push(Wave::new(&unit.name, &shares)),
                }
            }
            self.placement
                .waves
                .extend(waves.into_iter().map(|wave| wave.units));
        }
    }

    /// Adds what the units advertise and what DNS answers.
    pub(super) fn finish(mut self) -> Result<Placement, Error> {
        for chosen in &mut self.chosen {
            let routes = self.snapshot.routes.iter().filter(|route| {
                route.advertise.known() == Some(&Advertise::Address)
                    && route.via.list().iter().any(|via| via == chosen.name)
            });
            for (_, unit) in &mut chosen.units {
                if !self.demand.is_drained(unit) {
                    let has_route = |at: &IpAddr| routes.clone().any(|route| route.to.contains(at));
                    unit.advertises = unit.addresses.iter().copied().filter(has_route).collect();
                }
            }
        }
        self.answer()?;
        let roles = self.chosen.into_iter().map(|chosen| {
            let units = chosen.units.into_iter().map(|(_, unit)| unit);
            (chosen.name.to_owned(), units.collect())
        });
        self.placement.roles = roles.collect();
        Ok(self.placement)
    }

    /// Finds the address that clients use for each address, and gives both to
    /// DNS.
    fn answer(&mut self) -> Result<(), Error> {
        let Self {
            snapshot,
            demand,
            chosen,
            ..
        } = self;
        let clients = snapshot.clients(&demand.hosts);
        let has_dns = chosen
            .iter()
            .any(|chosen| chosen.configures == Configures::Gtm);
        let has_entry = chosen.iter().any(|chosen| chosen.is_entry);
        let mut serves = demand.drain.is_empty() || !has_entry;
        let mut answers = Vec::new();
        for entry in chosen.iter_mut().filter(|chosen| chosen.is_entry) {
            for (index, unit) in &mut entry.units {
                let device = snapshot.units(entry.configures).all[*index].devices[0];
                let space = unit.space.as_deref().or_else(|| snapshot.home(device));
                let space = space.unwrap_or(DEFAULT_SPACE);
                let is_translated = snapshot.is_translated(space, clients);
                let enabled = !demand.is_drained(unit);
                serves |= enabled;
                for address in &unit.addresses {
                    if !is_translated {
                        add_answer(&mut answers, *address, None, &unit.name, enabled);
                        continue;
                    }
                    let mut outside: Vec<IpAddr> = Vec::new();
                    for at in snapshot.publish(space, *address, clients)? {
                        if !outside.contains(&at.address) {
                            outside.push(at.address);
                            add_answer(
                                &mut answers,
                                at.address,
                                Some(*address),
                                &unit.name,
                                enabled,
                            );
                        }
                    }
                    if !outside.is_empty() {
                        unit.published.insert(*address, outside);
                    } else if has_dns {
                        return Error::invalid(format!(
                            "no translation gives {address} an address in {clients} ({})",
                            unit.name
                        ));
                    }
                }
            }
        }
        if !serves {
            return Error::invalid(format!(
                "no unit can serve {} after the drain of {}",
                demand.application,
                demand.drain.join(", ")
            ));
        }
        for dns in chosen
            .iter_mut()
            .filter(|chosen| chosen.configures == Configures::Gtm)
        {
            for (_, unit) in &mut dns.units {
                unit.answers.clone_from(&answers);
            }
        }
        Ok(())
    }
}

/// Adds one address of one unit. DNS gives an address while one of its units can
/// serve.
fn add_answer(
    answers: &mut Vec<DnsAnswer>,
    address: IpAddr,
    translation: Option<IpAddr>,
    unit: &str,
    enabled: bool,
) {
    let same =
        |answer: &&mut DnsAnswer| answer.address == address && answer.translation == translation;
    match answers.iter_mut().find(same) {
        None => answers.push(DnsAnswer {
            address,
            translation,
            units: vec![unit.to_owned()],
            enabled,
        }),
        Some(answer) if answer.enabled == enabled => answer.units.push(unit.to_owned()),
        Some(answer) if enabled => {
            answer.enabled = true;
            answer.units = vec![unit.to_owned()];
        }
        Some(_) => {}
    }
}

/// One value of the label of a limit.
type Share<'a> = (usize, &'a str);

/// Units that can change at the same time.
struct Wave<'a> {
    units: Vec<String>,
    used: BTreeMap<Share<'a>, u64>,
}

impl<'a> Wave<'a> {
    fn new(unit: &str, shares: &[(Share<'a>, u64)]) -> Self {
        let mut wave = Self {
            units: Vec::new(),
            used: BTreeMap::new(),
        };
        wave.add(unit, shares);
        wave
    }

    fn has_space(&self, shares: &[(Share<'a>, u64)]) -> bool {
        let used = |share| self.used.get(share).copied().unwrap_or(0);
        shares.iter().all(|(share, most)| used(share) < *most)
    }

    fn add(&mut self, unit: &str, shares: &[(Share<'a>, u64)]) {
        self.units.push(unit.to_owned());
        for (share, _) in shares {
            *self.used.entry(*share).or_default() += 1;
        }
    }
}

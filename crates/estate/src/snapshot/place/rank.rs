// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The units that are possible for each part of a role, the best first.

use std::{collections::BTreeSet, net::IpAddr};

use sha2::{Digest, Sha256};

use super::{Job, Placer, Set};
use crate::{Correction, Demand, Error, Field, Part, Role, RoleBy, Route, field::Known};

/// The possible units of one part, for one address if the role selects by
/// address.
pub(super) struct Lot<'a> {
    pub(super) part: Option<&'a str>,
    pub(super) address: Option<IpAddr>,
    pub(super) count: Option<usize>,
    /// The best first.
    pub(super) candidates: Vec<Candidate>,
    /// A unit has the address now, so no other unit is possible.
    pub(super) is_held: bool,
    /// Why other units are not possible.
    pub(super) refused: Vec<String>,
}

#[derive(Clone, Copy)]
pub(super) struct Candidate {
    pub(super) unit: usize,
    /// The address that the application has on this unit.
    pub(super) own: Option<IpAddr>,
    /// The unit had the application before, so it does not need more capacity.
    pub(super) has_application: bool,
}

impl<'a> Placer<'a> {
    /// One lot for each part, and for each address if the role selects by
    /// address.
    pub(super) fn lots(&self, job: &Job<'a>) -> Result<Vec<Lot<'a>>, Error> {
        let Demand {
            application,
            addresses,
            labels,
            ..
        } = self.demand;
        let addresses: Vec<_> = match job.role.by.known() {
            Some(RoleBy::Address) if addresses.is_empty() => {
                return Error::invalid(format!(
                    "{application} gives no address, and the role {} selects by address",
                    job.name
                ));
            }
            Some(RoleBy::Address) => addresses.iter().copied().map(Some).collect(),
            Some(RoleBy::Label(label)) if !labels.contains_key(label) => {
                return Error::invalid(format!(
                    "{application} gives no {label}, and the role {} selects by {label}",
                    job.name
                ));
            }
            None | Some(RoleBy::Application | RoleBy::Label(_)) => vec![None],
        };
        let routes = self.routes(job, addresses.iter().flatten())?;
        let mut lots = Vec::new();
        for (part, devices) in self.parts(job) {
            for address in &addresses {
                let devices = match address {
                    Some(address) if !routes.is_empty() => self.routed(&devices, &routes, *address),
                    _ => devices.clone(),
                };
                if !devices.is_empty() {
                    lots.push(self.lot(job, part, *address, &devices)?);
                }
            }
        }
        // The order depends on these answers, and `choose` gets the order.
        self.snapshot.answers.settle()?;
        Ok(lots)
    }

    fn parts(&self, job: &Job<'a>) -> Vec<(Option<&'a str>, Set)> {
        let Some(label) = job.role.per.as_ref().and_then(Field::value) else {
            return vec![(None, job.devices.clone())];
        };
        let values = self.snapshot.labels.get(label).into_iter().flatten();
        values
            .map(|(value, devices)| (Some(value.as_str()), devices.and(&job.devices)))
            .collect()
    }

    /// The routes to the role. They say in which parts an address exists.
    fn routes<'b>(
        &self,
        job: &Job,
        mut addresses: impl Iterator<Item = &'b IpAddr>,
    ) -> Result<Vec<&'a Route>, Error> {
        let via = |route: &&Route| route.via.list().iter().any(|via| via == job.name);
        let routes: Vec<_> = self.snapshot.routes.iter().filter(via).collect();
        let has_route = |address: &IpAddr| routes.iter().any(|route| route.to.contains(address));
        match addresses.find(|address| !routes.is_empty() && !has_route(address)) {
            Some(address) => {
                Error::invalid(format!("no route sends {address} to the role {}", job.name))
            }
            None => Ok(routes),
        }
    }

    fn routed(&self, devices: &Set, routes: &[&Route], address: IpAddr) -> Set {
        let mut here = Set::default();
        for route in routes.iter().filter(|route| route.to.contains(&address)) {
            here.extend(
                &self
                    .snapshot
                    .with_labels(devices.clone(), route.within.known()),
            );
        }
        here
    }

    fn lot(
        &self,
        job: &Job<'a>,
        part: Option<&'a str>,
        address: Option<IpAddr>,
        devices: &Set,
    ) -> Result<Lot<'a>, Error> {
        let units = self.snapshot.units(job.configures);
        let mut possible: BTreeSet<_> = devices.iter().map(|device| units.of[device]).collect();
        let mut lot = Lot {
            part,
            address,
            count: self.count(job, part, address)?,
            candidates: Vec::new(),
            is_held: false,
            refused: Vec::new(),
        };
        if let Some(address) = address {
            let holders = self.snapshot.holders(address);
            let has = |unit: &usize| {
                let mut devices = units.all[*unit].devices.iter();
                devices.any(|device| holders.contains(*device))
            };
            if let Some(holder) = possible.iter().copied().find(has) {
                lot.is_held = true;
                lot.refused
                    .push(format!("{} has {address}", units.all[holder].name));
                possible.retain(has);
            }
        }
        let mut ranks = Vec::new();
        for index in possible {
            match self.rank(job, index, address)? {
                Ok(rank) => ranks.push(rank),
                Err(reason) => lot.refused.push(reason),
            }
        }
        ranks.sort_by(|a, b| b.compare(a));
        lot.candidates = ranks.into_iter().map(|rank| rank.candidate).collect();
        Ok(lot)
    }

    fn part(&self, job: &Job, part: Option<&str>, address: Option<IpAddr>) -> Part {
        Part {
            application: self.demand.application.clone(),
            role: job.name.to_owned(),
            part: part.map(str::to_owned),
            address,
            labels: self.demand.labels.clone(),
            count: None,
            units: Vec::new(),
        }
    }

    fn count(
        &self,
        job: &Job,
        part: Option<&str>,
        address: Option<IpAddr>,
    ) -> Result<Option<usize>, Error> {
        let count = match &job.role.count {
            None => address.map(|_| 1),
            Some(Field::Value(count)) => Some(*count),
            Some(Field::Call(call)) => {
                let part = self.part(job, part, address);
                self.snapshot.answers.ask("role count", call, &part)?
            }
        };
        if address.is_some() && count > Some(1) {
            return Error::invalid(format!(
                "the role {} selects by address, so its count cannot be more than 1",
                job.name
            ));
        }
        Ok(count.map(|count| count as usize))
    }

    /// The inner error is the reason why the unit is not possible.
    fn rank(
        &self,
        job: &Job,
        index: usize,
        address: Option<IpAddr>,
    ) -> Result<Result<Rank, String>, Error> {
        let Self {
            snapshot, demand, ..
        } = self;
        let Role {
            address: own,
            prefer,
            ..
        } = job.role.as_ref();
        let members = &snapshot.units(job.configures).all[index];
        let name = &members.name;
        if demand.avoid.contains(name) {
            return Ok(Err(format!("{name}: the planner excludes it")));
        }
        // Most roles need no facts from their units, and there can be thousands.
        let unit = || snapshot.unit(members, &demand.application);
        let own = match own {
            Some(call) => snapshot
                .answers
                .ask::<Option<IpAddr>>("role address", call, &unit())?
                .flatten(),
            None => None,
        };
        let is_kept = demand.keep.contains(name);
        let has_application = own.is_some() || is_kept;
        if !has_application && let Some(needs) = job.needs {
            let free = unit().free;
            let free = |amount| free.get(amount).copied().unwrap_or(0);
            if let Some((amount, want)) = needs.iter().find(|(amount, want)| free(*amount) < **want)
            {
                return Ok(Err(format!("{name}: {} {amount} of {want}", free(amount))));
            }
        }
        let score = match prefer {
            Some(call) => snapshot
                .answers
                .ask::<Option<f64>>("role prefer", call, &unit())?
                .flatten()
                .unwrap_or(0.0),
            None => 0.0,
        };
        // All applications on an address must come to the same unit.
        let subject = address.map_or_else(|| demand.application.clone(), |at| at.to_string());
        Ok(Ok(Rank {
            has_own: own.is_some(),
            is_kept,
            score,
            digest: Sha256::digest(format!("{subject}\0{}\0{name}", job.name)).into(),
            candidate: Candidate {
                unit: index,
                own,
                has_application,
            },
        }))
    }

    /// Lets the user select the units.
    pub(super) fn choose(&mut self, job: &Job, lot: &mut Lot) -> Result<(), Error> {
        let (Some(call), false) = (&job.role.choose, lot.candidates.is_empty()) else {
            return Ok(());
        };
        let snapshot = self.snapshot;
        let units = &snapshot.units(job.configures).all;
        let application = &self.demand.application;
        let candidates = lot.candidates.iter();
        let part = Part {
            count: lot.count,
            units: candidates
                .map(|candidate| snapshot.unit(&units[candidate.unit], application))
                .collect(),
            ..self.part(job, lot.part, lot.address)
        };
        let answer = snapshot
            .answers
            .ask::<Option<Vec<String>>>("role choose", call, &part)?;
        let Some(names) = answer.flatten() else {
            return Ok(());
        };
        if let (true, Some(address)) = (lot.is_held, lot.address) {
            let correct = &units[lot.candidates[0].unit].name;
            if let Some(returned) = names.first().filter(|returned| *returned != correct) {
                self.placement.corrections.push(Correction {
                    function: call.name().to_owned(),
                    address,
                    part: lot.part.map(str::to_owned),
                    returned: returned.clone(),
                    correct: correct.clone(),
                });
            }
            return Ok(());
        }
        let candidates = std::mem::take(&mut lot.candidates);
        for name in names {
            let mut candidates = candidates.iter();
            if let Some(candidate) = candidates.find(|one| units[one.unit].name == name) {
                lot.candidates.push(*candidate);
            } else {
                let reason = format!("{} returned it, and it is not possible", call.name());
                lot.refused.push(format!("{name}: {reason}"));
            }
        }
        Ok(())
    }
}

/// The order of the candidates. A digest decides if all else is equal, so each
/// application gets its own set of units, and always the same set.
struct Rank {
    has_own: bool,
    is_kept: bool,
    score: f64,
    digest: [u8; 32],
    candidate: Candidate,
}

impl Rank {
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        (self.has_own, self.is_kept)
            .cmp(&(other.has_own, other.is_kept))
            .then(self.score.total_cmp(&other.score))
            .then_with(|| self.digest.cmp(&other.digest))
    }
}

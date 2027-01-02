// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A device with more than one driver, as layers.md "One object across
//! drivers" specifies.
//!
//! The program gives the drivers of a device in order. For a read, the first driver that
//! answers gives the batch; the adaptor uses the next driver only after a
//! failure with `NotSent`. A field that the driver does not give comes from
//! the next driver that gives it, and so does an object of a kind that the
//! driver cannot reach, such as `zonerunner/view` over REST.
//!
//! For a write, the first codec in the order that can carry a group of
//! objects writes the group: its routes send the units, and the capability
//! part of the catalogue has a record for each need. A change that one codec
//! cannot carry runs as ordered groups, each through its own codec, in the
//! order of the operations. Each unit of a group has its readback, so the
//! next group starts only after the device shows the result. The fences are
//! data groups that each driver reads, so at most one attempt commits across
//! drivers.
//!
//! All the drivers must reach one device. The list compares the version, the
//! build and the base MAC that each driver gives, before the second driver is
//! used and before each write. Two that differ are an `integrity` problem. A
//! driver that does not give its base MAC cannot write in a list, and for its
//! reads the version and the build are the only check.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::cycle::Choices;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::{Form, Kind, ObjectRef, Observation};

use crate::appliance::{Capability, capabilities};
use crate::port::{ChangeSet, Outcome, Receipt, Recorder, Step, Transactions, Unit};
use crate::{Batch, DeviceIdentity, ReadPlan, Source};

/// One driver of the device: its name, its source and its codec.
#[derive(Clone)]
pub struct Driver {
    /// The name, such as `rest` or `tmsh`, for provenance and errors.
    pub name: String,
    /// The source, for reads and the identity.
    pub source: Arc<dyn Source>,
    /// The codec, for writes.
    pub transactions: Arc<dyn Transactions>,
}

impl std::fmt::Debug for Driver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Driver")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Driver {
    /// The units of a change, with the name of the driver.
    fn arrange(
        &self,
        baselines: &BTreeMap<ObjectRef, Observation>,
        change: &ChangeSet,
        choices: &Choices,
    ) -> Result<Vec<Unit>, Problem> {
        let mut units = self.transactions.arrange(baselines, change, choices)?;
        for unit in &mut units {
            unit.carried_by(&self.name);
        }
        Ok(units)
    }

    /// The names of the real drivers in it. A codec has the name that the list
    /// gives it.
    fn leaves(&self) -> Vec<String> {
        let leaves = self.transactions.drivers();
        if leaves.is_empty() {
            vec![self.name.clone()]
        } else {
            leaves
        }
    }
}

/// The drivers of one device, in the order that the program gave.
#[derive(Clone)]
pub struct Ordered {
    drivers: Vec<Driver>,
    capabilities: Vec<Capability>,
    statistics: Vec<crate::stats::Route>,
    reached: Arc<Mutex<Reached>>,
}

/// The device that each driver reaches, by the place of the driver.
#[derive(Default)]
struct Reached {
    /// The drivers that gave an answer or carry a write.
    used: BTreeSet<usize>,
    /// The base MAC, or `None` from a driver that cannot give it.
    hardware: BTreeMap<usize, Option<String>>,
}

impl std::fmt::Debug for Ordered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.drivers.iter().map(|d| d.name.as_str()).collect();
        f.debug_struct("Ordered")
            .field("drivers", &names)
            .finish_non_exhaustive()
    }
}

impl Ordered {
    /// The drivers in order, with the capability records of the catalogue.
    ///
    /// # Errors
    /// `invalid` without a driver, or for two drivers with one name.
    pub fn new(drivers: Vec<Driver>) -> Result<Self, Problem> {
        if drivers.is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.adaptor.drivers",
                "a device needs at least one driver",
            ));
        }
        let mut names = BTreeSet::new();
        for name in drivers.iter().flat_map(Driver::leaves) {
            if !names.insert(name.clone()) {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.adaptor.drivers",
                    format!("two drivers of the device have the name {name}"),
                ));
            }
        }
        let statistics = drivers
            .iter()
            .map(|driver| crate::stats::Route::Codec(driver.source.clone()))
            .collect();
        Ok(Self {
            drivers,
            capabilities: capabilities(),
            statistics,
            reached: Arc::default(),
        })
    }

    /// Sets the statistics routes, in order, including any statistics-only driver.
    #[must_use]
    pub fn with_statistics_routes(mut self, routes: Vec<crate::stats::Route>) -> Self {
        self.statistics = routes;
        self
    }

    /// The names of the drivers, in order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.drivers.iter().map(|d| d.name.as_str()).collect()
    }

    fn reached(&self) -> MutexGuard<'_, Reached> {
        self.reached.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn other_device(&self, one: usize, other: usize) -> Problem {
        Problem::new(
            Class::Integrity,
            "bigip.device.identity-changed",
            format!(
                "the {} and {} drivers of the device reach different devices",
                self.drivers[one].name, self.drivers[other].name
            ),
        )
        .operation("adaptor.identity")
    }

    /// Asks these drivers for their hardware. One that does not answer now stays
    /// unknown, and the next use asks it again.
    fn ask_hardware(
        &self,
        call: &Call,
        places: impl IntoIterator<Item = usize>,
    ) -> Result<BTreeMap<usize, Option<String>>, Problem> {
        let mut found = BTreeMap::new();
        for place in places {
            match self.drivers[place].source.hardware(call) {
                Ok(hardware) => {
                    found.insert(place, hardware);
                }
                Err(problem) if ends_the_read(&problem) => return Err(problem),
                Err(problem) if not_sent(&problem) || problem.class.is_transient() => {}
                Err(_) => {
                    found.insert(place, None);
                }
            }
        }
        Ok(found)
    }

    fn compare(&self) -> Result<(), Problem> {
        let mut reached = self.reached();
        let mut known = reached
            .hardware
            .iter()
            .filter_map(|(place, hardware)| Some((*place, hardware.as_ref()?)));
        let Some((first, hardware)) = known.next() else {
            return Ok(());
        };
        let Some((other, _)) = known.find(|(_, other)| *other != hardware) else {
            return Ok(());
        };
        reached.hardware.clear();
        Err(self.other_device(first, other))
    }

    /// Notes the use of a driver, and compares its device with the devices of
    /// the others in use.
    fn using(&self, call: &Call, place: usize) -> Result<(), Problem> {
        let ask: Vec<usize> = {
            let mut reached = self.reached();
            reached.used.insert(place);
            if reached.used.len() < 2 {
                return Ok(());
            }
            let known = &reached.hardware;
            let used = reached.used.iter().copied();
            used.filter(|place| !known.contains_key(place)).collect()
        };
        let found = self.ask_hardware(call, ask)?;
        self.reached().hardware.extend(found);
        self.compare()
    }

    /// The driver of a unit, for a write. Each driver in use has to reach the
    /// same device.
    fn writer(&self, call: &Call, unit: &Unit) -> Result<&Driver, Problem> {
        let owner = self.owner(unit)?;
        // An expired password permits no read of the device.
        let first_contact = unit
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::first_contact::KIND);
        if self.drivers.len() < 2 || first_contact {
            return Ok(owner);
        }
        let place = self.drivers.iter().position(|d| std::ptr::eq(d, owner));
        let place = place.unwrap_or_default();
        self.using(call, place)?;
        if !self.reached().hardware.contains_key(&place) {
            let found = self.ask_hardware(call, [place])?;
            self.reached().hardware.extend(found);
            self.compare()?;
        }
        if matches!(self.reached().hardware.get(&place), Some(Some(_))) {
            return Ok(owner);
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.device.identity-unknown",
            format!(
                "the {} driver cannot show which device it reaches: its account sees no device \
                 in the list of /cm device, and no base MAC in /sys hardware to compare with \
                 the other drivers. Use an account that sees one of them, or use only this driver",
                self.driver_of(unit)?
            ),
        )
        .operation("adaptor.identity"))
    }

    /// The answer of the first driver that has one. The next driver is only for
    /// a driver without an answer, or one that `passes` on its problem.
    fn first_given<T>(
        &self,
        call: &Call,
        passes: impl Fn(&Problem) -> bool,
        ask: impl Fn(&dyn Source) -> Result<Option<T>, Problem>,
    ) -> Result<Option<T>, Problem> {
        let mut failure = None;
        for (place, driver) in self.drivers.iter().enumerate() {
            match ask(driver.source.as_ref()) {
                Ok(Some(answer)) => {
                    self.using(call, place)?;
                    return Ok(Some(answer));
                }
                Ok(None) => {}
                Err(problem) if passes(&problem) => failure = failure.or(Some(problem)),
                Err(problem) => return Err(problem),
            }
        }
        failure.map_or(Ok(None), Err)
    }

    /// Reads through one driver only.
    fn read_through(
        &self,
        call: &Call,
        plan: &ReadPlan,
        driver: &Driver,
    ) -> Result<Batch, Problem> {
        let place = self.drivers.iter().position(|d| std::ptr::eq(d, driver));
        self.using(call, place.unwrap_or_default())?;
        driver.source.read(call, plan)
    }

    fn first(&self) -> &Driver {
        &self.drivers[0]
    }

    fn onboarding_driver(&self) -> Option<&Driver> {
        self.drivers
            .iter()
            .find(|driver| driver.source.onboarding().is_some())
    }

    fn tmsh_driver(&self) -> Option<&Driver> {
        self.drivers
            .iter()
            .find(|driver| driver.transactions.shell())
    }

    fn engine_driver(&self) -> Option<&Driver> {
        self.drivers
            .iter()
            .find(|driver| driver.transactions.engines())
    }

    /// The driver that sends the unit: the one that it names, or the first that
    /// knows its route if it names none.
    fn owner(&self, unit: &Unit) -> Result<&Driver, Problem> {
        let Some(name) = &unit.driver else {
            let mut drivers = self.drivers.iter();
            let first = drivers.find(|driver| driver.transactions.owns(unit));
            return Ok(first.unwrap_or(self.first()));
        };
        let mut drivers = self.drivers.iter();
        drivers
            .find(|driver| driver.leaves().contains(name))
            .ok_or_else(|| crate::leaf::missing(name, &Transactions::drivers(self)))
    }

    /// The name of the driver that sends the unit.
    ///
    /// # Errors
    /// `unsupported` if the unit names a driver that the device does not have.
    pub fn driver_of(&self, unit: &Unit) -> Result<String, Problem> {
        let owner = self.owner(unit)?;
        let name = owner.transactions.driver_name(unit);
        Ok(name.unwrap_or_else(|| owner.name.clone()))
    }

    /// True when the catalogue has a record for each need of the unit and of
    /// each unit that it joins. The version and the build are checked by
    /// `qualify`, against the identity of the device.
    fn recorded(&self, unit: &Unit) -> bool {
        unit.needs
            .iter()
            .all(|need| self.capabilities.iter().any(|record| record.covers(need)))
            && unit.joined.iter().all(|u| self.recorded(u))
    }

    /// The units of `change` through one driver, when that driver sends
    /// each unit and, if `strict`, the catalogue records each need.
    fn carry(
        &self,
        index: usize,
        baselines: &BTreeMap<ObjectRef, Observation>,
        change: &ChangeSet,
        choices: &Choices,
        strict: bool,
    ) -> Result<Vec<Unit>, Problem> {
        let driver = &self.drivers[index];
        let units = driver.arrange(baselines, change, choices)?;
        // The first driver that knows a route carries it, whatever its name.
        let owned = |unit: &Unit| {
            let route = Unit {
                driver: None,
                joined: vec![],
                ..unit.clone()
            };
            let mut drivers = self.drivers.iter();
            drivers
                .position(|d| d.transactions.owns(&route))
                .unwrap_or(0)
                == index
        };
        let all = |unit: &Unit| owned(unit) && unit.joined.iter().all(owned);
        if units
            .iter()
            .all(|u| all(u) && (!strict || self.recorded(u)))
        {
            Ok(units)
        } else {
            Err(Problem::new(
                Class::Unsupported,
                "bigip.units.driver",
                format!("the {} driver cannot carry this change", driver.name),
            ))
        }
    }
}

/// The objects that own the operations, in the order of the operations.
fn owners(change: &ChangeSet) -> Vec<ObjectRef> {
    let mut out: Vec<ObjectRef> = Vec::new();
    for op in &change.operations {
        if !out.contains(op.owner()) {
            out.push(op.owner().clone());
        }
    }
    out
}

/// The part of a change set that these objects own.
fn subset(change: &ChangeSet, keys: &[ObjectRef]) -> ChangeSet {
    let chosen: BTreeSet<&ObjectRef> = keys.iter().collect();
    ChangeSet {
        baselines: change
            .baselines
            .iter()
            .filter(|o| chosen.contains(&o.key))
            .cloned()
            .collect(),
        operations: change
            .operations
            .iter()
            .filter(|op| chosen.contains(op.owner()))
            .cloned()
            .collect(),
    }
}

fn tmsh_baseline(kind: &bigip_object::Kind) -> bool {
    bigip_planner::baseline::step::is_step(kind)
        || matches!(
            kind.path().as_str(),
            bigip_planner::baseline::PROVISION
                | bigip_planner::baseline::software::KIND
                | bigip_planner::baseline::software_boot::KIND
                | bigip_planner::baseline::network::KIND
        )
}

fn rest_engine_kind(kind: &bigip_object::Kind) -> bool {
    crate::codec::iapps::is_iapp_kind(kind)
        || kind.path() == bigip_planner::baseline::extensions::KIND
        || kind.path() == bigip_planner::baseline::first_contact::KIND
        || kind.path() == bigip_application::iapps_lx::KIND
        || kind.path() == bigip_planner::as3::KIND
}

/// True when a failure proves that the driver sent nothing, so the next
/// driver can read.
fn not_sent(problem: &Problem) -> bool {
    problem.delivery == Delivery::NotSent && problem.class != Class::Integrity
}

/// True when a failure is about the whole read and not about one driver.
fn ends_the_read(problem: &Problem) -> bool {
    matches!(
        problem.class,
        Class::Integrity | Class::Cancelled | Class::Deadline
    )
}

impl Source for Ordered {
    fn settled(&self) -> bool {
        self.drivers.iter().all(|driver| driver.source.settled())
    }

    fn read_statistics(
        &self,
        call: &Call,
        view: &crate::View,
        kind: &bigip_object::Kind,
    ) -> Result<Option<crate::stats::Joined>, Problem> {
        let mut failure = None;
        for route in &self.statistics {
            match route.read(call, view, kind) {
                Ok(Some(rows)) => return Ok(Some(rows)),
                Ok(None) => {}
                Err(problem) if not_sent(&problem) => failure = failure.or(Some(problem)),
                Err(problem) => return Err(problem),
            }
        }
        failure.map_or(Ok(None), Err)
    }

    fn onboarding(&self) -> Option<&dyn crate::baseline::onboarding::OnboardingSource> {
        self.onboarding_driver()
            .and_then(|driver| driver.source.onboarding())
    }

    fn sees_partition(&self, call: &Call, partition: &str) -> Result<bool, Problem> {
        let sees = self.first_given(call, not_sent, |source| {
            source.sees_partition(call, partition).map(Some)
        });
        Ok(sees?.unwrap_or(true))
    }

    fn folder_owner(&self, call: &Call, folder: &str) -> Result<Option<Box<str>>, Problem> {
        let owner = self.first_given(call, not_sent, |source| {
            source.folder_owner(call, folder).map(Some)
        });
        Ok(owner?.flatten())
    }

    fn as3_partition_owner(&self, call: &Call, partition: &str) -> Result<Option<bool>, Problem> {
        self.first_given(call, not_sent, |source| {
            source.as3_partition_owner(call, partition)
        })
    }

    fn baseline_readiness(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::Readiness>, Problem> {
        self.first_given(
            call,
            |problem| {
                // A restart of the REST service is a reason to ask, so its
                // failure does not hide the answer of the shell.
                not_sent(problem) || problem.class.is_transient()
            },
            |source| source.baseline_readiness(call),
        )
    }

    fn service_states(
        &self,
        call: &Call,
        services: &[crate::baseline::services::Service],
    ) -> Result<Option<crate::baseline::services::Report>, Problem> {
        self.first_given(call, not_sent, |source| {
            source.service_states(call, services)
        })
    }

    fn license_status(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::LicenseStatus>, Problem> {
        self.first_given(call, not_sent, |source| source.license_status(call))
    }

    fn own_fields(
        &self,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Option<std::collections::BTreeSet<Box<str>>>, Problem> {
        self.first_given(call, not_sent, |source| source.own_fields(call, key))
    }

    fn config_sync_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::GroupStatus>, Problem> {
        self.first_given(call, not_sent, |source| {
            source.config_sync_group(call, group)
        })
    }

    fn waf_sync_groups(
        &self,
        call: &Call,
    ) -> Result<Option<std::collections::BTreeSet<String>>, Problem> {
        self.first_given(
            call,
            |problem| !ends_the_read(problem),
            |source| source.waf_sync_groups(call),
        )
    }

    fn traffic_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::TrafficStatus>, Problem> {
        self.first_given(call, not_sent, |source| source.traffic_group(call, group))
    }

    fn persistence_count(
        &self,
        call: &Call,
        query: &crate::stats::persistence::PersistenceQuery,
    ) -> Result<Option<crate::stats::persistence::PersistenceCount>, Problem> {
        self.first_given(call, not_sent, |source| {
            source.persistence_count(call, query)
        })
    }

    fn config_sync_writer(&self) -> Option<&dyn crate::baseline::ha::GroupWriter> {
        self.drivers
            .iter()
            .find_map(|driver| driver.source.config_sync_writer())
    }

    /// The identity of the device through each driver that answers. Two
    /// drivers that give different identities are not one device.
    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        let mut found: Vec<(usize, DeviceIdentity)> = vec![];
        let mut failure = None;
        for (place, driver) in self.drivers.iter().enumerate() {
            match driver.source.identity(call) {
                Ok(identity) => match found.first() {
                    Some((first, known)) if *known != identity => {
                        return Err(self.other_device(*first, place));
                    }
                    _ => found.push((place, identity)),
                },
                Err(problem) if not_sent(&problem) => failure = failure.or(Some(problem)),
                Err(problem) => return Err(problem),
            }
        }
        let hardware = if found.len() > 1 {
            self.ask_hardware(call, found.iter().map(|(place, _)| *place))?
        } else {
            BTreeMap::new()
        };
        self.reached().hardware = hardware;
        self.compare()?;
        match (found.into_iter().next(), failure) {
            (Some((_, identity)), _) => Ok(identity),
            (None, Some(problem)) => Err(problem),
            (None, None) => unreachable!("a device has at least one driver"),
        }
    }

    fn hardware(&self, call: &Call) -> Result<Option<String>, Problem> {
        self.first_given(call, not_sent, |source| source.hardware(call))
    }

    fn names(&self, call: &Call, kind: &Kind) -> Result<Option<Vec<ObjectRef>>, Problem> {
        self.first_given(call, not_sent, |source| source.names(call, kind))
    }

    /// The batch of the first driver that answers. The fields that it does
    /// not give come from the next driver that gives them, for the same
    /// object.
    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        // Provisioning uses the tmsh write route's snapshot, including for a
        // fresh qualification in an adaptor whose first driver is REST.
        if plan.kinds.is_empty()
            && !plan.names.is_empty()
            && plan.names.iter().all(|key| tmsh_baseline(&key.kind))
            && let Some(driver) = self.tmsh_driver()
        {
            return self.read_through(call, plan, driver);
        }
        if plan.kinds.is_empty()
            && !plan.names.is_empty()
            && plan
                .names
                .iter()
                .all(|key| key.kind.path() == bigip_planner::baseline::onboarding::KIND)
            && let Some(driver) = self.onboarding_driver()
        {
            return self.read_through(call, plan, driver);
        }
        if (!plan.names.is_empty() || !plan.kinds.is_empty())
            && plan.names.iter().all(|key| rest_engine_kind(&key.kind))
            && plan.kinds.iter().all(rest_engine_kind)
            && let Some(driver) = self.engine_driver()
        {
            return self.read_through(call, plan, driver);
        }
        let mut batch = None;
        let mut next = self.drivers.len();
        for (index, driver) in self.drivers.iter().enumerate() {
            match driver.source.read(call, plan) {
                Ok(read) => {
                    self.using(call, index)?;
                    batch = Some(read);
                    next = index + 1;
                    break;
                }
                Err(problem) if not_sent(&problem) && index + 1 < self.drivers.len() => {}
                Err(problem) => return Err(problem),
            }
        }
        let mut batch = batch.expect("the loop returns or reads");
        for (place, driver) in self.drivers.iter().enumerate().skip(next) {
            let wanted: Vec<ObjectRef> = batch
                .inputs
                .iter()
                .filter(|n| !n.input.not_given.is_empty())
                .filter_map(crate::key_of)
                .collect();
            if wanted.is_empty() {
                break;
            }
            self.using(call, place)?;
            let read = |names: Vec<ObjectRef>| {
                let more = ReadPlan {
                    names,
                    kinds: BTreeSet::new(),
                    last: plan.last,
                };
                driver.source.read(call, &more)
            };
            // The first driver gave each object, so a failure leaves only the
            // extra fields unread. One object that the driver refuses does not
            // hide the fields of another.
            let mut left = vec![wanted];
            while let Some(names) = left.pop() {
                match read(names.clone()) {
                    Ok(other) => {
                        join(&mut batch, &other);
                        batch.joined.others.push(other);
                    }
                    Err(problem) if ends_the_read(&problem) => return Err(problem),
                    Err(problem)
                        if names.len() > 1
                            && matches!(problem.class, Class::Refused | Class::Denied) =>
                    {
                        left.extend(names.into_iter().map(|name| vec![name]));
                    }
                    Err(problem) => {
                        let why = format!("the {} driver: {problem}", driver.name);
                        let failed = &mut batch.joined.failed;
                        failed.extend(names.into_iter().map(|name| (name, why.clone())));
                    }
                }
            }
        }
        for (place, driver) in self.drivers.iter().enumerate().skip(next) {
            for more in unread_plans(&batch, plan.last) {
                self.using(call, place)?;
                match driver.source.read(call, &more) {
                    Ok(other) => answer(&mut batch, &more, other),
                    Err(problem)
                        if not_sent(&problem)
                            || matches!(problem.class, Class::Refused | Class::Denied) =>
                    {
                        note(&mut batch, &more, &problem);
                    }
                    Err(problem) => return Err(problem),
                }
            }
        }
        Ok(batch)
    }
}

/// A plan for each module of what the batch left unread, so that a module that
/// the next driver refuses does not hide another.
fn unread_plans(batch: &Batch, last: bool) -> Vec<ReadPlan> {
    let unread = &batch.joined.unread;
    let module = |kind: &Kind| kind.as_str().split(' ').next().map(str::to_owned);
    let mut plans: BTreeMap<Option<String>, ReadPlan> = BTreeMap::new();
    for key in unread.names.keys() {
        let plan = plans.entry(module(&key.kind)).or_default();
        plan.names.push(key.clone());
    }
    for kind in unread.kinds.keys() {
        let plan = plans.entry(module(kind)).or_default();
        plan.kinds.insert(kind.clone());
    }
    plans
        .into_values()
        .map(|plan| ReadPlan { last, ..plan })
        .collect()
}

/// Takes the answer of the next driver for what the batch left unread.
fn answer(batch: &mut Batch, asked: &ReadPlan, other: Batch) {
    let left = other.joined.unread;
    let unread = &mut batch.joined.unread;
    unread
        .names
        .retain(|key, _| !asked.names.contains(key) || left.names.contains_key(key));
    unread
        .kinds
        .retain(|kind, _| !asked.kinds.contains(kind) || left.kinds.contains_key(kind));
    let given = other.inputs.iter().filter_map(crate::key_of);
    for key in given.chain(other.absent.iter().cloned()) {
        batch.joined.objects.insert(key, other.source.clone());
    }
    batch.inputs.extend(other.inputs);
    batch.absent.extend(other.absent);
    batch.epochs.extend(other.epochs);
    batch.activations.extend(other.activations);
    batch.complete &= other.complete;
    batch.supplied &= other.supplied;
}

/// Gives what stays unread the problem of the driver that was asked last.
fn note(batch: &mut Batch, asked: &ReadPlan, problem: &Problem) {
    let unread = &mut batch.joined.unread;
    for key in &asked.names {
        unread.names.insert(key.clone(), problem.clone());
    }
    for kind in &asked.kinds {
        unread.kinds.insert(kind.clone(), problem.clone());
    }
}

/// Fills each field that `batch` does not give from `other`, for the same
/// object, and records the driver of each such field.
fn join(batch: &mut Batch, other: &Batch) {
    for (key, activation) in &other.activations {
        let activations = &mut batch.activations;
        activations
            .entry(key.clone())
            .or_insert_with(|| activation.clone());
    }
    for native in &mut batch.inputs {
        let Some(found) = other
            .inputs
            .iter()
            .find(|o| o.input.kind == native.input.kind && o.input.name == native.input.name)
        else {
            continue;
        };
        let known = crate::schema().get(&native.input.kind);
        let missing: Vec<Box<str>> = native.input.not_given.iter().cloned().collect();
        for field in missing {
            let from = &found.input;
            // A field that the driver knows and leaves out is not set.
            let mut given = !from.not_given.contains(&field);
            if let Some(word) = from.words.get(&field) {
                native.input.words.insert(field.clone(), word.clone());
                given = true;
            }
            if let Some(list) = from.lists.get(&field) {
                native.input.lists.insert(field.clone(), list.clone());
                given = true;
            }
            if let Some(count) = from.collections.get(&field) {
                native.input.collections.insert(field.clone(), *count);
                given = true;
            }
            if given {
                if let Some(Form::Parts(kind)) = known
                    .and_then(|known| known.get(&field))
                    .map(|field| &field.form)
                {
                    let entries = from.parts.iter().filter(|part| part.kind == *kind);
                    native.input.parts.retain(|part| part.kind != *kind);
                    native.input.parts.extend(entries.cloned());
                }
                native.input.not_given.remove(&field);
                batch
                    .joined
                    .fields
                    .entry(ObjectRef::new(
                        native.input.kind.clone(),
                        native.input.name.as_deref().unwrap_or_default(),
                    ))
                    .or_default()
                    .insert(field, other.source.clone());
            }
        }
    }
}

impl Transactions for Ordered {
    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        self.arrange(&BTreeMap::new(), change, &Choices::default())
    }

    /// The units of the first driver in the order of the drivers that
    /// carries the whole change, so that the change stays one switch. Else
    /// ordered groups: from the first object in the order of the
    /// operations, the first driver that carries it takes each next object
    /// that it can also carry.
    fn arrange(
        &self,
        baselines: &BTreeMap<ObjectRef, Observation>,
        change: &ChangeSet,
        choices: &Choices,
    ) -> Result<Vec<Unit>, Problem> {
        if change
            .operations
            .iter()
            .any(|op| tmsh_baseline(&op.target.kind))
            && let Some(driver) = self.tmsh_driver()
        {
            // Make the native preview even on a build whose capability has
            // not qualified. Appliance::qualify enforces the record.
            return driver.arrange(baselines, change, choices);
        }
        if change
            .operations
            .iter()
            .any(|op| op.target.kind.path() == bigip_planner::baseline::onboarding::KIND)
            && let Some(driver) = self.onboarding_driver()
        {
            return driver.arrange(baselines, change, choices);
        }
        if change
            .operations
            .iter()
            .any(|op| rest_engine_kind(&op.target.kind))
            && let Some(driver) = self.engine_driver()
        {
            return driver.arrange(baselines, change, choices);
        }
        // One driver keeps the whole change in one switch: the first in the
        // order of the drivers that carries it.
        for index in 0..self.drivers.len() {
            if let Ok(units) = self.carry(index, baselines, change, choices, true) {
                return Ok(units);
            }
        }
        let owners = owners(change);
        if owners.is_empty() {
            return self.carry(0, baselines, change, choices, false);
        }
        // The last group gives traffic back to the objects that it used.
        let each = Choices {
            switch_back: BTreeMap::new(),
            ..choices.clone()
        };
        let choices = |end: usize| {
            if end + 1 == owners.len() {
                choices
            } else {
                &each
            }
        };
        let mut out = Vec::new();
        let mut start = 0;
        while start < owners.len() {
            let mut group = None;
            'drivers: for index in 0..self.drivers.len() {
                for end in (start..owners.len()).rev() {
                    let part = subset(change, &owners[start..=end]);
                    if let Ok(units) = self.carry(index, baselines, &part, choices(end), true) {
                        group = Some((end, units));
                        break 'drivers;
                    }
                }
            }
            // Without a driver that has the records, the first driver makes
            // the units, and `qualify` refuses the need without a record.
            let (end, units) = if let Some(group) = group {
                group
            } else {
                let part = subset(change, &owners[start..=start]);
                (
                    start,
                    self.carry(0, baselines, &part, choices(start), false)?,
                )
            };
            out.extend(units);
            start = end + 1;
        }
        Ok(out)
    }

    fn carries_secrets(&self) -> Result<(), Problem> {
        self.first().transactions.carries_secrets()
    }

    fn carries_secrets_for(&self, unit: &Unit) -> Result<(), Problem> {
        self.owner(unit)?.transactions.carries_secrets_for(unit)
    }

    fn owns(&self, unit: &Unit) -> bool {
        self.owner(unit)
            .is_ok_and(|driver| driver.transactions.owns(unit))
    }

    fn driver_name(&self, unit: &Unit) -> Option<String> {
        self.driver_of(unit).ok()
    }

    fn drivers(&self) -> Vec<String> {
        self.drivers.iter().flat_map(Driver::leaves).collect()
    }

    fn engines(&self) -> bool {
        self.engine_driver().is_some()
    }

    fn shell(&self) -> bool {
        self.tmsh_driver().is_some()
    }

    // The locks and the fences are data groups that each driver reads, so
    // the first driver keeps them.
    fn lock(
        &self,
        call: &Call,
        op: crate::lock::LockOp<'_>,
        key: &ObjectRef,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        self.first().transactions.lock(call, op, key, token, expiry)
    }

    fn holds(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<bool, Problem> {
        self.first().transactions.holds(call, key, token)
    }

    fn holder(&self, call: &Call, key: &ObjectRef) -> Result<Option<crate::lock::Holder>, Problem> {
        self.first().transactions.holder(call, key)
    }

    fn release_steps(&self, held: &[(ObjectRef, String)]) -> Result<Vec<Step>, Problem> {
        self.first().transactions.release_steps(held)
    }

    fn release_steps_for(
        &self,
        unit: &Unit,
        held: &[(ObjectRef, String)],
    ) -> Result<Vec<Step>, Problem> {
        self.owner(unit)?.transactions.release_steps_for(unit, held)
    }

    fn fence_epoch(&self, call: &Call, key: &ObjectRef) -> Result<Option<u64>, Problem> {
        self.first().transactions.fence_epoch(call, key)
    }

    fn compare_tenant(
        &self,
        call: &Call,
        key: &ObjectRef,
        action: &bigip_planner::as3::Action,
    ) -> Result<bigip_planner::as3::Review, Problem> {
        let driver = self.engine_driver().unwrap_or_else(|| self.first());
        driver.transactions.compare_tenant(call, key, action)
    }

    #[cfg(feature = "document-types")]
    fn render_fast(
        &self,
        call: &Call,
        request: &bigip_application::fast::deployment::RenderRequest,
    ) -> Result<bigip_application::fast::deployment::Rendered, Problem> {
        let driver = self.engine_driver().unwrap_or_else(|| self.first());
        driver.transactions.render_fast(call, request)
    }

    fn tidy(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: &Receipt,
        outcome: &Outcome,
    ) -> Option<Receipt> {
        self.owner(unit)
            .ok()?
            .transactions
            .tidy(call, unit, attempt, receipt, outcome)
    }

    fn stage(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.writer(call, unit)?.transactions.stage(call, unit)
    }

    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        match self.writer(call, unit) {
            Ok(owner) => owner
                .transactions
                .submit(call, unit, run, attempt, recorder),
            Err(cause) => crate::leaf::not_submitted(cause),
        }
    }

    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        match self.owner(unit) {
            Ok(owner) => owner
                .transactions
                .resolve(call, unit, run, attempt, receipt),
            Err(cause) => crate::leaf::unresolved(receipt, cause),
        }
    }

    fn revoke(&self, call: &Call, unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem> {
        self.owner(unit)?.transactions.revoke(call, unit, receipt)
    }

    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.owner(unit)?.transactions.release(call, unit)
    }

    fn unstage(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.owner(unit)?.transactions.unstage(call, unit)
    }
}

#[cfg(test)]
mod tests {
    use bigip_object::{Input, Kind, Value};

    use super::*;
    use crate::{Bound, Native, Read};

    /// A source that gives one pool with these text fields, and leaves the
    /// `missing` fields out.
    struct Fixed {
        name: &'static str,
        words: Vec<(String, String)>,
        missing: Vec<String>,
    }

    impl Source for Fixed {
        fn identity(&self, _call: &Call) -> Result<DeviceIdentity, Problem> {
            Ok(DeviceIdentity {
                version: "21.1.0.4".into(),
                build: "0.0.3".into(),
            })
        }

        fn read(&self, _call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
            let mut input = Input::new(Kind::new("ltm/pool"), "/P/checkout");
            for (field, value) in &self.words {
                input
                    .words
                    .insert(field.as_str().into(), value.as_str().into());
            }
            input.not_given = self.missing.iter().map(|f| f.as_str().into()).collect();
            let wanted = plan
                .names
                .iter()
                .any(|k| k.name.as_deref() == Some("/P/checkout"));
            Ok(Batch {
                inputs: if wanted {
                    vec![Native {
                        input,
                        revision: Some(1),
                    }]
                } else {
                    vec![]
                },
                absent: vec![],
                epochs: BTreeMap::new(),
                source: self.name.into(),
                complete: true,
                supplied: true,
                reach: crate::Reach::Kinds,
                activations: BTreeMap::new(),
                joined: crate::Joined::default(),
            })
        }
    }

    impl Transactions for Fixed {
        fn units(&self, _change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
            Ok(vec![])
        }

        fn submit(&self, _: &Call, _: &Unit, _: &str, _: &str, _: &dyn Recorder) -> Outcome {
            unreachable!("no write")
        }

        fn resolve(&self, _: &Call, _: &Unit, _: &str, _: &str, _: Option<&Receipt>) -> Outcome {
            unreachable!("no write")
        }

        fn revoke(&self, _: &Call, _: &Unit, _: Option<&Receipt>) -> Result<(), Problem> {
            Ok(())
        }

        fn release(&self, _: &Call, _: &Unit) -> Result<(), Problem> {
            Ok(())
        }
    }

    fn driver(source: Fixed) -> Driver {
        let source = Arc::new(source);
        Driver {
            name: source.name.into(),
            source: source.clone(),
            transactions: source,
        }
    }

    /// Two text fields of a pool in the schema.
    fn fields() -> (String, String) {
        let schema = crate::schema();
        let pool = schema.get(&Kind::new("ltm/pool")).expect("a pool");
        let mut text = pool
            .fields
            .iter()
            .filter(|f| matches!(f.form, Form::Text))
            .map(|f| f.name.to_string());
        (text.next().unwrap(), text.next().unwrap())
    }

    #[test]
    fn a_field_that_the_first_driver_does_not_give_comes_from_the_next() {
        let (shared, only) = fields();
        let first = Fixed {
            name: "first",
            words: vec![(shared.clone(), "one".into())],
            missing: vec![only.clone()],
        };
        let second = Fixed {
            name: "second",
            words: vec![
                (shared.clone(), "two".into()),
                (only.clone(), "given".into()),
            ],
            missing: vec![],
        };
        let ordered = Ordered::new(vec![driver(first), driver(second)]).unwrap();
        let key = ObjectRef::new("ltm/pool", "/P/checkout");
        let view = crate::load(
            &Call::new(),
            "east-a",
            &Bound::Codec(Arc::new(ordered)),
            &Read::keys([key.clone()]),
        )
        .unwrap();
        let observation = view.observation(&key).unwrap();
        // The field that the first driver does not give, with its source.
        assert_eq!(
            observation.field(&only).value().cloned(),
            Some(Value::Text("given".into()))
        );
        assert_eq!(&*observation.source_of(&only).source, "second");
        assert_eq!(&*observation.source_of(&shared).source, "first");
        // The first driver keeps its value, and the view reports the other.
        assert_eq!(
            observation.field(&shared).value().cloned(),
            Some(Value::Text("one".into()))
        );
        let differences = view.differences();
        assert_eq!(differences.len(), 1, "{differences:?}");
        assert_eq!(differences[0].field, shared);
        assert_eq!(&*differences[0].others[0].0.source, "second");
        assert_eq!(
            differences[0].others[0].1.value().cloned(),
            Some(Value::Text("two".into()))
        );
    }

    #[test]
    fn a_driver_that_gives_every_field_is_the_only_one_read() {
        let (shared, _) = fields();
        let first = Fixed {
            name: "first",
            words: vec![(shared.clone(), "one".into())],
            missing: vec![],
        };
        let second = Fixed {
            name: "second",
            words: vec![(shared, "two".into())],
            missing: vec![],
        };
        let ordered = Ordered::new(vec![driver(first), driver(second)]).unwrap();
        let key = ObjectRef::new("ltm/pool", "/P/checkout");
        let view = crate::load(
            &Call::new(),
            "east-a",
            &Bound::Codec(Arc::new(ordered)),
            &Read::keys([key]),
        )
        .unwrap();
        assert_eq!(view.differences(), vec![]);
    }
}

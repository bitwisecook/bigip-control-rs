// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rules of all estates, and the rules of the user.

use super::{Set, Snapshot, plane::Entry};
use crate::{
    Change, Demand, Endpoint, Error, Management, Member, Placement, RoleBy, Unit, Violation,
    field::Known,
};

/// The folder that all partitions can refer to.
const COMMON: &str = "/Common";

impl Snapshot {
    /// Compares the changes of a plan with the placement and with the rules. A
    /// planner does this before the first write.
    ///
    /// # Errors
    /// Returns [`Error::Rules`] with all the faults. Returns an error if a
    /// function fails, or if the host must answer first.
    pub fn check(&self, placement: &Placement, changes: &[Change]) -> Result<(), Error> {
        let mut violations = Vec::new();
        for change in changes {
            for (rule, message) in self.faults(placement, change)? {
                violations.push(Violation {
                    rule,
                    message,
                    application: Some(placement.application.clone()),
                    unit: Some(change.unit.clone()),
                    object: Some(change.path.clone()),
                });
            }
        }
        self.conclude(violations)
    }

    /// Runs the `device` rules.
    pub(super) fn examine_devices(&self) -> Result<(), Error> {
        let mut violations = Vec::new();
        for rule in &self.rules {
            let Some(call) = &rule.device else { continue };
            for device in &self.devices {
                let found = self.answers.ask_all("rule device", call, &device.view()?)?;
                violations.extend(found.into_iter().map(|message| Violation {
                    rule: rule.name.clone(),
                    message,
                    unit: Some(device.name.clone()),
                    ..Violation::default()
                }));
            }
        }
        self.conclude(violations)
    }

    /// Finds conflicts that the devices have now, and runs the `placement`
    /// rules.
    pub(super) fn examine_placement(
        &self,
        demand: &Demand,
        placement: &Placement,
    ) -> Result<(), Error> {
        let conflicts = self.conflicts.iter().filter(|(address, violation)| {
            demand.addresses.contains(address) && demand.roles.contains(&violation.rule)
        });
        let mut violations: Vec<_> = conflicts.map(|(_, violation)| violation.clone()).collect();
        for rule in &self.rules {
            let Some(call) = &rule.placement else {
                continue;
            };
            let found = self.answers.ask_all("rule placement", call, placement)?;
            violations.extend(found.into_iter().map(|message| Violation {
                rule: rule.name.clone(),
                message,
                ..Violation::default()
            }));
        }
        for violation in &mut violations {
            violation.application = Some(demand.application.clone());
        }
        self.conclude(violations)
    }

    fn conclude(&self, violations: Vec<Violation>) -> Result<(), Error> {
        self.answers.settle()?;
        if violations.is_empty() {
            Ok(())
        } else {
            Err(Error::Rules(violations))
        }
    }

    /// The rule and the message of each fault in one change.
    fn faults(
        &self,
        placement: &Placement,
        change: &Change,
    ) -> Result<Vec<(String, String)>, Error> {
        if let Some(fault) = self.second_unit(placement, change) {
            return Ok(vec![fault]);
        }
        let jobs = self.jobs(placement, change);
        // One unit can have two roles with different folders.
        let job = jobs
            .iter()
            .find(|job| job.holds(&change.path))
            .or(jobs.first());
        let Some(job) = job else {
            let message = format!(
                "{} is not in the placement of {}",
                change.unit, placement.application
            );
            return Ok(vec![("placement".to_owned(), message)]);
        };
        if jobs.iter().all(|job| !job.management.is_writable()) {
            let message = format!(
                "a plan does not change {}, because the role {} is {}",
                change.unit, job.role, job.management
            );
            return Ok(vec![(job.role.to_owned(), message)]);
        }
        let mut faults: Vec<_> = self.owner(change).into_iter().collect();
        for message in in_folders(&jobs, change, &placement.application) {
            faults.push((job.role.to_owned(), message));
        }
        let members: Vec<_> = change
            .members
            .iter()
            .map(|member| self.locate(job.unit, &change.unit, member.endpoint))
            .collect();
        for member in &members {
            if let Some(space) = job
                .unit
                .space
                .as_ref()
                .filter(|space| member.space != Some((**space).clone()))
            {
                let message = format!(
                    "{} has the member {}, which is in {} and not in {space}",
                    change.path,
                    member.endpoint,
                    member.space.as_deref().unwrap_or("no space"),
                );
                faults.push((job.role.to_owned(), message));
            }
        }
        let input = Change {
            members,
            application: Some(placement.application.clone()),
            role: Some(job.role.to_owned()),
            space: job.unit.space.clone(),
            folder: job.unit.folder.clone(),
            ..change.clone()
        };
        for rule in &self.rules {
            let Some(call) = &rule.change else { continue };
            let found = self.answers.ask_all("rule change", call, &input)?;
            faults.extend(
                found
                    .into_iter()
                    .map(|message| (rule.name.clone(), message)),
            );
        }
        Ok(faults)
    }

    /// The roles that the placement gives to the unit of a change.
    fn jobs<'a>(&self, placement: &'a Placement, change: &Change) -> Vec<Job<'a>> {
        let job = |(role, units): (&'a String, &'a Vec<Unit>)| {
            let unit = units.iter().find(|unit| unit.contains(&change.unit))?;
            let management = self
                .roles
                .get(role)
                .and_then(|role| role.management.known());
            Some(Job {
                role,
                unit,
                management: management.copied().unwrap_or_default(),
            })
        };
        placement.roles.iter().filter_map(job).collect()
    }

    /// Finds an address that a role has on another unit of the same part.
    fn second_unit(&self, placement: &Placement, change: &Change) -> Option<(String, String)> {
        let address = change.address?.ip();
        let here = self.names.get(&change.unit)?;
        let labels = self.device_labels(here.first()?);
        for role in self.roles.values() {
            let is_by_address = role.by.known() == Some(&RoleBy::Address);
            if !is_by_address || !self.names[&role.name].meets(here) {
                continue;
            }
            let label = role.per.text();
            let part = label.and_then(|label| labels?.get(label));
            let holder = placement.units(&role.name).iter().find(|unit| {
                let other = label.and_then(|label| unit.labels.get(label));
                unit.addresses.contains(&address) && other == part
            });
            if let Some(holder) = holder.filter(|holder| !holder.contains(&change.unit)) {
                let place = part.map_or_default(|part| format!(" in {part}"));
                let message = format!(
                    "{address} is on {}{place}, so {} cannot have it",
                    holder.name, change.unit
                );
                return Some((role.name.clone(), message));
            }
        }
        None
    }

    /// Finds a `folder` item that does not permit the change. The longest path
    /// applies.
    fn owner(&self, change: &Change) -> Option<(String, String)> {
        let devices: Vec<_> = self
            .names
            .get(&change.unit)
            .into_iter()
            .flat_map(Set::iter)
            .collect();
        let folder = self
            .folders
            .iter()
            .filter(|folder| folder.applies_to(&devices) && is_in(&change.path, &folder.item.path))
            .max_by_key(|folder| folder.item.path.len())?;
        let folder = &folder.item;
        // The item exists because another tool writes the folder.
        let management = folder
            .management
            .known()
            .copied()
            .unwrap_or(Management::Static);
        if management.is_writable() {
            return None;
        }
        let reason = match folder.owner.text() {
            Some(owner) => format!("which {owner} owns"),
            None => format!("which is {management}"),
        };
        let message = format!("{} is in {}, {reason}", change.path, folder.path);
        Some(("folder".to_owned(), message))
    }

    /// The space of a server, and its smallest network.
    fn locate(&self, unit: &Unit, name: &str, endpoint: Endpoint) -> Member {
        let device = self.device(name);
        let space = match (endpoint.address.route_domain, &unit.space) {
            (None, Some(space)) => Some(space.as_str()),
            (id, _) => device.and_then(|device| self.space_of(device, id)),
        };
        let plane = space.and_then(|space| self.planes.get(space));
        let network = plane.and_then(|plane| {
            plane.find(endpoint.ip()).find_map(|entry| match entry {
                Entry::Network(network) => Some(&self.networks[network]),
                _ => None,
            })
        });
        Member {
            endpoint,
            space: space.map(str::to_owned),
            network: network.map(|network| {
                network
                    .name
                    .text()
                    .map_or_else(|| network.prefix.to_string(), str::to_owned)
            }),
        }
    }
}

/// One role that the unit of a change has.
struct Job<'a> {
    role: &'a str,
    unit: &'a Unit,
    management: Management,
}

impl Job<'_> {
    fn holds(&self, path: &str) -> bool {
        self.unit
            .folder
            .as_ref()
            .is_some_and(|folder| is_in(path, folder))
    }
}

/// Finds the paths that are not in the folder of one of the roles.
fn in_folders(jobs: &[Job], change: &Change, application: &str) -> Vec<String> {
    let folders: Option<Vec<_>> = jobs.iter().map(|job| job.unit.folder.as_deref()).collect();
    // A role without a folder permits all folders.
    let Some(folders) = folders else {
        return Vec::new();
    };
    let all = folders.join(" and ");
    let holds = |path: &str| jobs.iter().any(|job| job.holds(path));
    let mut faults = Vec::new();
    if !holds(&change.path) {
        faults.push(format!(
            "{} is not in {all}, so {application} cannot {} it",
            change.path, change.action
        ));
    }
    for path in change
        .uses
        .iter()
        .filter(|path| !is_in(path, COMMON) && !holds(path))
    {
        faults.push(format!(
            "{} uses {path}, and only {all} and {COMMON} are possible",
            change.path
        ));
    }
    faults
}

fn is_in(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

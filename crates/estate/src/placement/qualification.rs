// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Validate all proposed placements against one known population and the
//! selected traffic relationships. A qualified placement remains a proposal.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use serde::Serialize;
use thiserror::Error;

use crate::{
    Amounts, Authority, Placement,
    definitions::{Digest, Location, digest_payload},
    inventory::Time,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Exposure {
    Private,
    Public,
}

/// A named mandatory deployment slot derived from an assignment and estate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Slot {
    pub site: String,
    pub role: String,
    pub exposure: Exposure,
    pub capabilities: BTreeSet<String>,
    pub min_members: usize,
    pub spread_group: Option<String>,
    pub capacity: Amounts,
    pub source: Location,
}

/// Actual physical member identity and its independently sourced failure domain.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct MemberIdentity {
    pub name: String,
    pub physical_id: String,
    pub incarnation: String,
    pub failure_domain: String,
}

/// Exact common writer, members and fencing epochs supplied by the authority.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AuthorityStamp {
    pub authority: String,
    pub target_generation: u64,
    pub writer_epoch: u64,
    pub layout: Authority,
    pub physical: BTreeSet<MemberIdentity>,
}

/// Capabilities and tentative capacity read for the exact writer and members.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub stamp: AuthorityStamp,
    pub site: String,
    pub roles: BTreeSet<String>,
    pub exposure: BTreeSet<Exposure>,
    pub capabilities: BTreeSet<String>,
    pub available: Amounts,
    pub valid_until: Time,
}

/// Scoped forward and return observations. The network producer, attachment
/// generation and exact source mapping are part of the proof.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PathProof {
    pub from: String,
    pub to: String,
    pub purpose: String,
    pub source_space: String,
    pub destination_space: String,
    pub sources: BTreeSet<IpAddr>,
    pub forward: Vec<String>,
    pub return_hops: Vec<String>,
    pub source_instance: String,
    pub revision: String,
    pub attachment_generation: u64,
    pub expires: Time,
}

/// Required relationship between named slots. A selected path cannot fall back
/// to an empty route or a shorter route if a mandatory hop is absent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequiredPath {
    pub from_slot: String,
    pub to_slot: String,
    pub purpose: String,
    pub source_space: String,
    pub destination_space: String,
    pub sources: BTreeSet<IpAddr>,
    pub forward: Vec<String>,
    pub return_hops: Vec<String>,
    pub source_instance: String,
    pub source: Location,
}

/// The mandatory population and path constraints derived for a selected root.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Requirements {
    pub application: String,
    pub assignment: Digest,
    pub population: Digest,
    pub selection_epoch: u64,
    pub slots: BTreeMap<String, Slot>,
    pub paths: Vec<RequiredPath>,
}

/// A scoped inventory population. Partial domains cannot seal a cohort.
#[derive(Clone, Debug)]
pub struct Population {
    pub identity: Digest,
    pub complete: bool,
    pub authorities: BTreeMap<String, Candidate>,
    pub paths: BTreeMap<(String, String, String), PathProof>,
}

/// Exact proposed slots and source versions, whether from the stock selector,
/// a caller-supplied result, or a worker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Proposal {
    pub assignment: Digest,
    pub population: Digest,
    pub selection_epoch: u64,
    pub selected: BTreeMap<String, AuthorityStamp>,
}

/// Result of validating a complete cohort. It conveys no reservation or write right.
#[derive(Clone, Debug)]
pub struct Qualified {
    proposal: Proposal,
    slots: BTreeMap<String, Slot>,
    paths: Vec<PathProof>,
    digest: Digest,
}

impl Qualified {
    #[must_use]
    pub const fn proposal(&self) -> &Proposal {
        &self.proposal
    }

    /// The requirements whose authority selection was qualified.
    #[must_use]
    pub const fn slots(&self) -> &BTreeMap<String, Slot> {
        &self.slots
    }

    #[must_use]
    pub fn paths(&self) -> &[PathProof] {
        &self.paths
    }

    #[must_use]
    pub const fn digest(&self) -> Digest {
        self.digest
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    WrongScope,
    StaleAuthority,
    IncompleteCapability,
    FailureDomain,
    Exposure,
    Capacity,
    MissingRelationship,
    WrongPath,
}

#[derive(Debug, Eq, Error, PartialEq)]
pub enum QualificationError {
    #[error("incomplete or stale placement population or assignment")]
    StaleSelection,
    #[error("the proposed placement has missing or extra slots")]
    SlotSet,
    #[error("{source_at}: placement for {slot} refused ({reason:?})")]
    Rejected {
        slot: String,
        source_at: Box<Location>,
        reason: Reason,
    },
    #[error("the placement evidence has no canonical representation")]
    Encoding,
}

impl Requirements {
    /// Apply the same independent eligibility check to every proposed cohort.
    ///
    /// # Errors
    ///
    /// Fails on stale cut identity, missing slots, invalid candidate identities,
    /// unavailable capabilities and capacity or unproved required paths.
    pub fn validate(
        &self,
        population: &Population,
        proposal: Proposal,
        now: Time,
    ) -> Result<Qualified, QualificationError> {
        self.check_context(population)?;
        if proposal.assignment != self.assignment
            || proposal.population != self.population
            || proposal.selection_epoch != self.selection_epoch
        {
            return Err(QualificationError::StaleSelection);
        }
        if !self.slots.keys().eq(proposal.selected.keys()) {
            return Err(QualificationError::SlotSet);
        }
        let mut failure_domains = BTreeMap::<&str, BTreeSet<&str>>::new();
        let mut physical = BTreeMap::<&str, &str>::new();
        let mut spent = BTreeMap::<(&str, &str), u64>::new();
        for (name, stamp) in &proposal.selected {
            let slot = &self.slots[name];
            let failure = |reason| rejected(name, &slot.source, reason);
            let candidate = population
                .authorities
                .get(&stamp.authority)
                .ok_or_else(|| failure(Reason::StaleAuthority))?;
            if stamp != &candidate.stamp {
                return Err(failure(Reason::StaleAuthority));
            }
            qualify(slot, candidate, now).map_err(failure)?;
            for member in &stamp.physical {
                if physical
                    .insert(&member.physical_id, &stamp.authority)
                    .is_some_and(|other| other != stamp.authority)
                {
                    return Err(failure(Reason::FailureDomain));
                }
                if let Some(group) = &slot.spread_group
                    && (member.failure_domain.is_empty()
                        || !failure_domains
                            .entry(group)
                            .or_default()
                            .insert(&member.failure_domain))
                {
                    return Err(failure(Reason::FailureDomain));
                }
            }
            for (resource, need) in &slot.capacity {
                let total = spent.entry((&stamp.authority, resource)).or_default();
                let available = candidate
                    .available
                    .get(resource)
                    .copied()
                    .unwrap_or_default();
                *total = total
                    .checked_add(*need)
                    .filter(|used| *used <= available)
                    .ok_or_else(|| failure(Reason::Capacity))?;
            }
        }
        let mut paths = Vec::new();
        for requirement in &self.paths {
            paths.push(resolve_path(requirement, &proposal, population, now)?.clone());
        }
        paths.sort_by(|left, right| {
            (&left.from, &left.to, &left.purpose).cmp(&(&right.from, &right.to, &right.purpose))
        });
        // Timestamps and source-wide revisions do not rename a placement. The
        // attachment generation and all consumed relationships remain material.
        let path_material: Vec<_> = paths
            .iter()
            .map(|path| {
                (
                    &path.from,
                    &path.to,
                    &path.purpose,
                    &path.source_space,
                    &path.destination_space,
                    &path.sources,
                    &path.forward,
                    &path.return_hops,
                    &path.source_instance,
                    path.attachment_generation,
                )
            })
            .collect();
        let digest = digest_payload(
            "estate.qualified-placement",
            &(
                proposal.assignment,
                proposal.selection_epoch,
                &proposal.selected,
                path_material,
            ),
        )
        .map_err(|_| QualificationError::Encoding)?;
        Ok(Qualified {
            proposal,
            slots: self.slots.clone(),
            paths,
            digest,
        })
    }

    /// Convert a proposal from the existing estate planner and recheck all of
    /// its authority and role selections against the scoped observations.
    ///
    /// # Errors
    ///
    /// Rejects inconsistent role slot counts, absent source identities and any
    /// selection disallowed by the common validator.
    pub fn validate_stock(
        &self,
        population: &Population,
        placement: &Placement,
        now: Time,
    ) -> Result<Qualified, QualificationError> {
        self.check_context(population)?;
        if placement.application != self.application {
            return Err(QualificationError::StaleSelection);
        }
        let mut slots: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (name, slot) in &self.slots {
            slots
                .entry((&slot.role, &slot.site))
                .or_default()
                .push(name);
        }
        let mut observed: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (role, units) in &placement.roles {
            for unit in units {
                let site = unit.labels.get("site").ok_or(QualificationError::SlotSet)?;
                observed.entry((role, site)).or_default().push(unit);
            }
        }
        if !slots.keys().eq(observed.keys()) {
            return Err(QualificationError::SlotSet);
        }
        let mut selected = BTreeMap::new();
        for (key, names) in slots {
            let units = observed.get_mut(&key).ok_or(QualificationError::SlotSet)?;
            if units.len() != names.len() {
                return Err(QualificationError::SlotSet);
            }
            units.sort_by(|left, right| left.name.cmp(&right.name));
            for (name, unit) in names.into_iter().zip(units) {
                let slot = &self.slots[name];
                let candidate = population
                    .authorities
                    .get(&unit.name)
                    .ok_or_else(|| rejected(name, &slot.source, Reason::StaleAuthority))?;
                let supplied = placement.authorities.get(&unit.name);
                let members: BTreeSet<_> = unit.devices.iter().map(String::as_str).collect();
                let matches_members = members.iter().copied().eq(candidate
                    .stamp
                    .layout
                    .members
                    .iter()
                    .map(String::as_str));
                if supplied != Some(&candidate.stamp.layout)
                    || !matches_members
                    || members.len() != unit.devices.len()
                {
                    return Err(rejected(name, &slot.source, Reason::StaleAuthority));
                }
                selected.insert(name.clone(), candidate.stamp.clone());
            }
        }
        self.validate(
            population,
            Proposal {
                assignment: self.assignment,
                population: self.population,
                selection_epoch: self.selection_epoch,
                selected,
            },
            now,
        )
    }

    fn check_context(&self, population: &Population) -> Result<(), QualificationError> {
        if self.population != population.identity
            || !population.complete
            || self.selection_epoch == 0
        {
            return Err(QualificationError::StaleSelection);
        }
        if self.slots.is_empty() {
            return Err(QualificationError::SlotSet);
        }
        Ok(())
    }
}

fn rejected(slot: &str, source: &Location, reason: Reason) -> QualificationError {
    QualificationError::Rejected {
        slot: slot.into(),
        source_at: Box::new(source.clone()),
        reason,
    }
}

fn qualify(slot: &Slot, candidate: &Candidate, now: Time) -> Result<(), Reason> {
    let stamp = &candidate.stamp;
    let members: BTreeSet<_> = stamp.physical.iter().map(|member| &member.name).collect();
    let ids: BTreeSet<_> = stamp
        .physical
        .iter()
        .map(|member| &member.physical_id)
        .collect();
    if now >= candidate.valid_until
        || stamp.writer_epoch == 0
        || stamp.target_generation == 0
        || !stamp.layout.members.contains(&stamp.layout.writer)
        || stamp.physical.is_empty()
        || !members.iter().copied().eq(stamp.layout.members.iter())
        || members.len() != stamp.physical.len()
        || ids.len() != stamp.physical.len()
        || stamp.physical.iter().any(|member| {
            member.incarnation.is_empty() || member.physical_id.is_empty() || member.name.is_empty()
        })
    {
        return Err(Reason::StaleAuthority);
    }
    if candidate.site != slot.site || !candidate.roles.contains(&slot.role) {
        return Err(Reason::WrongScope);
    }
    if !candidate.exposure.contains(&slot.exposure) {
        return Err(Reason::Exposure);
    }
    if !slot.capabilities.is_subset(&candidate.capabilities)
        || stamp.physical.len() < slot.min_members
    {
        return Err(Reason::IncompleteCapability);
    }
    Ok(())
}

fn resolve_path<'a>(
    required: &RequiredPath,
    proposal: &Proposal,
    population: &'a Population,
    now: Time,
) -> Result<&'a PathProof, QualificationError> {
    let failure = |reason| rejected(&required.from_slot, &required.source, reason);
    let from = proposal
        .selected
        .get(&required.from_slot)
        .ok_or_else(|| failure(Reason::MissingRelationship))?;
    let to = proposal
        .selected
        .get(&required.to_slot)
        .ok_or_else(|| failure(Reason::MissingRelationship))?;
    let proof = population
        .paths
        .get(&(
            from.authority.clone(),
            to.authority.clone(),
            required.purpose.clone(),
        ))
        .ok_or_else(|| failure(Reason::MissingRelationship))?;
    if proof.from != from.authority
        || proof.to != to.authority
        || proof.purpose != required.purpose
        || proof.source_space != required.source_space
        || proof.destination_space != required.destination_space
        || proof.sources != required.sources
        || proof.forward != required.forward
        || proof.return_hops != required.return_hops
        || proof.forward.is_empty()
        || proof.return_hops.is_empty()
        || proof.source_instance != required.source_instance
        || proof.revision.is_empty()
        || proof.attachment_generation == 0
        || now >= proof.expires
    {
        return Err(failure(Reason::WrongPath));
    }
    Ok(proof)
}

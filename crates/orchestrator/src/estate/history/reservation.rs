// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Stable allocation slots and physical exclusion in the estate history.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use bigip_estate::definitions::Digest;
use serde::{Deserialize, Serialize};

use super::{Committed, ConditionalStore, History, HistoryError, ReceiptKind, fingerprint};

/// Physical address scope, after translating the allocator's namespace into
/// the estate's actual routing domain.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AddressSpace {
    pub routed_space: String,
    pub route_domain: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Family {
    V4,
    V6,
}

impl Family {
    fn accepts(self, address: IpAddr) -> bool {
        matches!(
            (self, address),
            (Self::V4, IpAddr::V4(_)) | (Self::V6, IpAddr::V6(_))
        )
    }
}

/// Stable business need. Shared listeners deliberately refer to the same slot.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Slot {
    pub subject: Digest,
    pub purpose: String,
    pub sharing_scope: String,
    pub space: AddressSpace,
    pub family: Family,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Provider {
    pub instance: String,
    pub revision: String,
    pub scope: String,
    pub pool: String,
    pub inspection: Digest,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Supply {
    pub space: AddressSpace,
    pub revision: String,
    pub complete: bool,
    pub free: BTreeSet<IpAddr>,
    pub occupied: BTreeSet<IpAddr>,
    pub observed: u64,
    pub valid_until: u64,
}

/// Exact candidate for one conditional acquisition.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Proposal {
    pub run: Digest,
    pub slot: Slot,
    pub address: IpAddr,
    pub provider: Provider,
    pub supply: Supply,
    pub hold_until: Option<u64>,
}

impl Proposal {
    /// Fingerprint the actual acquisition candidate before approval.
    ///
    /// # Errors
    ///
    /// Fails for a candidate that cannot be encoded for review.
    pub fn digest(&self) -> Result<Digest, HistoryError> {
        fingerprint("estate.allocation-proposal", self)
    }
}

/// Proof that the allocator keeps a right or gave an immediately permanent ID.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Lifetime {
    Held { expires: u64 },
    Permanent,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Binding {
    pub provider_record: String,
    pub epoch: u64,
    pub lifetime: Lifetime,
    pub evidence: Digest,
}

/// Scoped non-use evidence for compensation. Pending and retained users in
/// the estate history remain protected independently of an external read.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Compensation {
    pub run: Digest,
    pub slot: Slot,
    pub inspection: Digest,
    pub epoch: u64,
    pub evidence: Digest,
    pub observed: u64,
    pub expires: u64,
    pub complete: bool,
    pub in_use: bool,
}

impl Compensation {
    /// Fingerprint the exact compensation evidence for approval.
    ///
    /// # Errors
    ///
    /// Fails for values outside the protected record format.
    pub fn digest(&self) -> Result<Digest, HistoryError> {
        fingerprint("estate.allocation-compensation", self)
    }
}

/// An inspected acquisition outcome. An unproved or absent provider response
/// leaves the operation pending.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Outcome {
    Uncertain,
    Acquired(Binding),
    Refused { evidence: Digest },
    Lost { evidence: Digest },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Status {
    Pending,
    Bound(Binding),
    Releasing { binding: Binding, attempt: Digest },
    Released { evidence: Digest },
    Refused { evidence: Digest },
    Conflicting,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Reservation {
    pub slot: Slot,
    pub deployment: Digest,
    pub generation: u64,
    pub provider: Provider,
    pub operation: Digest,
    pub address: IpAddr,
    pub candidate: Digest,
    pub status: Status,
}

/// Correlate a compensating release with its original allocation, epoch and
/// independently reviewed non-use proof.
///
/// # Errors
/// The exact intent has no protected record representation.
pub fn compensation_attempt(
    operation: Digest,
    epoch: u64,
    approved: Digest,
) -> Result<Digest, HistoryError> {
    fingerprint("estate.allocation-release", &(operation, epoch, approved))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Observation {
    pub operation: Digest,
    pub provider: Provider,
    pub address: IpAddr,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Acquisition {
    /// An existing request must be inspected or reused through its original
    /// authority. This never grants a second send.
    Existing(Box<Reservation>),
    /// The caller can send the exact approved request once.
    Started { version: u64, operation: Digest },
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Reservations {
    slots: BTreeMap<Digest, Reservation>,
    occupancy: BTreeMap<Digest, Digest>,
    operations: BTreeMap<Digest, Digest>,
    reverse: BTreeMap<Digest, Digest>,
    observations: BTreeMap<Digest, Observation>,
    protected: BTreeMap<Digest, BTreeSet<Digest>>,
}

impl<S: ConditionalStore> History<S> {
    /// Locate a stable slot before querying fresh capacity.
    ///
    /// # Errors
    ///
    /// Fails when the authorised history cannot establish its committed state.
    pub fn reservation(
        &mut self,
        run: Digest,
        slot: &Slot,
    ) -> Result<Option<Reservation>, HistoryError> {
        let (_, image) = self.read_image()?;
        let owner = image
            .runs
            .get(&run)
            .ok_or(HistoryError::UnknownRun)?
            .deployment;
        let key = slot_key(slot)?;
        Ok(image
            .reservations
            .slots
            .get(&key)
            .filter(|binding| binding.deployment == owner)
            .cloned())
    }

    /// Conditionally reserve the exact address and persist the original
    /// inspection route before sending. Existing allocations never require
    /// free capacity to reappear.
    ///
    /// # Errors
    ///
    /// Rejects stale snapshots, incompatible scope, unreviewed changes and
    /// conflicting physical rights.
    pub fn begin_reservation(
        &mut self,
        version: u64,
        transition: Digest,
        proposal: &Proposal,
        approved: Digest,
        now: u64,
    ) -> Result<Acquisition, HistoryError> {
        if let Some(record) = self.reservation(proposal.run, &proposal.slot)? {
            return Ok(Acquisition::Existing(Box::new(record)));
        }
        let candidate = proposal.digest()?;
        let key = slot_key(&proposal.slot)?;
        let result = self.commit(
            version,
            transition,
            "estate.begin-allocation",
            &(proposal, approved),
            |image, _| {
                let deployment = image.current(&proposal.run)?.deployment;
                validate_proposal(proposal, approved, candidate, now)?;
                if image.reservations.slots.contains_key(&key) {
                    return Err(HistoryError::Conflict);
                }
                let physical = physical_key(&proposal.slot.space, proposal.address)?;
                if image.reservations.occupancy.contains_key(&physical) {
                    return Err(HistoryError::Conflict);
                }
                let generation = 1u64;
                let operation =
                    fingerprint("estate.allocator-operation", &(key, generation, candidate))?;
                image.reservations.occupancy.insert(physical, key);
                image.reservations.operations.insert(operation, key);
                image.reservations.slots.insert(
                    key,
                    Reservation {
                        slot: proposal.slot.clone(),
                        deployment,
                        generation,
                        provider: proposal.provider.clone(),
                        operation,
                        address: proposal.address,
                        candidate,
                        status: Status::Pending,
                    },
                );
                Ok(ReceiptKind::Updated(operation))
            },
        )?;
        match result {
            Committed::Applied { version, subject } => Ok(Acquisition::Started {
                version,
                operation: subject,
            }),
            Committed::Replay { .. } => self
                .reservation(proposal.run, &proposal.slot)?
                .map(|record| Acquisition::Existing(Box::new(record)))
                .ok_or(HistoryError::Image),
        }
    }

    /// Record an outcome against the original provider and operation. A
    /// replacement provider cannot answer for somebody else's unresolved right.
    ///
    /// # Errors
    ///
    /// Fails for incompatible or stale receipt scope or on storage uncertainty.
    pub fn observe_reservation(
        &mut self,
        version: u64,
        observation: &Observation,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        let transition = fingerprint("estate.allocation-observation", observation)?;
        self.commit(
            version,
            transition,
            "estate.record-allocation",
            observation,
            |image, _| {
                image.reservations.observe(observation, transition, now)?;
                Ok(ReceiptKind::Updated(observation.operation))
            },
        )
    }

    /// Keep a durable reference before an admitted consumer can use an address.
    ///
    /// # Errors
    ///
    /// Rejects unbound or uncertain allocations and unauthorised deployment scopes.
    pub fn protect_reservation(
        &mut self,
        version: u64,
        transition: Digest,
        run: Digest,
        slot: &Slot,
    ) -> Result<Committed, HistoryError> {
        let key = slot_key(slot)?;
        self.commit(
            version,
            transition,
            "estate.protect-allocation",
            &(run, key),
            |image, _| {
                let deployment = image.current(&run)?.deployment;
                let record = image
                    .reservations
                    .slots
                    .get(&key)
                    .ok_or(HistoryError::Ineligible)?;
                if record.deployment != deployment || !matches!(record.status, Status::Bound(_)) {
                    return Err(HistoryError::Ineligible);
                }
                image
                    .reservations
                    .protected
                    .entry(key)
                    .or_default()
                    .insert(run);
                Ok(ReceiptKind::Updated(key))
            },
        )
    }

    /// Admit compensation for one exact, unused right. The withdrawal of an
    /// active or retained workload requires a separate transition.
    ///
    /// # Errors
    ///
    /// Refuses unproved absence, protected consumers and changed provider epochs.
    pub fn begin_compensation(
        &mut self,
        version: u64,
        transition: Digest,
        proof: &Compensation,
        approved: Digest,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        let key = slot_key(&proof.slot)?;
        if proof.digest()? != approved
            || !proof.complete
            || proof.in_use
            || !(proof.observed..proof.expires).contains(&now)
        {
            return Err(HistoryError::Ineligible);
        }
        self.commit(
            version,
            transition,
            "estate.compensate-allocation",
            &(proof, approved),
            |image, _| {
                let owner = image.current(&proof.run)?.deployment;
                let record = image
                    .reservations
                    .slots
                    .get_mut(&key)
                    .ok_or(HistoryError::Ineligible)?;
                let Status::Bound(binding) = &record.status else {
                    return Err(HistoryError::Ineligible);
                };
                if record.deployment != owner
                    || record.provider.inspection != proof.inspection
                    || binding.epoch != proof.epoch
                    || image
                        .reservations
                        .protected
                        .get(&key)
                        .is_some_and(|users| !users.is_empty())
                {
                    return Err(HistoryError::Conflict);
                }
                let attempt = compensation_attempt(record.operation, binding.epoch, approved)?;
                record.status = Status::Releasing {
                    binding: binding.clone(),
                    attempt,
                };
                Ok(ReceiptKind::Updated(attempt))
            },
        )
    }

    /// Complete compensation only on correlated inspection of a released right.
    ///
    /// # Errors
    ///
    /// A stale or contradictory release leaves the physical exclusion held.
    pub fn confirm_compensation(
        &mut self,
        version: u64,
        attempt: Digest,
        operation: Digest,
        provider: &Provider,
        provider_epoch: u64,
        evidence: Digest,
    ) -> Result<Committed, HistoryError> {
        let material = (attempt, operation, provider, provider_epoch, evidence);
        let transition = fingerprint("estate.confirm-allocation-release", &material)?;
        self.commit(
            version,
            transition,
            "estate.finish-compensation",
            &material,
            |image, _| {
                let key = image
                    .reservations
                    .operations
                    .get(&operation)
                    .ok_or(HistoryError::Ineligible)?;
                let record = image
                    .reservations
                    .slots
                    .get_mut(key)
                    .ok_or(HistoryError::Image)?;
                let Status::Releasing {
                    binding,
                    attempt: expected,
                } = &record.status
                else {
                    return Err(HistoryError::Ineligible);
                };
                if *expected != attempt
                    || &record.provider != provider
                    || provider_epoch <= binding.epoch
                {
                    return Err(HistoryError::Conflict);
                }
                let physical = physical_key(&record.slot.space, record.address)?;
                if image.reservations.occupancy.get(&physical) != Some(key) {
                    return Err(HistoryError::Image);
                }
                image.reservations.occupancy.remove(&physical);
                record.status = Status::Released { evidence };
                Ok(ReceiptKind::Updated(operation))
            },
        )
    }

    /// Read the reverse binding for an exact provider record within the run's
    /// authorised deployment. A protected or uncertain slot remains visible.
    ///
    /// # Errors
    ///
    /// Fails for an unknown run or an unreadable history.
    pub fn reservation_by_record(
        &mut self,
        run: Digest,
        provider: &Provider,
        provider_record: &str,
    ) -> Result<Option<Reservation>, HistoryError> {
        let (_, image) = self.read_image()?;
        let owner = image
            .runs
            .get(&run)
            .ok_or(HistoryError::UnknownRun)?
            .deployment;
        let key = reverse_key(provider, provider_record)?;
        Ok(image
            .reservations
            .reverse
            .get(&key)
            .and_then(|slot| image.reservations.slots.get(slot))
            .filter(|binding| binding.deployment == owner)
            .cloned())
    }
}

impl Reservations {
    fn observe(
        &mut self,
        observation: &Observation,
        transition: Digest,
        now: u64,
    ) -> Result<(), HistoryError> {
        let key = self
            .operations
            .get(&observation.operation)
            .ok_or(HistoryError::Ineligible)?;
        let record = self.slots.get_mut(key).ok_or(HistoryError::Image)?;
        if record.provider != observation.provider {
            return Err(HistoryError::Ineligible);
        }
        if record.address == observation.address {
            match (&record.status, &observation.outcome) {
                (_, Outcome::Uncertain) | (Status::Conflicting | Status::Released { .. }, _) => {}
                (Status::Pending, Outcome::Acquired(binding))
                    if !binding.provider_record.is_empty()
                        && binding.epoch > 0
                        && !matches!(binding.lifetime, Lifetime::Held { expires } if now >= expires) =>
                {
                    let reverse = reverse_key(&record.provider, &binding.provider_record)?;
                    if self.reverse.get(&reverse).is_some_and(|other| other != key) {
                        record.status = Status::Conflicting;
                    } else {
                        self.reverse.insert(reverse, *key);
                        record.status = Status::Bound(binding.clone());
                    }
                }
                (Status::Bound(previous), Outcome::Acquired(observed)) if previous == observed => {}
                (Status::Pending, Outcome::Refused { evidence }) => {
                    // A proved refusal still retains its attempt and observation.
                    // It may be settled or compensated under a new decision.
                    record.status = Status::Refused {
                        evidence: *evidence,
                    };
                }
                (Status::Refused { evidence: previous }, Outcome::Refused { evidence })
                    if previous == evidence => {}
                _ => record.status = Status::Conflicting,
            }
        } else {
            // Keep the approved physical exclusion and protect the conflicting
            // reported address for inspection as well.
            let conflict = physical_key(&record.slot.space, observation.address)?;
            self.occupancy.entry(conflict).or_insert(*key);
            record.status = Status::Conflicting;
        }
        self.observations.insert(transition, observation.clone());
        Ok(())
    }
}

fn validate_proposal(
    proposal: &Proposal,
    approved: Digest,
    candidate: Digest,
    now: u64,
) -> Result<(), HistoryError> {
    if approved != candidate
        || proposal.slot.purpose.is_empty()
        || proposal.slot.sharing_scope.is_empty()
        || proposal.slot.space.routed_space.is_empty()
        || !proposal.slot.family.accepts(proposal.address)
        || proposal.hold_until.is_some_and(|expires| now >= expires)
        || proposal.slot.space != proposal.supply.space
        || !proposal.supply.complete
        || !proposal.supply.free.contains(&proposal.address)
        || proposal.supply.occupied.contains(&proposal.address)
        || proposal.supply.revision.is_empty()
        || !(proposal.supply.observed..proposal.supply.valid_until).contains(&now)
        || proposal.provider.revision.is_empty()
        || proposal.provider.instance.is_empty()
        || proposal.provider.scope.is_empty()
        || proposal.provider.pool.is_empty()
    {
        return Err(HistoryError::Ineligible);
    }
    Ok(())
}

fn slot_key(slot: &Slot) -> Result<Digest, HistoryError> {
    fingerprint("estate.allocation-slot", slot)
}

fn physical_key(space: &AddressSpace, address: IpAddr) -> Result<Digest, HistoryError> {
    fingerprint("estate.allocation-physical-address", &(space, address))
}

fn reverse_key(provider: &Provider, provider_record: &str) -> Result<Digest, HistoryError> {
    fingerprint(
        "estate.allocation-provider-record",
        &(&provider.instance, &provider.scope, provider_record),
    )
}

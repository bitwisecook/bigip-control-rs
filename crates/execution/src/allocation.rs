// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Allocations from an allocator outside the journal, such as an IPAM.
//!
//! The customer gives an [`AllocationProvider`]. [`Allocations`] saves the
//! intent to reserve before it asks the provider. After a lost reply it
//! inspects the same operation, and it never takes a different address under
//! one request. While the outcome is not known, the record keeps the possible
//! reservation.
//!
//! ```
//! use bigip_call::Call;
//! use bigip_execution::FileStore;
//! use bigip_execution::allocation::{Allocations, Family, FixtureAllocator, Proposal};
//!
//! # let folder = std::env::temp_dir().join(format!("bigip-allocation-doc-{}", std::process::id()));
//! let ipam = FixtureAllocator::new("ipam", "1").pool(
//!     "internet",
//!     "edge",
//!     "public-web",
//!     ["192.0.2.10".parse()?],
//! );
//! let journal = FileStore::open(&folder)?;
//! let allocations = Allocations::new(&journal, &ipam);
//! let proposal = Proposal {
//!     id: "checkout/public/v4".into(),
//!     scope: "internet".into(),
//!     pool: "edge".into(),
//!     purpose: "public-web".into(),
//!     family: Family::V4,
//!     address: None,
//!     units: 1,
//!     until: None,
//! };
//! let call = Call::new();
//! let held = allocations.reserve(&call, "release-42", &proposal, "0")?;
//! let held = allocations.check(&call, &held.id)?;
//! assert_eq!(held.allocation.unwrap().address, Some("192.0.2.10".parse()?));
//! # std::fs::remove_dir_all(folder)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod fixture;

pub use fixture::{Fault, FixtureAllocator};

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use bigip_call::{Call, Class, Delivery, Error, Problem, RunRef};
use serde::{Deserialize, Serialize};

use crate::{Store, now, run_id};

/// The provider that made an allocation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// The name of the provider, which is stable.
    pub name: String,
    /// The version of its operations and records.
    pub version: String,
}

/// An address family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    /// IPv4.
    V4,
    /// IPv6.
    V6,
}

impl Family {
    /// The family of an address.
    #[must_use]
    pub const fn of(address: IpAddr) -> Self {
        match address {
            IpAddr::V4(_) => Self::V4,
            IpAddr::V6(_) => Self::V6,
        }
    }
}

/// What a planner asks a provider for. It changes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    /// The address space that the provider is the authority for.
    pub scope: String,
    /// The purpose, such as `public-web`.
    pub purpose: String,
    /// The address family.
    pub family: Family,
    /// The tenant, the site, the environment and other labels.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// The largest number of candidates.
    pub limit: usize,
}

/// One pool or address that a provider can give, or the reason that it cannot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// The pool.
    pub pool: String,
    /// The address, for a provider that can reserve an exact value.
    pub address: Option<IpAddr>,
    /// The free units of the pool.
    pub free: u64,
    /// The code and the message of an exclusion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded: Option<(String, String)>,
}

/// The candidates at one revision of the provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidates {
    /// The revision, which [`AllocationProvider::reserve`] gets back.
    pub revision: String,
    /// Seconds since 1970 of the read.
    pub observed_at: u64,
    /// False if the provider did not examine all its pools.
    pub complete: bool,
    /// The candidates, the best first.
    pub candidates: Vec<Candidate>,
}

/// The allocation that a plan needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    /// The stable allocation ID: the deployment, the slot, the scope and the
    /// family of the address.
    pub id: String,
    /// The address space.
    pub scope: String,
    /// The pool.
    pub pool: String,
    /// The purpose.
    pub purpose: String,
    /// The address family.
    pub family: Family,
    /// The exact address. Without one, the provider selects the address, and
    /// the plan that uses it comes after the reservation.
    pub address: Option<IpAddr>,
    /// The number of units.
    pub units: u64,
    /// Seconds since 1970 when the reservation can expire. The provider can
    /// ignore it if it has no expiry.
    pub until: Option<u64>,
}

/// What a provider says of one operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// Reserved, and it can expire.
    Tentative,
    /// Reserved until a release.
    Committed,
    /// Released.
    Released,
    /// The time of the reservation passed.
    Expired,
    /// The provider refused the operation, and reserved nothing.
    Refused,
    /// The provider cannot prove the outcome. Use this also if it has no
    /// record of the operation, because a request can arrive late.
    Unknown,
}

/// The authoritative allocation of one operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allocation {
    /// The operation that reserved it.
    pub operation: String,
    /// Where it stands.
    pub status: Status,
    /// The epoch. Each change of the allocation makes it higher.
    pub epoch: u64,
    /// The address space.
    pub scope: String,
    /// The pool.
    pub pool: String,
    /// The address.
    pub address: Option<IpAddr>,
    /// The number of units.
    pub units: u64,
    /// Seconds since 1970 when it expires.
    pub until: Option<u64>,
    /// The ID of the record in the system of the provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    /// Why the provider refused. It must not contain a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Allocation {
    /// An operation that the provider refused.
    #[must_use]
    pub fn refused(operation: &str, proposal: &Proposal, reason: impl Into<String>) -> Self {
        Self {
            reason: Some(reason.into()),
            ..Self::without_effect(operation, proposal, Status::Refused)
        }
    }

    /// An operation whose outcome the provider cannot prove.
    #[must_use]
    pub fn unknown(operation: &str) -> Self {
        Self {
            operation: operation.into(),
            status: Status::Unknown,
            epoch: 0,
            scope: String::new(),
            pool: String::new(),
            address: None,
            units: 0,
            until: None,
            record: None,
            reason: None,
        }
    }

    fn without_effect(operation: &str, proposal: &Proposal, status: Status) -> Self {
        Self {
            status,
            scope: proposal.scope.clone(),
            pool: proposal.pool.clone(),
            ..Self::unknown(operation)
        }
    }

    /// True while the provider keeps the address for this operation.
    #[must_use]
    pub const fn reserves(&self) -> bool {
        matches!(self.status, Status::Tentative | Status::Committed)
    }
}

/// An allocator of the customer, which is the authority for its scopes.
///
/// Each change has the operation ID of the reservation and the epoch that the
/// caller expects. Refuse a change if the epoch is different. An error with the
/// delivery `not-sent` says that the provider did not get the request. After
/// each other error, the caller inspects the operation.
pub trait AllocationProvider: Send + Sync {
    /// The name and the version.
    fn identity(&self) -> Identity;

    /// True if this version can use the records of `version`.
    fn accepts(&self, version: &str) -> bool {
        self.identity().version == version
    }

    /// True if a second `reserve` with the same operation ID cannot make a
    /// second reservation.
    fn repeats(&self) -> bool {
        false
    }

    /// Reads the candidates.
    ///
    /// # Errors
    /// The problem of the provider.
    fn candidates(&self, call: &Call, query: &Query) -> Result<Candidates, Problem>;

    /// Reserves one candidate, if the revision did not change in a way that
    /// matters to it.
    ///
    /// # Errors
    /// The problem of the provider, with the delivery.
    fn reserve(
        &self,
        call: &Call,
        proposal: &Proposal,
        revision: &str,
        operation: &str,
    ) -> Result<Allocation, Problem>;

    /// Reads what the provider knows about one operation.
    ///
    /// # Errors
    /// The problem of the provider.
    fn inspect(&self, call: &Call, operation: &str) -> Result<Allocation, Problem>;

    /// Moves the expiry of a tentative reservation.
    ///
    /// # Errors
    /// The problem of the provider, with the delivery.
    fn renew(&self, call: &Call, held: &Allocation, until: u64) -> Result<Allocation, Problem>;

    /// Keeps a tentative reservation until its release, for these objects.
    ///
    /// # Errors
    /// The problem of the provider, with the delivery.
    fn commit(
        &self,
        call: &Call,
        held: &Allocation,
        binding: &Binding,
    ) -> Result<Allocation, Problem>;

    /// Releases a reservation. The provider can save the proof.
    ///
    /// # Errors
    /// The problem of the provider, with the delivery.
    fn release(&self, call: &Call, held: &Allocation, proof: &Proof)
    -> Result<Allocation, Problem>;
}

/// An object of a device that uses an allocation.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Object {
    /// The authority of the device. Name each peer that has its own object.
    pub authority: String,
    /// The kind, such as `ltm/virtual`.
    pub kind: String,
    /// The full path.
    pub name: String,
}

impl std::fmt::Display for Object {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} on {}", self.kind, self.name, self.authority)
    }
}

/// The objects that use an allocation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    /// The objects, one or more.
    pub objects: BTreeSet<Object>,
    /// Seconds since 1970 until which a rollback can need the address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_until: Option<u64>,
}

/// The evidence for a release.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    /// The objects that had no connection and took no new one, with the
    /// seconds since 1970 of the read.
    pub drained: BTreeMap<String, u64>,
    /// The objects that did not have the address in a later read.
    pub unused: BTreeSet<Object>,
    /// Seconds since 1970 of that read.
    pub observed_at: u64,
}

/// A change of a reservation without a proved outcome.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pending {
    /// Moves the expiry.
    Renew(u64),
    /// Keeps the reservation for these objects.
    Commit(Binding),
    /// Releases the reservation.
    Release(Proof),
}

/// Where the journal stands with one reservation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// The intent is saved, and the provider possibly has the request.
    Requested,
    /// The provider did not get the request.
    NotSent,
    /// The reservation agrees with the request.
    Held,
    /// The provider keeps an allocation that the request did not approve, or
    /// something else changed it.
    Changed,
    /// The provider refused the request.
    Refused,
    /// The reservation expired.
    Expired,
    /// The reservation was released.
    Released,
}

impl State {
    /// True while the provider keeps the address, or possibly keeps it.
    #[must_use]
    pub const fn reserves(self) -> bool {
        matches!(self, Self::Requested | Self::Held | Self::Changed)
    }
}

/// One reservation, as the journal keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// The operation ID, from the request ID of the program.
    pub id: String,
    /// The provider that got the request.
    pub provider: Identity,
    /// The approved request.
    pub proposal: Proposal,
    /// The revision of the candidates.
    pub revision: String,
    /// The state.
    pub state: State,
    /// The allocation that agrees with the request.
    pub allocation: Option<Allocation>,
    /// The allocation of the provider that does not agree with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed: Option<Allocation>,
    /// The change without a proved outcome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
    /// The objects that use the allocation, after its commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<Binding>,
    /// Each object that had no connection and took no new one, with the
    /// seconds since 1970 of the read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub drained: BTreeMap<String, u64>,
}

impl Record {
    /// The address of the reservation.
    #[must_use]
    pub fn address(&self) -> Option<IpAddr> {
        self.allocation.as_ref()?.address
    }

    /// True if the provider keeps the reservation until its release.
    #[must_use]
    pub fn is_committed(&self) -> bool {
        self.allocation
            .as_ref()
            .is_some_and(|held| held.status == Status::Committed)
    }

    fn is_releasing(&self) -> bool {
        matches!(self.pending, Some(Pending::Release(_)))
    }
}

/// The operation ID of a request ID.
#[must_use]
pub fn id_for(request_id: &str) -> String {
    format!("allocation-{}", &run_id(request_id)[4..])
}

/// The reservations of one provider in one journal.
#[derive(Clone, Copy)]
pub struct Allocations<'a> {
    store: &'a dyn Store,
    provider: &'a dyn AllocationProvider,
}

impl std::fmt::Debug for Allocations<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Allocations")
            .field("provider", &self.provider.identity())
            .finish_non_exhaustive()
    }
}

impl<'a> Allocations<'a> {
    /// Uses a provider with a journal.
    #[must_use]
    pub fn new(store: &'a dyn Store, provider: &'a dyn AllocationProvider) -> Self {
        Self { store, provider }
    }

    /// Reserves the approved allocation, or gives the reservation that this
    /// request already has.
    ///
    /// # Errors
    /// - `bigip.allocation.refused` if the provider refused it.
    /// - `bigip.allocation.changed` if the provider gave something else.
    /// - `bigip.allocation.held` if a different request has the allocation ID.
    /// - [`Error::InDoubt`] if the outcome is not known. Ask again with the same
    ///   request, or [recover](Self::recover).
    pub fn reserve(
        &self,
        call: &Call,
        request_id: &str,
        proposal: &Proposal,
        revision: &str,
    ) -> Result<Record, Error> {
        if request_id.is_empty()
            || proposal.id.is_empty()
            || proposal.scope.is_empty()
            || proposal.units == 0
            || proposal
                .address
                .is_some_and(|address| Family::of(address) != proposal.family)
            || !self.store.durable()
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.requirements",
                "a reservation needs a request ID, a durable journal, and a proposal with an ID, \
                 a scope, one unit or more and an address of its family",
            )
            .into());
        }
        let id = id_for(request_id);
        let _operation = self.lock(call, &id)?;
        if let Some(record) = self.store.get_allocation(&id)? {
            if record.proposal != *proposal {
                return Err(Problem::new(
                    Class::Conflict,
                    "bigip.request.reused",
                    "the request ID is bound to a different reservation",
                )
                .into());
            }
            self.check_provider(&record)?;
            return match record.state {
                State::NotSent => self.send(call, record, revision),
                State::Requested => match self.settle(call, record.clone(), None) {
                    Err(Error::InDoubt(_)) if self.provider.repeats() => {
                        let revision = record.revision.clone();
                        self.send(call, record, &revision)
                    }
                    settled => settled,
                },
                _ => standing(record),
            };
        }
        let record = Record {
            id,
            provider: self.provider.identity(),
            proposal: proposal.clone(),
            revision: revision.into(),
            state: State::NotSent,
            allocation: None,
            observed: None,
            pending: None,
            binding: None,
            drained: BTreeMap::new(),
        };
        self.send(call, record, revision)
    }

    /// Makes sure that the provider still has the approved reservation. Do this
    /// before each step that uses it.
    ///
    /// # Errors
    /// - `bigip.allocation.lost` if the reservation expired or was released.
    /// - `bigip.allocation.changed` if something else changed it.
    /// - The problem of the provider if it does not answer.
    pub fn check(&self, call: &Call, id: &str) -> Result<Record, Error> {
        let _operation = self.lock(call, id)?;
        let record = self.record(id)?;
        if record.state != State::Held || record.is_releasing() {
            return standing(record);
        }
        let found = self.inspect(call, &record)?;
        standing(self.save(record, found, None)?)
    }

    /// Moves the expiry of a tentative reservation.
    ///
    /// # Errors
    /// The errors of [`check`](Self::check), or [`Error::InDoubt`] if the
    /// outcome is not known. Ask again with the same expiry.
    pub fn renew(&self, call: &Call, id: &str, until: u64) -> Result<Record, Error> {
        let _operation = self.lock(call, id)?;
        let record = self.record(id)?;
        standing(self.change(call, record, &Pending::Renew(until))?)
    }

    /// Keeps the reservation until its release, for the objects that use it.
    /// Do this before the first step that exposes the address.
    ///
    /// # Errors
    /// - The errors of [`check`](Self::check).
    /// - `bigip.allocation.held` if other objects have the allocation.
    /// - [`Error::InDoubt`] if the outcome is not known. Ask again with the same
    ///   binding.
    pub fn commit(&self, call: &Call, id: &str, binding: &Binding) -> Result<Record, Error> {
        if binding.objects.is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.requirements",
                "a commit of an allocation needs the objects that use it",
            )
            .into());
        }
        let _operation = self.lock(call, id)?;
        let record = self.record(id)?;
        standing(self.change(call, record, &Pending::Commit(binding.clone()))?)
    }

    /// Records that these objects had no connection and took no new one.
    /// `objects` comes from a read of the devices.
    ///
    /// # Errors
    /// `bigip.allocation.in-use` for an object that is not in the binding, or
    /// the problem of the journal.
    pub fn drained(
        &self,
        call: &Call,
        id: &str,
        objects: &BTreeSet<Object>,
    ) -> Result<Record, Error> {
        let _operation = self.lock(call, id)?;
        let mut record = self.record(id)?;
        let bound = record.binding.as_ref().map(|binding| &binding.objects);
        if let Some(other) = objects
            .iter()
            .find(|object| bound.is_none_or(|bound| !bound.contains(object)))
        {
            return Err(in_use(&record, &format!("{other} is not in its binding")).into());
        }
        let time = now();
        record
            .drained
            .extend(objects.iter().map(|object| (object.to_string(), time)));
        self.store.put_allocation(&record)?;
        Ok(record)
    }

    /// Releases the reservation. `unused` has the objects that did not have the
    /// address in a read of the devices after the drain.
    ///
    /// # Errors
    /// - `bigip.allocation.in-use` if an estate transaction without a final
    ///   state has the reservation, if its rollback time did not pass, or if an
    ///   object has no proof of its drain or still has the address.
    /// - [`Error::InDoubt`] if the outcome is not known. Ask again.
    pub fn release(
        &self,
        call: &Call,
        id: &str,
        unused: &BTreeSet<Object>,
    ) -> Result<Record, Error> {
        let _operation = self.lock(call, id)?;
        let record = self.record(id)?;
        if !record.state.reserves() {
            return Ok(record);
        }
        // The same proof goes out again, so an earlier release has one content.
        let proof = match &record.pending {
            Some(Pending::Release(proof)) => proof.clone(),
            _ => self.proof(&record, unused)?,
        };
        let record = self.change(call, record, &Pending::Release(proof))?;
        if !record.state.reserves() {
            return Ok(record);
        }
        standing(record)
    }

    /// The proof that no active, uncertain or kept path has the address.
    fn proof(&self, record: &Record, unused: &BTreeSet<Object>) -> Result<Proof, Problem> {
        // Without an estate transaction, nothing proves that it never served.
        let (mut stages, mut decided) = (0, false);
        for estate in self.store.estates()? {
            if !estate.allocations.contains_key(&record.id) {
                continue;
            }
            if !estate.state.is_final() {
                return Err(in_use(record, &format!("{} is not complete", estate.id)));
            }
            stages += 1;
            decided |= estate.decision.is_some();
        }
        let served = decided || stages == 0;
        let time = now();
        let bound = record.binding.iter().chain(match &record.pending {
            Some(Pending::Commit(binding)) => Some(binding),
            _ => None,
        });
        for binding in bound {
            if let Some(until) = binding.keep_until.filter(|until| *until > time && served) {
                let left = until - time;
                return Err(in_use(
                    record,
                    &format!("a rollback can need it for {left} seconds more"),
                ));
            }
            for object in &binding.objects {
                if !unused.contains(object) {
                    return Err(in_use(record, &format!("{object} can still have it")));
                }
                if served && !record.drained.contains_key(&object.to_string()) {
                    return Err(in_use(record, &format!("{object} has no proof of a drain")));
                }
            }
        }
        Ok(Proof {
            drained: record.drained.clone(),
            unused: unused.clone(),
            observed_at: time,
        })
    }

    /// Does one change of a held reservation. The provider compares the epoch,
    /// so a request that arrives late cannot apply after a different change.
    fn change(&self, call: &Call, mut record: Record, wanted: &Pending) -> Result<Record, Error> {
        if record.pending.is_some() {
            let found = self.inspect(call, &record)?;
            record = self.save(record, found, None)?;
        }
        if done(&record, wanted) {
            return Ok(record);
        }
        let releases = matches!(wanted, Pending::Release(_));
        if releases {
            // An allocation that something else changed can also be released.
            if record.state == State::Changed {
                record.allocation = record.observed.take();
            } else if record.state != State::Held {
                return standing(record);
            }
        } else {
            record = standing(record)?;
        }
        match &record.pending {
            Some(pending) if pending != wanted => {
                return Err(in_doubt(&record, unknown(&record)));
            }
            None if record.is_committed() && !releases => {
                return Err(Problem::new(
                    Class::Conflict,
                    "bigip.allocation.held",
                    format!("other objects already have the allocation {}", record.id),
                )
                .into());
            }
            _ => {}
        }
        let Some(held) = record.allocation.clone() else {
            return Err(in_doubt(&record, unknown(&record)));
        };
        call.check()?;
        record.state = State::Held;
        record.pending = Some(wanted.clone());
        self.store.put_allocation(&record)?;
        let sent = match wanted {
            Pending::Renew(until) => self.provider.renew(call, &held, *until),
            Pending::Commit(binding) => self.provider.commit(call, &held, binding),
            Pending::Release(proof) => self.provider.release(call, &held, proof),
        };
        let cause = match sent {
            Ok(refused) if refused.status == Status::Refused => {
                record.pending = None;
                self.store.put_allocation(&record)?;
                let found = self.inspect(call, &record)?;
                record = self.save(record, found, None)?;
                if done(&record, wanted) {
                    return Ok(record);
                }
                standing(record)?;
                return Err(refusal(&held.operation, &refused).into());
            }
            Ok(found) => {
                record = self.save(record, found, None)?;
                None
            }
            Err(error) if error.delivery == Delivery::NotSent => {
                record.pending = None;
                self.store.put_allocation(&record)?;
                return Err(error.into());
            }
            Err(error) => {
                let found = self
                    .inspect(call, &record)
                    .map_err(|_| in_doubt(&record, error.clone()))?;
                record = self.save(record, found, Some(error.clone()))?;
                Some(error)
            }
        };
        if record.pending.is_some() {
            let cause = cause.unwrap_or_else(|| unknown(&record));
            return Err(in_doubt(&record, cause));
        }
        Ok(record)
    }

    /// Inspects each reservation of this provider without a proved outcome, and
    /// gives them all. It sends no change.
    ///
    /// # Errors
    /// The problem of the journal, or a call that was cancelled.
    pub fn recover(&self, call: &Call) -> Result<Vec<Record>, Error> {
        let mut records = Vec::new();
        for record in self.store.allocations()? {
            let open = record.state == State::Requested || record.pending.is_some();
            if !open || self.check_provider(&record).is_err() {
                continue;
            }
            call.check()?;
            let _operation = self.lock(call, &record.id)?;
            let record = self.record(&record.id)?;
            if let Ok(found) = self.inspect(call, &record) {
                // The state of the record tells the result.
                let _ = self.save(record.clone(), found, None);
            }
            records.push(self.record(&record.id)?);
        }
        Ok(records)
    }

    fn lock(&self, call: &Call, name: &str) -> Result<Box<dyn Send>, Problem> {
        self.store.allocation_lock(call, name)?.ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.journal.allocations",
                "the journal cannot exclude a different worker from a reservation",
            )
        })
    }

    fn record(&self, id: &str) -> Result<Record, Error> {
        let record = self.store.get_allocation(id)?.ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.allocation.absent",
                format!("the journal has no reservation {id}"),
            )
        })?;
        self.check_provider(&record)?;
        Ok(record)
    }

    /// Refuses a different allocator, or a version that cannot use the record.
    fn check_provider(&self, record: &Record) -> Result<(), Problem> {
        let own = self.provider.identity();
        if own.name == record.provider.name && self.provider.accepts(&record.provider.version) {
            return Ok(());
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.allocation.provider",
            format!(
                "{} {} made the reservation {}, and {} {} cannot use it",
                record.provider.name, record.provider.version, record.id, own.name, own.version
            ),
        )
        .target(record.id.clone()))
    }

    /// Refuses a second allocator for the scope, and a second reservation with
    /// the allocation ID.
    fn admit(&self, record: &Record) -> Result<(), Problem> {
        for other in self.store.allocations()? {
            if other.id == record.id
                || !other.state.reserves()
                || other.proposal.scope != record.proposal.scope
            {
                continue;
            }
            if other.provider.name != record.provider.name {
                return Err(Problem::new(
                    Class::Unsupported,
                    "bigip.allocation.provider",
                    format!(
                        "{} is the allocator of the scope {}, so {} cannot reserve in it",
                        other.provider.name, record.proposal.scope, record.provider.name
                    ),
                ));
            }
            if other.proposal.id == record.proposal.id {
                return Err(Problem::new(
                    Class::Conflict,
                    "bigip.allocation.held",
                    format!(
                        "{} already has the allocation {}",
                        other.id, other.proposal.id
                    ),
                )
                .target(other.id));
            }
        }
        Ok(())
    }

    fn send(&self, call: &Call, mut record: Record, revision: &str) -> Result<Record, Error> {
        {
            // The operation is locked first and the scope second, always.
            let _scope = self.lock(call, &format!("scope:{}", record.proposal.scope))?;
            self.admit(&record)?;
            call.check()?;
            record.revision = revision.into();
            record.state = State::Requested;
            self.store.put_allocation(&record)?;
        }
        match self
            .provider
            .reserve(call, &record.proposal, revision, &record.id)
        {
            Ok(found) => standing(self.save(record, found, None)?),
            Err(error) if error.delivery == Delivery::NotSent => {
                record.state = State::NotSent;
                self.store
                    .put_allocation(&record)
                    .map_err(|problem| in_doubt(&record, problem))?;
                Err(error.into())
            }
            Err(error) => self.settle(call, record, Some(error)),
        }
    }

    fn settle(&self, call: &Call, record: Record, cause: Option<Problem>) -> Result<Record, Error> {
        match self.inspect(call, &record) {
            Ok(found) => standing(self.save(record, found, cause)?),
            Err(error) => Err(in_doubt(&record, cause.unwrap_or(error))),
        }
    }

    fn inspect(&self, call: &Call, record: &Record) -> Result<Allocation, Problem> {
        self.provider.inspect(call, &record.id)
    }

    /// Saves what the provider said.
    fn save(
        &self,
        mut record: Record,
        found: Allocation,
        cause: Option<Problem>,
    ) -> Result<Record, Error> {
        if found.operation != record.id || found.status == Status::Unknown {
            return Err(in_doubt(&record, cause.unwrap_or_else(|| unknown(&record))));
        }
        let before = record.clone();
        match found.status {
            Status::Refused if record.allocation.is_none() => {
                record.state = State::Refused;
                record.observed = Some(found);
            }
            Status::Expired => record.state = State::Expired,
            Status::Released => record.state = State::Released,
            _ if agrees(&record, &found) => {
                if record
                    .allocation
                    .as_ref()
                    .is_some_and(|held| held.epoch != found.epoch)
                    && let Some(Pending::Commit(binding)) = record.pending.take()
                {
                    record.binding = Some(binding);
                }
                record.state = State::Held;
                record.allocation = Some(found);
            }
            _ => {
                record.state = State::Changed;
                record.observed = Some(found);
            }
        }
        if record.state != State::Held && record.state != State::Requested {
            record.pending = None;
        }
        if record != before {
            self.store
                .put_allocation(&record)
                .map_err(|problem| in_doubt(&record, problem))?;
        }
        Ok(record)
    }
}

/// True if the record already has what the change gives.
fn done(record: &Record, wanted: &Pending) -> bool {
    match wanted {
        Pending::Release(_) => !record.state.reserves(),
        _ if record.state != State::Held || record.is_releasing() => false,
        Pending::Renew(until) => {
            record.is_committed()
                || record.allocation.as_ref().and_then(|held| held.until) >= Some(*until)
        }
        Pending::Commit(binding) => record.binding.as_ref() == Some(binding),
    }
}

/// True if the provider keeps what the request approved. After the first
/// answer, only the pending change of this record can change the epoch.
fn agrees(record: &Record, found: &Allocation) -> bool {
    let proposal = &record.proposal;
    let requested = found.scope == proposal.scope
        && found.pool == proposal.pool
        && found.units == proposal.units
        && found
            .address
            .is_some_and(|address| Family::of(address) == proposal.family)
        && (proposal.address.is_none() || proposal.address == found.address);
    let Some(held) = &record.allocation else {
        return requested;
    };
    let changed = found.epoch > held.epoch
        && match &record.pending {
            Some(Pending::Renew(until)) => {
                found.until == Some(*until) && found.status == held.status
            }
            Some(Pending::Commit(_)) => found.status == Status::Committed,
            Some(Pending::Release(_)) | None => false,
        };
    let same =
        found.epoch == held.epoch && found.status == held.status && found.until == held.until;
    requested && found.address == held.address && (same || changed)
}

/// The record if a step can use it, or the reason that it cannot.
fn standing(record: Record) -> Result<Record, Error> {
    let problem = match record.state {
        State::Held if record.is_releasing() => Problem::new(
            Class::Conflict,
            "bigip.allocation.lost",
            format!("the release of the reservation {} started", record.id),
        ),
        State::Held => {
            let until = record
                .allocation
                .as_ref()
                .and_then(|held| held.until.filter(|_| held.status == Status::Tentative));
            if until.is_none_or(|until| until > now()) {
                return Ok(record);
            }
            Problem::new(
                Class::Conflict,
                "bigip.allocation.lost",
                format!("the time of the reservation {} passed", record.id),
            )
        }
        State::Requested => return Err(in_doubt(&record, unknown(&record))),
        State::Changed => Problem::new(
            Class::Stale,
            "bigip.allocation.changed",
            format!(
                "the provider {} does not have the approved allocation for {}",
                record.provider.name, record.id
            ),
        ),
        State::Refused => match &record.observed {
            Some(found) => refusal(&record.id, found),
            None => unknown(&record),
        },
        State::NotSent | State::Expired | State::Released => Problem::new(
            Class::Conflict,
            "bigip.allocation.lost",
            format!("the provider does not have the reservation {}", record.id),
        ),
    };
    Err(problem.target(record.id).into())
}

fn in_use(record: &Record, why: &str) -> Problem {
    Problem::new(
        Class::Conflict,
        "bigip.allocation.in-use",
        format!("the allocation {} cannot be released: {why}", record.id),
    )
    .target(record.id.clone())
}

fn refusal(id: &str, found: &Allocation) -> Problem {
    Problem::new(
        Class::Refused,
        "bigip.allocation.refused",
        found
            .reason
            .as_deref()
            .unwrap_or("the provider refused the operation"),
    )
    .target(id)
}

fn unknown(record: &Record) -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.allocation.unknown",
        format!(
            "the provider {} cannot prove the outcome of {}",
            record.provider.name, record.id
        ),
    )
}

fn in_doubt(record: &Record, cause: Problem) -> Error {
    Error::in_doubt(
        RunRef(record.id.clone()),
        record.id.clone(),
        cause.delivered(Delivery::MaybeDelivered),
    )
}

/// The addresses that the reservations of a scope keep, or possibly keep.
///
/// # Errors
/// The problem of the journal.
pub fn reserved(store: &dyn Store, scope: &str) -> Result<BTreeSet<IpAddr>, Problem> {
    Ok(store
        .allocations()?
        .into_iter()
        .filter(|record| record.state.reserves() && record.proposal.scope == scope)
        .flat_map(|record| {
            [&record.allocation, &record.observed]
                .into_iter()
                .flatten()
                .filter_map(|allocation| allocation.address)
                .chain(record.proposal.address)
                .collect::<Vec<_>>()
        })
        .collect())
}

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
    /// The new expiry of a renewal without a proved outcome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renewing: Option<u64>,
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
            renewing: None,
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
        if record.state != State::Held {
            return standing(record);
        }
        let found = self.inspect(call, &record)?;
        self.adopt(record, found, None)
    }

    /// Moves the expiry of a tentative reservation.
    ///
    /// # Errors
    /// The errors of [`check`](Self::check), or [`Error::InDoubt`] if the
    /// outcome is not known. Ask again with the same expiry.
    pub fn renew(&self, call: &Call, id: &str, until: u64) -> Result<Record, Error> {
        let _operation = self.lock(call, id)?;
        let mut record = self.record(id)?;
        if record.state != State::Held {
            return standing(record);
        }
        if let Some(pending) = record.renewing {
            let found = self.inspect(call, &record)?;
            record = self.adopt(record, found, None)?;
            if record.renewing.is_some() && pending != until {
                return Err(in_doubt(&record, unknown(&record)));
            }
        }
        let Some(held) = record.allocation.clone() else {
            return Err(in_doubt(&record, unknown(&record)));
        };
        if held.status == Status::Committed || held.until >= Some(until) {
            return Ok(record);
        }
        call.check()?;
        record.renewing = Some(until);
        self.store.put_allocation(&record)?;
        // The provider compares the epoch, so a renewal that arrives late
        // cannot apply after a different change.
        match self.provider.renew(call, &held, until) {
            Ok(refused) if refused.status == Status::Refused => {
                record.renewing = None;
                self.store.put_allocation(&record)?;
                let found = self.inspect(call, &record)?;
                self.adopt(record, found, None)?;
                Err(refusal(id, &refused).into())
            }
            Ok(found) => self.adopt(record, found, None),
            Err(error) if error.delivery == Delivery::NotSent => {
                record.renewing = None;
                self.store.put_allocation(&record)?;
                Err(error.into())
            }
            Err(error) => {
                let found = self
                    .inspect(call, &record)
                    .map_err(|_| in_doubt(&record, error.clone()))?;
                let record = self.adopt(record, found, Some(error.clone()))?;
                if record.renewing.is_some() {
                    return Err(in_doubt(&record, error));
                }
                Ok(record)
            }
        }
    }

    /// Inspects each reservation of this provider without a proved outcome, and
    /// gives them all. It sends no change.
    ///
    /// # Errors
    /// The problem of the journal, or a call that was cancelled.
    pub fn recover(&self, call: &Call) -> Result<Vec<Record>, Error> {
        let mut records = Vec::new();
        for record in self.store.allocations()? {
            let open = record.state == State::Requested || record.renewing.is_some();
            if !open || self.check_provider(&record).is_err() {
                continue;
            }
            call.check()?;
            let _operation = self.lock(call, &record.id)?;
            let record = self.record(&record.id)?;
            if let Ok(found) = self.inspect(call, &record) {
                // The state of the record tells the result.
                let _ = self.adopt(record.clone(), found, None);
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
            Ok(found) => self.adopt(record, found, None),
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
            Ok(found) => self.adopt(record, found, cause),
            Err(error) => Err(in_doubt(&record, cause.unwrap_or(error))),
        }
    }

    fn inspect(&self, call: &Call, record: &Record) -> Result<Allocation, Problem> {
        self.provider.inspect(call, &record.id)
    }

    /// Saves what the provider said, and gives the result of the record.
    fn adopt(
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
                {
                    record.renewing = None;
                }
                record.state = State::Held;
                record.allocation = Some(found);
            }
            _ => {
                record.state = State::Changed;
                record.observed = Some(found);
            }
        }
        if !record.state.reserves() || record.state == State::Changed {
            record.renewing = None;
        }
        if record != before {
            self.store
                .put_allocation(&record)
                .map_err(|problem| in_doubt(&record, problem))?;
        }
        standing(record)
    }
}

/// True if the provider keeps what the request approved. After the first
/// answer, only a renewal of this record can change the epoch.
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
    let renewed = record.renewing.is_some()
        && found.epoch > held.epoch
        && found.until == record.renewing
        && found.status == held.status;
    let same =
        found.epoch == held.epoch && found.status == held.status && found.until == held.until;
    requested && found.address == held.address && (same || renewed)
}

/// The record if a step can use it, or the reason that it cannot.
fn standing(record: Record) -> Result<Record, Error> {
    let problem = match record.state {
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

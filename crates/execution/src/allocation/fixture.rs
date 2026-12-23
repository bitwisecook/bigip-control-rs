// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An allocator in this process, to test a program without an IPAM.

use std::collections::{BTreeMap, VecDeque};
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bigip_call::{Call, Class, Delivery, Problem};

use super::{
    Allocation, AllocationProvider, Binding, Candidate, Candidates, Family, Identity, Proof,
    Proposal, Query, Status,
};
use crate::now;

/// A failure of the next request of a [`FixtureAllocator`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The request does not arrive.
    NotSent,
    /// The change is done, and its reply is lost.
    LostReply,
    /// The change is not done, and the caller cannot know it.
    LostRequest,
}

#[derive(Debug)]
struct Pool {
    scope: String,
    purpose: String,
    addresses: Vec<IpAddr>,
}

#[derive(Debug, Default)]
struct Inner {
    revision: u64,
    /// Seconds that the clock of the fixture is ahead.
    ahead: u64,
    pools: BTreeMap<String, Pool>,
    allocations: BTreeMap<String, Allocation>,
    faults: VecDeque<Fault>,
    silent: bool,
    requests: Vec<String>,
}

impl Inner {
    fn free(&self, pool: &Pool) -> Vec<IpAddr> {
        let used: Vec<_> = self
            .allocations
            .values()
            .filter(|other| other.reserves() && other.scope == pool.scope)
            .filter_map(|other| other.address)
            .collect();
        let mut free = pool.addresses.clone();
        free.retain(|address| !used.contains(address));
        free
    }

    fn expire(&mut self) {
        let now = now() + self.ahead;
        for held in self.allocations.values_mut() {
            if held.status == Status::Tentative && held.until.is_some_and(|until| until <= now) {
                held.status = Status::Expired;
                held.epoch += 1;
                self.revision += 1;
            }
        }
    }
}

/// An allocator with pools of addresses. It reserves an exact address or
/// selects the first free one, and its reservations can expire.
#[derive(Debug)]
pub struct FixtureAllocator {
    identity: Identity,
    repeats: bool,
    inner: Mutex<Inner>,
}

impl FixtureAllocator {
    /// An allocator without pools.
    #[must_use]
    pub fn new(name: &str, version: &str) -> Self {
        Self {
            identity: Identity {
                name: name.into(),
                version: version.into(),
            },
            repeats: false,
            inner: Mutex::default(),
        }
    }

    /// Adds a pool to a scope.
    #[must_use]
    pub fn pool(
        self,
        scope: &str,
        name: &str,
        purpose: &str,
        addresses: impl IntoIterator<Item = IpAddr>,
    ) -> Self {
        self.inner().pools.insert(
            name.into(),
            Pool {
                scope: scope.into(),
                purpose: purpose.into(),
                addresses: addresses.into_iter().collect(),
            },
        );
        self
    }

    /// Lets a second request with one operation ID give the first reservation.
    #[must_use]
    pub fn repeatable(mut self) -> Self {
        self.repeats = true;
        self
    }

    /// Makes the next change fail.
    pub fn fail(&self, fault: Fault) {
        self.inner().faults.push_back(fault);
    }

    /// Stops or starts the answers to [`AllocationProvider::inspect`].
    pub fn silent(&self, silent: bool) {
        self.inner().silent = silent;
    }

    /// Moves the clock of the fixture.
    pub fn advance(&self, seconds: u64) {
        self.inner().ahead += seconds;
    }

    /// Changes an allocation without the program, as an operator does.
    pub fn alter(&self, operation: &str, change: impl FnOnce(&mut Allocation)) {
        let mut inner = self.inner();
        if let Some(held) = inner.allocations.get_mut(operation) {
            change(held);
            held.epoch += 1;
            inner.revision += 1;
        }
    }

    /// The requests that arrived, in order, such as `reserve allocation-1`.
    #[must_use]
    pub fn requests(&self) -> Vec<String> {
        self.inner().requests.clone()
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes a reservation of the expected epoch. `change` gives false if the
    /// status does not permit it.
    fn update(
        &self,
        name: &str,
        held: &Allocation,
        change: impl FnOnce(&mut Allocation) -> bool,
    ) -> Result<Allocation, Problem> {
        self.change(name, &held.operation, |inner| {
            let own = inner.allocations.get(&held.operation);
            let next = own.filter(|own| own.epoch == held.epoch).cloned();
            if let Some(mut next) = next
                && change(&mut next)
            {
                next.epoch += 1;
                inner.revision += 1;
                inner
                    .allocations
                    .insert(held.operation.clone(), next.clone());
                return next;
            }
            Allocation {
                status: Status::Refused,
                reason: Some("the reservation is not as expected".into()),
                ..held.clone()
            }
        })
    }

    /// Does one change, with the next fault.
    fn change(
        &self,
        name: &str,
        operation: &str,
        change: impl FnOnce(&mut Inner) -> Allocation,
    ) -> Result<Allocation, Problem> {
        let mut inner = self.inner();
        let fault = inner.faults.pop_front();
        if fault == Some(Fault::NotSent) {
            return Err(lost(Delivery::NotSent));
        }
        if fault == Some(Fault::LostRequest) {
            return Err(lost(Delivery::MaybeDelivered));
        }
        inner.requests.push(format!("{name} {operation}"));
        inner.expire();
        let result = change(&mut inner);
        if fault == Some(Fault::LostReply) {
            return Err(lost(Delivery::MaybeDelivered));
        }
        Ok(result)
    }
}

fn lost(delivery: Delivery) -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.allocation.unknown",
        "the fixture allocator did not answer",
    )
    .delivered(delivery)
}

impl AllocationProvider for FixtureAllocator {
    fn identity(&self) -> Identity {
        self.identity.clone()
    }

    fn repeats(&self) -> bool {
        self.repeats
    }

    fn candidates(&self, _call: &Call, query: &Query) -> Result<Candidates, Problem> {
        let mut inner = self.inner();
        inner.expire();
        let mut candidates = Vec::new();
        for (name, pool) in &inner.pools {
            if pool.scope != query.scope {
                continue;
            }
            let mut free = inner.free(pool);
            free.retain(|address| Family::of(*address) == query.family);
            let excluded = if pool.purpose != query.purpose {
                Some(("purpose", format!("the pool is for {}", pool.purpose)))
            } else if free.is_empty() {
                Some(("full", "the pool has no free address".to_owned()))
            } else {
                None
            };
            candidates.push(Candidate {
                pool: name.clone(),
                address: free.first().copied().filter(|_| excluded.is_none()),
                free: free.len() as u64,
                excluded: excluded.map(|(code, message)| (code.into(), message)),
            });
        }
        candidates.sort_by_key(|candidate| candidate.excluded.is_some());
        let complete = candidates.len() <= query.limit;
        candidates.truncate(query.limit);
        Ok(Candidates {
            revision: inner.revision.to_string(),
            observed_at: now() + inner.ahead,
            complete,
            candidates,
        })
    }

    fn reserve(
        &self,
        _call: &Call,
        proposal: &Proposal,
        _revision: &str,
        operation: &str,
    ) -> Result<Allocation, Problem> {
        let repeats = self.repeats;
        self.change("reserve", operation, |inner| {
            if let Some(held) = inner.allocations.get(operation).filter(|_| repeats) {
                return held.clone();
            }
            let free = inner
                .pools
                .get(&proposal.pool)
                .filter(|pool| pool.scope == proposal.scope)
                .map_or_default(|pool| inner.free(pool));
            let address = free
                .into_iter()
                .filter(|address| Family::of(*address) == proposal.family)
                .find(|address| proposal.address.is_none_or(|exact| exact == *address));
            inner.revision += 1;
            let result = match address {
                Some(address) if proposal.units == 1 => Allocation {
                    operation: operation.into(),
                    status: Status::Tentative,
                    epoch: 1,
                    scope: proposal.scope.clone(),
                    pool: proposal.pool.clone(),
                    address: Some(address),
                    units: 1,
                    until: proposal.until,
                    record: Some(format!("fixture-{}", inner.revision)),
                    reason: None,
                },
                _ => Allocation::refused(operation, proposal, "the address is not free"),
            };
            inner.allocations.insert(operation.into(), result.clone());
            result
        })
    }

    fn inspect(&self, _call: &Call, operation: &str) -> Result<Allocation, Problem> {
        let mut inner = self.inner();
        inner.expire();
        if inner.silent {
            return Err(lost(Delivery::MaybeDelivered));
        }
        Ok(inner
            .allocations
            .get(operation)
            .cloned()
            .unwrap_or_else(|| Allocation::unknown(operation)))
    }

    fn renew(&self, _call: &Call, held: &Allocation, until: u64) -> Result<Allocation, Problem> {
        self.update("renew", held, |own| {
            own.until = Some(until);
            own.status == Status::Tentative
        })
    }

    fn commit(
        &self,
        _call: &Call,
        held: &Allocation,
        _binding: &Binding,
    ) -> Result<Allocation, Problem> {
        self.update("commit", held, |own| {
            own.until = None;
            std::mem::replace(&mut own.status, Status::Committed) == Status::Tentative
        })
    }

    fn release(
        &self,
        _call: &Call,
        held: &Allocation,
        _proof: &Proof,
    ) -> Result<Allocation, Problem> {
        self.update("release", held, |own| {
            let reserved = own.reserves();
            own.status = Status::Released;
            reserved
        })
    }
}

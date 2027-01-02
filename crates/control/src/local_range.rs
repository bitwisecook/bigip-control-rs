// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Exclusive, durable allocation over a locally owned address range.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
    path::Path,
    sync::Mutex,
};

use bigip_call::{Call, Class, Delivery, Problem, clock};
use bigip_execution::allocation::{
    Allocation, AllocationProvider, Binding, Candidate, Candidates, Family, Identity, Proof,
    Proposal, Query, Status,
};
use bigip_journal::Store;
use bigip_orchestrator::estate::{definitions::Digest, history::reservation};

use crate::estate_allocation::{
    EstateCompensation, EstateCompensationProvider, EstateCompensationReceipt,
};

/// The exact scope and occupancy evidence managed by a local allocator. Fixed
/// self addresses, other owners' claims and forbidden addresses are excluded
/// before opening the allocator. Every participant in this physical range must
/// use its journal.
#[derive(Debug)]
pub struct LocalRangeConfig {
    pub name: String,
    pub scope: String,
    pub pool: String,
    pub purposes: BTreeSet<String>,
    pub addresses: BTreeSet<IpAddr>,
    pub excluded: BTreeSet<IpAddr>,
    pub release_evidence_seconds: u64,
}

/// An exclusive local address provider with durable original-operation lookup.
/// Holds remain reserved until an authorised release with positive non-use
/// evidence. They are never automatically returned by timing out a caller.
pub struct LocalRange {
    store: Mutex<Store>,
    config: LocalRangeConfig,
    fingerprint: Digest,
}

impl std::fmt::Debug for LocalRange {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("LocalRange")
            .field("scope", &self.config.scope)
            .finish_non_exhaustive()
    }
}

type Entry = (Proposal, Allocation, Option<Binding>);

struct State {
    previous: Option<Vec<u8>>,
    revision: u64,
    entries: BTreeMap<String, Entry>,
    compensations: BTreeMap<Digest, EstateCompensationReceipt>,
}

/// Allocator images written before receipts were added have three fields.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Stored {
    WithCompensations(
        Digest,
        u64,
        BTreeMap<String, Entry>,
        BTreeMap<Digest, EstateCompensationReceipt>,
    ),
    Allocations(Digest, u64, BTreeMap<String, Entry>),
}

impl LocalRange {
    /// Open an existing exclusive allocator or initialise a durable range.
    ///
    /// # Errors
    /// Empty or invalid scope, changed range, unavailable journal or invalid
    /// stored state.
    pub fn open(
        directory: &Path,
        key: &[u8; 32],
        config: LocalRangeConfig,
    ) -> Result<Self, Problem> {
        if config.name.is_empty()
            || config.scope.is_empty()
            || config.pool.is_empty()
            || config.addresses.is_empty()
            || config.purposes.is_empty()
            || config.purposes.iter().any(String::is_empty)
            || !config.excluded.is_subset(&config.addresses)
            || config.release_evidence_seconds == 0
        {
            return Err(invalid(
                "the local allocator needs an exact range, exclusions, pool and purpose",
            ));
        }
        let fingerprint = Digest::of(
            "estate.local-range",
            &(
                &config.name,
                &config.scope,
                &config.pool,
                &config.purposes,
                &config.addresses,
                &config.excluded,
                config.release_evidence_seconds,
            ),
        )
        .map_err(|_| invalid("the local range could not be encoded"))?;
        let store = Store::open(
            directory,
            key,
            &["estate-local-range/v1"],
            std::iter::empty::<&str>(),
        )
        .map_err(|error| storage(&error))?;
        let range = Self {
            store: Mutex::new(store),
            config,
            fingerprint,
        };
        {
            let store = range
                .store
                .lock()
                .map_err(|_| invalid("the allocator lock was lost"))?;
            range.read(&store)?;
        }
        Ok(range)
    }

    fn read(&self, store: &Store) -> Result<State, Problem> {
        let previous = store
            .read()
            .map_err(|error| storage(&error))?
            .map(|bytes| bytes.to_vec());
        let Some(bytes) = &previous else {
            return Ok(State {
                previous,
                revision: 0,
                entries: BTreeMap::new(),
                compensations: BTreeMap::new(),
            });
        };
        let stored = serde_json::from_slice(bytes)
            .map_err(|_| invalid("the local allocator state could not be decoded"))?;
        let (fingerprint, revision, entries, compensations) = match stored {
            Stored::WithCompensations(fingerprint, revision, entries, compensations) => {
                (fingerprint, revision, entries, compensations)
            }
            Stored::Allocations(fingerprint, revision, entries) => {
                (fingerprint, revision, entries, BTreeMap::new())
            }
        };
        if self.fingerprint != fingerprint {
            return Err(conflict(
                "the journal is already bound to another address range",
            ));
        }
        Ok(State {
            previous,
            revision,
            entries,
            compensations,
        })
    }

    fn save(&self, store: &mut Store, state: &State) -> Result<(), Problem> {
        let revision = state
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("the local allocator revision overflowed"))?;
        let bytes = if state.compensations.is_empty() {
            serde_json::to_vec(&(self.fingerprint, revision, &state.entries))
        } else {
            serde_json::to_vec(&(
                self.fingerprint,
                revision,
                &state.entries,
                &state.compensations,
            ))
        }
        .map_err(|_| invalid("the local allocator state could not be encoded"))?;
        if !store
            .commit_if(state.previous.as_deref(), &bytes, false)
            .map_err(|error| storage(&error))?
        {
            return Err(conflict(
                "the range changed while committing the allocation",
            ));
        }
        Ok(())
    }

    fn modify(
        &self,
        call: &Call,
        held: &Allocation,
        change: impl FnOnce(&mut Entry) -> Result<(), Problem>,
    ) -> Result<Allocation, Problem> {
        call.check()?;
        let mut store = self
            .store
            .lock()
            .map_err(|_| invalid("the allocator lock was lost"))?;
        let mut state = self.read(&store)?;
        let entry = state
            .entries
            .get_mut(&held.operation)
            .ok_or_else(|| conflict("the original address operation was not found"))?;
        if entry.1 != *held || !entry.1.reserves() {
            return Err(conflict("the address reservation changed"));
        }
        change(entry)?;
        entry.1.epoch = entry
            .1
            .epoch
            .checked_add(1)
            .ok_or_else(|| invalid("the allocation epoch overflowed"))?;
        let result = entry.1.clone();
        self.save(&mut store, &state)?;
        Ok(result)
    }

    fn revision(&self, revision: u64) -> String {
        format!("{}:{revision}", self.fingerprint)
    }
}

impl AllocationProvider for LocalRange {
    fn identity(&self) -> Identity {
        Identity {
            name: self.config.name.clone(),
            version: "local-range@1".into(),
        }
    }

    fn repeats(&self) -> bool {
        true
    }

    fn candidates(&self, call: &Call, query: &Query) -> Result<Candidates, Problem> {
        call.check()?;
        if query.scope != self.config.scope
            || !self.config.purposes.contains(&query.purpose)
            || query.limit == 0
        {
            return Err(invalid("the allocation query is outside the local range"));
        }
        let store = self
            .store
            .lock()
            .map_err(|_| invalid("the allocator lock was lost"))?;
        let state = self.read(&store)?;
        let occupied = occupied(&state);
        let mut available = self.config.addresses.iter().filter(|address| {
            Family::of(**address) == query.family
                && !self.config.excluded.contains(*address)
                && !occupied.contains(*address)
        });
        let candidates = available
            .by_ref()
            .take(query.limit)
            .map(|address| Candidate {
                pool: self.config.pool.clone(),
                address: Some(*address),
                free: 1,
                excluded: None,
            })
            .collect();
        Ok(Candidates {
            revision: self.revision(state.revision),
            observed_at: clock::since_epoch().as_secs(),
            complete: available.next().is_none(),
            candidates,
        })
    }

    fn reserve(
        &self,
        call: &Call,
        proposal: &Proposal,
        revision: &str,
        operation: &str,
    ) -> Result<Allocation, Problem> {
        call.check()?;
        let mut store = self
            .store
            .lock()
            .map_err(|_| invalid("the allocator lock was lost"))?;
        let mut state = self.read(&store)?;
        if let Some((original, allocation, _)) = state.entries.get(operation) {
            return if original == proposal {
                Ok(allocation.clone())
            } else {
                Err(conflict("the operation ID is bound to another slot"))
            };
        }
        if revision != self.revision(state.revision) {
            return Err(conflict("the reviewed range revision changed"));
        }
        let address = proposal.address.filter(|address| {
            Family::of(*address) == proposal.family && self.config.addresses.contains(address)
        });
        let Some(address) = address.filter(|_| {
            proposal.scope == self.config.scope
                && proposal.pool == self.config.pool
                && self.config.purposes.contains(&proposal.purpose)
                && proposal.units == 1
                && !proposal.id.is_empty()
                && !operation.is_empty()
        }) else {
            return Err(invalid(
                "the reviewed operation is outside the allocator's exact range",
            ));
        };
        if self.config.excluded.contains(&address)
            || occupied(&state).contains(&address)
            || state
                .entries
                .values()
                .any(|(prior, allocation, _)| prior.id == proposal.id && allocation.reserves())
        {
            return Err(conflict("the address or allocation slot is already held"));
        }
        let allocation = Allocation {
            operation: operation.into(),
            status: Status::Committed,
            epoch: 1,
            scope: proposal.scope.clone(),
            pool: proposal.pool.clone(),
            address: Some(address),
            units: 1,
            until: None,
            record: Some(operation.into()),
            reason: None,
        };
        state.entries.insert(
            operation.into(),
            (proposal.clone(), allocation.clone(), None),
        );
        self.save(&mut store, &state)?;
        Ok(allocation)
    }

    fn inspect(&self, call: &Call, operation: &str) -> Result<Allocation, Problem> {
        call.check()?;
        let store = self
            .store
            .lock()
            .map_err(|_| invalid("the allocator lock was lost"))?;
        Ok(self.read(&store)?.entries.get(operation).map_or_else(
            || Allocation::unknown(operation),
            |(_, allocation, _)| allocation.clone(),
        ))
    }

    fn renew(&self, _: &Call, _: &Allocation, _: u64) -> Result<Allocation, Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.allocation.provider",
            "the local range issues durable holds without an expiry",
        ))
    }

    fn commit(
        &self,
        call: &Call,
        held: &Allocation,
        binding: &Binding,
    ) -> Result<Allocation, Problem> {
        self.modify(call, held, |entry| {
            if binding.objects.is_empty() || entry.2.as_ref().is_some_and(|prior| prior != binding)
            {
                return Err(conflict("the address has different protected consumers"));
            }
            entry.2 = Some(binding.clone());
            Ok(())
        })
    }

    fn release(
        &self,
        call: &Call,
        held: &Allocation,
        proof: &Proof,
    ) -> Result<Allocation, Problem> {
        let now = clock::since_epoch().as_secs();
        self.modify(call, held, |entry| {
            if proof.observed_at > now
                || now.saturating_sub(proof.observed_at) > self.config.release_evidence_seconds
                || entry.2.as_ref().is_none_or(|binding| {
                    binding.keep_until.is_some_and(|until| until > now)
                        || !binding.objects.is_subset(&proof.unused)
                        || binding.objects.iter().any(|object| {
                            proof
                                .drained
                                .get(&object.to_string())
                                .is_none_or(|drained| *drained > proof.observed_at)
                        })
                })
            {
                return Err(conflict(
                    "a current drain and non-use proof is required for every bound consumer",
                ));
            }
            entry.1.status = Status::Released;
            Ok(())
        })
    }
}

impl EstateCompensationProvider for LocalRange {
    fn release_unused(
        &self,
        call: &Call,
        request: &EstateCompensation,
    ) -> Result<EstateCompensationReceipt, Problem> {
        call.check()?;
        let mut store = self
            .store
            .lock()
            .map_err(|_| invalid("the allocator lock was lost"))?;
        let mut state = self.read(&store)?;
        if let Some(recorded) = state.compensations.get(&request.attempt) {
            if &recorded.request != request {
                return Err(conflict("the release attempt is bound to another right"));
            }
            return Ok(recorded.clone());
        }
        let attempt = reservation::compensation_attempt(
            request.operation,
            request.binding.epoch,
            request.approval,
        )
        .map_err(|_| invalid("the release attempt could not be represented"))?;
        if attempt != request.attempt {
            return Err(conflict("the release attempt differs from its approval"));
        }
        let now = clock::since_epoch().as_secs();
        if !(request.observed..request.expires).contains(&now)
            || now.saturating_sub(request.observed) > self.config.release_evidence_seconds
            || request.provider.instance != self.config.name
            || request.provider.revision != self.identity().version
            || request.provider.scope != self.config.scope
            || request.provider.pool != self.config.pool
            || request.binding.lifetime != reservation::Lifetime::Permanent
        {
            return Err(conflict("the reviewed release proof or range is stale"));
        }
        let (_, allocation, binding) = state
            .entries
            .get_mut(&request.operation.to_string())
            .ok_or_else(|| conflict("the original address operation was not found"))?;
        if binding.is_some()
            || allocation.status != Status::Committed
            || allocation.scope != request.provider.scope
            || allocation.pool != request.provider.pool
            || allocation.address != Some(request.address)
            || allocation.units != 1
            || allocation.epoch != request.binding.epoch
            || allocation.record.as_ref() != Some(&request.binding.provider_record)
        {
            return Err(conflict(
                "the unused address right has changed or has protected consumers",
            ));
        }
        allocation.status = Status::Released;
        allocation.epoch = allocation
            .epoch
            .checked_add(1)
            .ok_or_else(|| invalid("the allocation epoch overflowed"))?;
        let receipt = EstateCompensationReceipt {
            request: request.clone(),
            released_epoch: allocation.epoch,
        };
        state.compensations.insert(request.attempt, receipt.clone());
        self.save(&mut store, &state)?;
        Ok(receipt)
    }

    fn inspect_release(
        &self,
        call: &Call,
        operation: Digest,
        attempt: Digest,
    ) -> Result<Option<EstateCompensationReceipt>, Problem> {
        call.check()?;
        let store = self
            .store
            .lock()
            .map_err(|_| invalid("the allocator lock was lost"))?;
        let result = self.read(&store)?.compensations.get(&attempt).cloned();
        if result
            .as_ref()
            .is_some_and(|receipt| receipt.request.operation != operation)
        {
            return Err(conflict("the release attempt is bound to another right"));
        }
        Ok(result)
    }
}

fn occupied(state: &State) -> BTreeSet<IpAddr> {
    state
        .entries
        .values()
        .filter(|(_, allocation, _)| allocation.reserves())
        .filter_map(|(_, allocation, _)| allocation.address)
        .collect()
}

fn invalid(message: &str) -> Problem {
    Problem::new(Class::Invalid, "bigip.allocation.provider", message)
}
fn conflict(message: &str) -> Problem {
    Problem::new(Class::Conflict, "bigip.allocation.provider", message)
}
fn storage(error: &bigip_journal::JournalError) -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.journal.allocations",
        error.to_string(),
    )
    .delivered(Delivery::MaybeDelivered)
}

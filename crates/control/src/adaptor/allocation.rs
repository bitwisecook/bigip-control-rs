// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The reservations of an allocator, in the async form.

use bigip_call::{Call, Error};
use bigip_execution::allocation::{Binding, Candidates, Proposal, Query, Record};

use crate::blocking;
use crate::pool;

/// The reservations of one allocator, in the async form. The provider runs on
/// the bounded pool.
#[derive(Clone, Debug)]
pub struct Allocations(pub(super) blocking::Allocations);

impl Allocations {
    async fn with<T: Send + 'static>(
        &self,
        call: &Call,
        work: impl FnOnce(&blocking::Allocations, &Call) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let (inner, call) = (self.0.clone(), call.clone());
        pool::run(move || work(&inner, &call)).await
    }

    /// Reads the candidates.
    ///
    /// # Errors
    /// As [`blocking::Allocations::candidates`].
    pub async fn candidates(&self, call: &Call, query: &Query) -> Result<Candidates, Error> {
        let query = query.clone();
        self.with(call, move |inner, call| inner.candidates(call, &query))
            .await
    }

    /// Reserves the approved allocation.
    ///
    /// # Errors
    /// As [`blocking::Allocations::reserve`].
    pub async fn reserve(
        &self,
        call: &Call,
        request_id: &str,
        proposal: &Proposal,
        revision: &str,
    ) -> Result<Record, Error> {
        let (request, proposal, revision) =
            (request_id.to_owned(), proposal.clone(), revision.to_owned());
        self.with(call, move |inner, call| {
            inner.reserve(call, &request, &proposal, &revision)
        })
        .await
    }

    /// Makes sure that the provider still has the reservation.
    ///
    /// # Errors
    /// As [`blocking::Allocations::check`].
    pub async fn check(&self, call: &Call, id: &str) -> Result<Record, Error> {
        let id = id.to_owned();
        self.with(call, move |inner, call| inner.check(call, &id))
            .await
    }

    /// Moves the expiry of a tentative reservation.
    ///
    /// # Errors
    /// As [`blocking::Allocations::renew`].
    pub async fn renew(&self, call: &Call, id: &str, until: u64) -> Result<Record, Error> {
        let id = id.to_owned();
        self.with(call, move |inner, call| inner.renew(call, &id, until))
            .await
    }

    /// Keeps a reservation until its release.
    ///
    /// # Errors
    /// As [`blocking::Allocations::commit`].
    pub async fn commit(&self, call: &Call, id: &str, binding: &Binding) -> Result<Record, Error> {
        let (id, binding) = (id.to_owned(), binding.clone());
        self.with(call, move |inner, call| inner.commit(call, &id, &binding))
            .await
    }

    /// Inspects each reservation without a proved outcome.
    ///
    /// # Errors
    /// As [`blocking::Allocations::recover`].
    pub async fn recover(&self, call: &Call) -> Result<Vec<Record>, Error> {
        self.with(call, blocking::Allocations::recover).await
    }

    /// Records the drain of the virtual servers that use the allocation.
    ///
    /// # Errors
    /// As [`blocking::Allocations::drain`].
    pub async fn drain(&self, call: &Call, id: &str) -> Result<Record, Error> {
        let id = id.to_owned();
        self.with(call, move |inner, call| inner.drain(call, &id))
            .await
    }

    /// Releases a reservation that no object has.
    ///
    /// # Errors
    /// As [`blocking::Allocations::release`].
    pub async fn release(&self, call: &Call, id: &str) -> Result<Record, Error> {
        let id = id.to_owned();
        self.with(call, move |inner, call| inner.release(call, &id))
            .await
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Versioned broker routing for logical work and the original attempt fence.

use std::collections::BTreeMap;

use bigip_estate::definitions::Digest;
use serde::{Deserialize, Serialize};

use super::{
    Committed, ConditionalStore, History, HistoryError, Image, Progress, QualifiedAttempt,
    ReceiptKind, fingerprint,
};

/// The broker may redeliver the operation to another worker after its lease.
/// The bound candidate, target, writer generation and effect remain immutable.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Route {
    pub run: Digest,
    pub candidate: Digest,
    pub operation: Digest,
    pub effect: Digest,
    pub authority: String,
    pub target_generation: u64,
    pub writer_epoch: u64,
    pub broker: String,
    pub broker_epoch: u64,
    pub worker: String,
    pub expires: u64,
}

impl Route {
    /// Immutable identity of a particular route and fencing epoch.
    ///
    /// # Errors
    /// The route has no canonical representation.
    pub fn identity(&self) -> Result<Digest, HistoryError> {
        fingerprint("estate.route", self)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Routes(pub(super) BTreeMap<Digest, Route>);

impl<S: ConditionalStore> History<S> {
    /// Install a new route without changing the approved operation. A broker
    /// replacement does not make an already consumed permit sendable again.
    ///
    /// # Errors
    /// Stale checkpoint or route epoch, foreign target, unexpired conflicting
    /// worker lease or already outstanding work.
    pub fn route(
        &mut self,
        version: u64,
        transition: Digest,
        route: &Route,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        self.commit(
            version,
            transition,
            "estate.route-work",
            route,
            |image, _| {
                let run = image.current(&route.run)?;
                let operation = image
                    .work
                    .get(&route.operation)
                    .ok_or(HistoryError::Ineligible)?;
                let still_dispatchable = match &operation.progress {
                    Progress::Admitted | Progress::Released => true,
                    Progress::Claimed {
                        worker, expires, ..
                    } => worker == &route.worker || now >= *expires,
                    _ => false,
                };
                if operation.run != route.run
                    || run.candidate != Some(route.candidate)
                    || operation.work.exact_effect != route.effect
                    || operation.work.authority != route.authority
                    || operation.work.target_generation != route.target_generation
                    || operation.work.writer_epoch != route.writer_epoch
                    || !still_dispatchable
                    || route.broker.is_empty()
                    || route.worker.is_empty()
                    || route.broker_epoch == 0
                    || route.expires <= now
                {
                    return Err(HistoryError::Ineligible);
                }
                if let Some(prior) = image.routes.0.get(&route.operation)
                    && (prior.broker_epoch >= route.broker_epoch
                        || (prior.worker != route.worker && prior.expires > now))
                {
                    return Err(HistoryError::Conflict);
                }
                image.routes.0.insert(route.operation, route.clone());
                Ok(ReceiptKind::Updated(route.identity()?))
            },
        )
    }
}

pub(super) fn check(
    image: &Image,
    qualified: &QualifiedAttempt,
    route: Option<Digest>,
    now: u64,
) -> Result<(), HistoryError> {
    match (image.routes.0.get(&qualified.attempt.operation), route) {
        (None, None) => Ok(()),
        (Some(current), Some(identity))
            if current.identity()? == identity
                && current.expires > now
                && current.worker == qualified.attempt.worker
                && current.candidate == qualified.candidate
                && current.effect == qualified.effect
                && current.target_generation == qualified.attempt.target_generation
                && current.writer_epoch == qualified.attempt.writer_epoch =>
        {
            Ok(())
        }
        _ => Err(HistoryError::Ineligible),
    }
}

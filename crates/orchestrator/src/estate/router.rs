// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
};

use bigip_call::secret::SecretToken;
use bigip_object::ObjectId;
use bigip_planner::lifecycle::{CheckedChange, Observation, WriteResult};

use super::{Authority, Backend, BackendError, PlanStep};

/// Sends each call to the worker that is bound to its authority.
#[derive(Default)]
pub struct Router<'a> {
    workers: BTreeMap<String, (Authority, &'a mut dyn Backend)>,
}

impl fmt::Debug for Router<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.workers.keys()).finish()
    }
}

/// The authority with this name has a worker.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("authority {0} already has a worker")]
pub struct AlreadyBound(pub String);

impl<'a> Router<'a> {
    /// Binds a worker to an authority and to its permitted writer.
    ///
    /// # Errors
    /// Returns an error if the authority already has a worker.
    pub fn bind(
        &mut self,
        id: String,
        authority: Authority,
        worker: &'a mut dyn Backend,
    ) -> Result<(), AlreadyBound> {
        match self.workers.entry(id) {
            Entry::Vacant(entry) => {
                entry.insert((authority, worker));
                Ok(())
            }
            Entry::Occupied(entry) => Err(AlreadyBound(entry.key().clone())),
        }
    }

    fn worker(
        &mut self,
        authority: &Authority,
        object: &ObjectId,
    ) -> Result<&mut dyn Backend, BackendError> {
        let Some((bound, worker)) = self.workers.get_mut(&object.authority) else {
            return Err(format!("no worker for {}", object.authority).into());
        };
        if bound != authority {
            return Err(format!("worker authority changed for {}", object.authority).into());
        }
        Ok(&mut **worker)
    }
}

impl Backend for Router<'_> {
    fn observe(
        &mut self,
        authority: &Authority,
        object: &ObjectId,
    ) -> Result<Observation, BackendError> {
        self.worker(authority, object)?.observe(authority, object)
    }

    fn qualify(
        &mut self,
        authority: &Authority,
        change: CheckedChange<'_>,
    ) -> Result<(), BackendError> {
        self.worker(authority, change.object)?
            .qualify(authority, change)
    }

    fn check_secret(
        &mut self,
        authority: &Authority,
        change: CheckedChange<'_>,
        field: &str,
        token: &SecretToken,
    ) -> Result<(), BackendError> {
        self.worker(authority, change.object)?
            .check_secret(authority, change, field, token)
    }

    fn write(&mut self, authority: &Authority, change: CheckedChange<'_>) -> WriteResult {
        match self.worker(authority, change.object) {
            Ok(worker) => worker.write(authority, change),
            Err(error) => WriteResult::Refused(error.to_string()),
        }
    }

    fn verify(&mut self, authority: &Authority, step: &PlanStep) -> Result<(), BackendError> {
        self.worker(authority, &step.object.id)?
            .verify(authority, step)
    }

    fn verify_restored(
        &mut self,
        authority: &Authority,
        step: &PlanStep,
        expected: &Observation,
    ) -> Result<(), BackendError> {
        self.worker(authority, &step.object.id)?
            .verify_restored(authority, step, expected)
    }

    fn drained(&mut self, authority: &Authority, step: &PlanStep) -> Result<(), BackendError> {
        self.worker(authority, &step.object.id)?
            .drained(authority, step)
    }
}

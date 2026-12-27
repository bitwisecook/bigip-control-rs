// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A transaction, in the async form.

use crate::blocking::{self, Place, PoolEdit};
use crate::pool;
use bigip_adaptor::Preview;
use bigip_call::{Call, Class, Error, Problem};
use bigip_object::{ObjectRef, Value};
use std::sync::{Arc, Mutex};

use super::{Prepared, Run};

fn poisoned() -> Error {
    Problem::new(
        Class::Internal,
        "bigip.transaction.owner",
        "the transaction has one owner",
    )
    .into()
}

/// The async draft for one device.
///
/// Edits and [`preview`](Self::preview) are synchronous and do no I/O.
/// Await [`load`](Self::load) to read the baseline and [`qualify`](Self::qualify)
/// to check the proposal against current device evidence. These operations
/// use a worker by default. A device configured with
/// [`blocking::Place::Caller`] runs them on the calling thread.
///
/// Await [`submit`](Self::submit) to record the admitted run. Await
/// [`commit`](Self::commit) to also drive that run to an outcome.
///
/// See the [fixture for async submission and run lookup](https://github.com/bitwisecook/bigip-control-rs/blob/4f42eff80bacbdbf3fe0947bc2b691bea4d36eae79c05d9f279a15c3c9817942/crates/control/tests/slice.rs#L161-L206)
/// and the [admission and commit sequence](../../docs/design/execution-timelines.html#admit-and-commit).
/// For synchronous callers, see [`blocking::Transaction`].
#[derive(Debug)]
pub struct Transaction(pub(super) Arc<Mutex<blocking::Transaction>>);

impl Transaction {
    /// The request ID.
    #[must_use]
    pub fn request_id(&self) -> String {
        self.0
            .lock()
            .map_or_else(|_| String::new(), |tx| tx.request_id().to_owned())
    }

    /// Returns an owned clone of the run handle once admission records it.
    /// This accessor is synchronous. The handle can outlive the draft.
    #[must_use]
    pub fn run(&self) -> Option<Run> {
        self.0.lock().ok().and_then(|tx| tx.run().cloned()).map(Run)
    }

    /// Edits a pool through its typed handle. No I/O.
    pub fn edit(&self, key: &ObjectRef, change: impl FnOnce(&mut PoolEdit)) {
        if let Ok(mut tx) = self.0.lock() {
            tx.edit(key, change);
        }
    }

    /// Sets when the run audits a commit, as
    /// [`blocking::Transaction::set_audit`].
    pub fn set_audit(&self, policy: crate::AuditPolicy) {
        if let Ok(mut tx) = self.0.lock() {
            tx.set_audit(policy);
        }
    }

    /// Changes objects for an owner, as [`blocking::Transaction::set_owner`].
    pub fn set_owner(&self, owner: &str) {
        if let Ok(mut tx) = self.0.lock() {
            tx.set_owner(owner);
        }
    }

    /// The generic edit. No I/O.
    pub fn set(&self, key: &ObjectRef, path: &[&str], value: Value) {
        if let Ok(mut tx) = self.0.lock() {
            tx.set(key, path, value);
        }
    }

    /// Sets how the change of an owner that traffic uses goes into effect,
    /// as [`blocking::Transaction::activation`]. No I/O.
    pub fn activation(&self, key: &ObjectRef, mode: crate::Activation) {
        if let Ok(mut tx) = self.0.lock() {
            tx.activation(key, mode);
        }
    }

    /// Accepts the steps of the plan that have no inverse. The preview lists
    /// each one in `irreversible`, with its reason.
    pub fn accept_irreversible(&self) {
        if let Ok(mut tx) = self.0.lock() {
            tx.accept_irreversible();
        }
    }

    /// Refuses every step of the plan that has no inverse, also after
    /// `accept_irreversible`.
    pub fn forbid_irreversible(&self) {
        if let Ok(mut tx) = self.0.lock() {
            tx.forbid_irreversible();
        }
    }

    /// Accepts an ordered plan, as [`blocking::Transaction::accept_ordered`].
    pub fn accept_ordered(&self) {
        if let Ok(mut tx) = self.0.lock() {
            tx.accept_ordered();
        }
    }

    /// The pure preview.
    #[must_use]
    pub fn preview(&self) -> Option<Preview> {
        self.0.lock().ok().map(|tx| tx.preview())
    }

    async fn with<T: Send + 'static>(
        &self,
        call: &Call,
        work: impl FnOnce(&mut blocking::Transaction, &Call) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let (tx, call) = (Arc::clone(&self.0), call.clone());
        let caller = tx.lock().map_err(|_| poisoned())?.device().place() == Place::Caller;
        if caller {
            return work(&mut *tx.lock().map_err(|_| poisoned())?, &call);
        }
        pool::run(move || work(&mut *tx.lock().map_err(|_| poisoned())?, &call)).await
    }

    /// Reads the baseline.
    ///
    /// # Errors
    /// As [`blocking::Transaction::load`].
    pub async fn load(&self, call: &Call) -> Result<(), Error> {
        self.with(call, blocking::Transaction::load).await
    }

    /// Compares each AS3 tenant with the device, then reads the baseline.
    ///
    /// # Errors
    /// As [`blocking::Transaction::compare`].
    pub async fn compare(&self, call: &Call) -> Result<(), Error> {
        self.with(call, blocking::Transaction::compare).await
    }

    /// Qualifies.
    ///
    /// # Errors
    /// As [`blocking::Transaction::qualify`].
    pub async fn qualify(&self, call: &Call) -> Result<Preview, Error> {
        self.with(call, blocking::Transaction::qualify).await
    }

    /// Qualifies the proposal and records the admitted run. Await this call
    /// to obtain its handle, then await [`Run::outcome`] to drive the run.
    ///
    /// # Errors
    /// As [`blocking::Transaction::submit`].
    pub async fn submit(&self, call: &Call) -> Result<Run, Error> {
        self.with(call, blocking::Transaction::submit)
            .await
            .map(Run)
    }

    /// Submits, then awaits the run outcome. The result is a
    /// [`blocking::CommitOutcome`]. Its inverse is synchronous.
    ///
    /// Dropping this future does not stop work already queued on a worker.
    /// Use [Call] to set a deadline or request cancellation. If admission
    /// completed, [`Self::run`] returns the handle for the same run. Use a
    /// fresh call to obtain its outcome.
    ///
    /// See [recover the run after a lost reply](../../crates/control/docs/errors-and-recovery.html#replay-a-lost-rest-commit-reply).
    ///
    /// # Errors
    /// As [`blocking::Transaction::commit`].
    pub async fn commit(&self, call: &Call) -> Result<blocking::CommitOutcome, Error> {
        let run = self.submit(call).await?;
        run.outcome(call).await
    }

    /// Sets how long a prepared transaction waits for the program before
    /// it aborts.
    pub fn set_hold_limit(&self, limit: std::time::Duration) {
        if let Ok(mut tx) = self.0.lock() {
            tx.set_hold_limit(limit);
        }
    }

    /// Locks, runs each step before the switch, and stops before it.
    ///
    /// # Errors
    /// As [`blocking::Transaction::prepare`].
    pub async fn prepare(&self, call: &Call) -> Result<Prepared, Error> {
        self.with(call, blocking::Transaction::prepare)
            .await
            .map(Prepared)
    }
}

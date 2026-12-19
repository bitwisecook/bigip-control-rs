// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The async form. It has the same names as [`crate::blocking`]; only the
//! return types differ. Calls with no I/O are sync in both forms.

use std::sync::{Arc, Mutex};

use bigip_adaptor::{Preview, Read, View};
use bigip_call::{Call, Class, Error, Problem};
use bigip_object::{ObjectRef, Value};

use crate::blocking::{self, Entry, Place, PoolEdit, Profile, Providers, RunStatus};
use crate::pool;

fn poisoned() -> Error {
    Problem::new(
        Class::Internal,
        "bigip.transaction.owner",
        "the transaction has one owner",
    )
    .into()
}

/// The async front door.
#[derive(Clone, Debug)]
pub struct Adaptor(blocking::Adaptor);

impl Adaptor {
    /// Opens an adaptor.
    ///
    /// # Errors
    /// As [`blocking::Adaptor::open`].
    pub async fn open(
        profiles: Vec<(String, Profile)>,
        providers: Providers,
    ) -> Result<Self, Error> {
        pool::run(move || {
            blocking::Adaptor::open(
                profiles.iter().map(|(a, p)| (a.as_str(), p.clone())),
                providers,
            )
        })
        .await
        .map(Self)
    }

    /// Registers a source of the customer. No I/O.
    pub fn add_source(&self, authority: &str, entry: Entry, place: Place) {
        self.0.add_source(authority, entry, place);
    }

    /// The device of an authority. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Adaptor::device`].
    pub fn device(&self, authority: &str) -> Result<Device, Error> {
        self.0.device(authority).map(Device)
    }

    /// Finds a run by its ID.
    ///
    /// # Errors
    /// As [`blocking::Adaptor::run`].
    pub async fn run(&self, id: &str) -> Result<Run, Error> {
        let (adaptor, id) = (self.0.clone(), id.to_owned());
        pool::run(move || adaptor.run(&id)).await.map(Run)
    }

    /// Continues each run without a final outcome.
    ///
    /// # Errors
    /// As [`blocking::Adaptor::recover`].
    pub async fn recover(&self, call: &Call) -> Result<Vec<RunStatus>, Error> {
        let (adaptor, call) = (self.0.clone(), call.clone());
        pool::run(move || adaptor.recover(&call)).await
    }
}

/// One device, in the async form.
#[derive(Clone, Debug)]
pub struct Device(blocking::Device);

impl Device {
    /// Loads objects.
    ///
    /// # Errors
    /// As [`blocking::Device::load`].
    pub async fn load(&self, call: &Call, read: impl Into<Read>) -> Result<View, Error> {
        let read = read.into();
        if self.0.place() == Place::Caller {
            return self.0.load(call, read);
        }
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.load(&call, read)).await
    }

    /// The key of a kind that the program does not know. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Device::key`].
    pub fn key(&self, kind: &str, path: &str) -> Result<ObjectRef, Error> {
        self.0.key(kind, path)
    }

    /// A transaction. No I/O.
    #[must_use]
    pub fn transaction(&self, request_id: Option<&str>) -> Transaction {
        Transaction(Arc::new(Mutex::new(self.0.transaction(request_id))))
    }

    /// Records ownership claims of existing objects, with no change to their
    /// fields.
    ///
    /// # Errors
    /// As [`blocking::Device::adopt`].
    pub async fn adopt(
        &self,
        call: &Call,
        keys: Vec<ObjectRef>,
        adoption: blocking::Adoption,
        expected: Option<View>,
    ) -> Result<Vec<bigip_execution::Claim>, Error> {
        let (device, call) = (self.0.clone(), call.clone());
        pool::run(move || device.adopt(&call, &keys, &adoption, expected.as_ref())).await
    }

    /// The ownership claim of each key. Reads the store only.
    ///
    /// # Errors
    /// As [`blocking::Device::claims`].
    pub fn claims(&self, keys: &[ObjectRef]) -> Result<Vec<Option<bigip_execution::Claim>>, Error> {
        self.0.claims(keys)
    }

    /// Ends the management of objects by their owner.
    ///
    /// # Errors
    /// As [`blocking::Device::relinquish`].
    pub fn relinquish(
        &self,
        keys: &[ObjectRef],
        adoption: &blocking::Adoption,
    ) -> Result<Vec<bigip_execution::Claim>, Error> {
        self.0.relinquish(keys, adoption)
    }
}

/// A transaction, in the async form. Edits and the preview are sync.
#[derive(Debug)]
pub struct Transaction(Arc<Mutex<blocking::Transaction>>);

impl Transaction {
    /// The request ID.
    #[must_use]
    pub fn request_id(&self) -> String {
        self.0
            .lock()
            .map_or_else(|_| String::new(), |tx| tx.request_id().to_owned())
    }

    /// The run, from admission.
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

    /// Qualifies.
    ///
    /// # Errors
    /// As [`blocking::Transaction::qualify`].
    pub async fn qualify(&self, call: &Call) -> Result<Preview, Error> {
        self.with(call, blocking::Transaction::qualify).await
    }

    /// Submits without a wait.
    ///
    /// # Errors
    /// As [`blocking::Transaction::submit`].
    pub async fn submit(&self, call: &Call) -> Result<Run, Error> {
        self.with(call, blocking::Transaction::submit)
            .await
            .map(Run)
    }

    /// Submits, then waits. A cancelled wait drops this future; the run
    /// continues, and [`Self::run`] has its handle.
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

/// A prepared transaction, in the async form. Its locks stay renewed until
/// `commit`, `stop`, the drop of the handle or the hold limit.
#[derive(Debug)]
pub struct Prepared(blocking::Prepared);

impl Prepared {
    /// The run.
    #[must_use]
    pub fn run(&self) -> Run {
        Run(self.0.run().clone())
    }

    /// The qualified preview that the run prepared.
    #[must_use]
    pub fn preview(&self) -> &Preview {
        self.0.preview()
    }

    /// Sends the switch, then waits for the outcome.
    ///
    /// # Errors
    /// As [`blocking::Prepared::commit`].
    pub async fn commit(self, call: &Call) -> Result<blocking::CommitOutcome, Error> {
        let (prepared, call) = (self.0, call.clone());
        pool::run(move || prepared.commit(&call)).await
    }

    /// Aborts before the switch and gives up the locks.
    ///
    /// # Errors
    /// As [`blocking::Prepared::stop`].
    pub async fn stop(self) -> Result<RunStatus, Error> {
        let prepared = self.0;
        pool::run(move || prepared.stop()).await
    }
}

/// The handle of a run, in the async form.
#[derive(Clone, Debug)]
pub struct Run(blocking::Run);

impl Run {
    /// The run ID.
    #[must_use]
    pub fn id(&self) -> &str {
        self.0.id()
    }

    /// The status.
    ///
    /// # Errors
    /// As [`blocking::Run::status`].
    pub async fn status(&self) -> Result<RunStatus, Error> {
        let run = self.0.clone();
        pool::run(move || run.status()).await
    }

    /// Continues the run until it has an outcome or is in doubt.
    ///
    /// # Errors
    /// As [`blocking::Run::outcome`].
    pub async fn outcome(&self, call: &Call) -> Result<blocking::CommitOutcome, Error> {
        let (run, call) = (self.0.clone(), call.clone());
        pool::run(move || run.outcome(&call)).await
    }

    /// Stops the run at the next safe point.
    ///
    /// # Errors
    /// As [`blocking::Run::stop`].
    pub async fn stop(&self) -> Result<RunStatus, Error> {
        let run = self.0.clone();
        pool::run(move || run.stop()).await
    }
}

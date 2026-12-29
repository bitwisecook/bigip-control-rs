// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The async form. It has the same names as [`crate::blocking`]; only the
//! return types differ. Calls with no I/O are sync in both forms.

mod allocation;
mod device;
mod estate;
mod prepared;
mod run;
mod transaction;

pub use allocation::Allocations;
pub use device::Device;
pub use estate::{Estate, EstateTransaction, PreparedEstate};
pub use prepared::Prepared;
pub use run::Run;
pub use transaction::Transaction;

use crate::blocking::{self, Driver, Entry, Place, Providers, RunStatus};
use crate::pool;
use bigip_call::{Call, Error};

/// The async front door.
#[derive(Clone, Debug)]
pub struct Adaptor(pub(super) blocking::Adaptor);

impl Adaptor {
    /// Opens an adaptor with one [`Driver`] per authority. Use a
    /// [`blocking::ListDriver`] and convert it to `Driver` when an authority
    /// needs several drivers.
    ///
    /// # Errors
    /// As [`blocking::Adaptor::open`].
    pub async fn open(drivers: Vec<(String, Driver)>, providers: Providers) -> Result<Self, Error> {
        pool::run(move || {
            blocking::Adaptor::open(
                drivers.iter().map(|(a, d)| (a.as_str(), d.clone())),
                providers,
            )
        })
        .await
        .map(Self)
    }

    /// Gives back the tokens of the logins, as [`blocking::Adaptor::close`].
    /// A plain drop waits for the devices in its thread, so close the adaptor
    /// first in an async runtime.
    pub async fn close(&self) {
        let adaptor = self.0.clone();
        pool::run(move || adaptor.close()).await;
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

    /// The reservations of the allocator with this name. No I/O.
    ///
    /// # Errors
    /// As [`blocking::Adaptor::allocations`].
    pub fn allocations(&self, name: &str) -> Result<Allocations, Error> {
        self.0.allocations(name).map(Allocations)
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A prepared transaction, in the async form.

use crate::blocking::{self, RunStatus};
use crate::pool;
use bigip_adaptor::Preview;
use bigip_call::{Call, Error};

use super::Run;

/// A prepared transaction, in the async form. Its locks stay renewed until
/// `commit`, `stop`, the drop of the handle or the hold limit.
#[derive(Debug)]
pub struct Prepared(pub(super) blocking::Prepared);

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

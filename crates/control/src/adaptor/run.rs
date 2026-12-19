// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The handle of a run, in the async form.

use crate::blocking::{self, RunStatus};
use crate::pool;
use bigip_call::{Call, Error};

/// The handle of a run, in the async form.
#[derive(Clone, Debug)]
pub struct Run(pub(super) blocking::Run);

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

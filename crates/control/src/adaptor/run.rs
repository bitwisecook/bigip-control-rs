// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The handle of a run, in the async form.

use crate::blocking::{self, RunStatus};
use crate::pool;
use bigip_call::{Call, Error};

/// A cloneable handle to an admitted run for async callers.
///
/// [`id`](Self::id) is synchronous. Await [`status`](Self::status) to read
/// the journal or [`outcome`](Self::outcome) to continue the run. Store the ID
/// to reopen it with [`crate::Adaptor::run`]. A new process needs the same
/// persistent journal and authority setup.
///
/// See the [recovery sequence](../../docs/design/execution-timelines.html#recover-an-uncertain-result)
/// and the [Rust recovery guide](../../crates/control/docs/errors-and-recovery.html).
/// For synchronous callers, see [`blocking::Run`].
#[derive(Clone, Debug)]
pub struct Run(pub(super) blocking::Run);

impl Run {
    /// The run ID.
    #[must_use]
    pub fn id(&self) -> &str {
        self.0.id()
    }

    /// Reads the state, attempt count and cause from the journal on a
    /// worker. It makes no device requests. The status owns its data.
    ///
    /// # Errors
    /// As [`blocking::Run::status`].
    pub async fn status(&self) -> Result<RunStatus, Error> {
        let run = self.0.clone();
        pool::run(move || run.status()).await
    }

    /// The temporary files of an AS3 deployment.
    ///
    /// # Errors
    /// As [`blocking::Run::temporary_files`].
    pub async fn temporary_files(
        &self,
    ) -> Result<Vec<bigip_planner::as3::files::TemporaryFile>, Error> {
        let run = self.0.clone();
        pool::run(move || run.temporary_files()).await
    }

    /// Uses a worker to continue the same run or obtain its recorded outcome.
    /// Dropping the future does not stop work already queued on the worker.
    /// If the call ends before an outcome, use a fresh [Call] with this run.
    ///
    /// See [recover the run after a lost reply](../../crates/control/docs/errors-and-recovery.html#replay-a-lost-rest-commit-reply).
    ///
    /// # Errors
    /// As [`blocking::Run::outcome`].
    pub async fn outcome(&self, call: &Call) -> Result<blocking::CommitOutcome, Error> {
        let (run, call) = (self.0.clone(), call.clone());
        pool::run(move || run.outcome(&call)).await
    }

    /// Requests a stop at the next safe point. After a possible submission,
    /// this returns the existing status for recovery.
    ///
    /// # Errors
    /// As [`blocking::Run::stop`].
    pub async fn stop(&self) -> Result<RunStatus, Error> {
        let run = self.0.clone();
        pool::run(move || run.stop()).await
    }

    /// Reads what the device shows for a run in doubt that cannot settle.
    ///
    /// # Errors
    /// As [`blocking::Run::review`].
    pub async fn review(&self, call: &Call) -> Result<blocking::RunReview, Error> {
        let (run, call) = (self.0.clone(), call.clone());
        pool::run(move || run.review(&call)).await
    }

    /// Ends a run in doubt that a person reviewed.
    ///
    /// # Errors
    /// As [`blocking::Run::close`].
    pub async fn close(
        &self,
        call: &Call,
        digest: &str,
        actor: &str,
        reason: &str,
    ) -> Result<RunStatus, Error> {
        let (run, call) = (self.0.clone(), call.clone());
        let [digest, actor, reason] = [digest, actor, reason].map(str::to_owned);
        pool::run(move || run.close(&call, &digest, &actor, &reason)).await
    }
}

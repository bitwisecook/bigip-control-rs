// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Runs: the handle, the status and the outcome of a commit.

use std::sync::{Mutex, MutexGuard, PoisonError};

use bigip_control::Call;
use bigip_control::Error as CoreError;
use bigip_control::blocking;
use pyo3::prelude::*;

use crate::call::wait;
use crate::error::{core, raise};

/// The status of a run, from the journal.
#[pyclass(frozen, module = "bigip_control._native", name = "RunStatus")]
pub(crate) struct PyRunStatus(pub(crate) blocking::RunStatus);

#[pymethods]
impl PyRunStatus {
    #[getter]
    fn id(&self) -> String {
        self.0.id.clone()
    }

    #[getter]
    fn state(&self) -> String {
        self.0.state.clone()
    }

    #[getter]
    fn attempts(&self) -> usize {
        self.0.attempts
    }

    #[getter]
    fn cause(&self, py: Python<'_>) -> Option<PyErr> {
        self.0
            .cause
            .as_ref()
            .map(|p| raise(py, &CoreError::from(p.clone())))
    }
}

/// The handle of a durable run.
#[pyclass(frozen, module = "bigip_control._native", name = "Run")]
pub(crate) struct PyRun(pub(crate) blocking::Run);

#[pymethods]
impl PyRun {
    #[getter]
    fn id(&self) -> String {
        self.0.id().into()
    }

    /// The status. It reads only the journal, so it answers while the device does not.
    /// The status is the record of this moment, and a run that goes on can change it.
    fn status(&self, py: Python<'_>) -> PyResult<PyRunStatus> {
        core(py, self.0.status()).map(PyRunStatus)
    }

    /// Returns the recorded outcome, or continues the run until it has one. This can
    /// send the change for the first time, or read the device to find what an earlier
    /// attempt did. It never sends again a change that the device possibly has.
    ///
    /// A `TimeoutError` ends only the wait: the run goes on, and you can call `outcome`
    /// again. A run without a known result raises `InDoubtError`. A later call can
    /// settle it.
    #[pyo3(signature = (*, timeout = None))]
    fn outcome(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyCommitOutcome> {
        let run = self.0.clone();
        let handle = self.0.clone();
        wait(
            py,
            timeout,
            false,
            move || Some(handle),
            move |_| run.outcome(&Call::new()),
        )
        .map(PyCommitOutcome::new)
    }

    /// The temporary files that an AS3 deployment made. It reads only the journal.
    fn temporary_files(&self, py: Python<'_>) -> PyResult<Vec<crate::as3::TemporaryFile>> {
        core(py, self.0.temporary_files()).map(crate::as3::temporary_files)
    }

    /// Stops the run if nothing of it possibly reached traffic, and returns the
    /// status. A prepared run removes what it staged and gives up its locks, which
    /// changes the device. If the device possibly has the change, this stops nothing:
    /// read the state, and call `outcome`. It waits for the device without a limit.
    fn stop(&self, py: Python<'_>) -> PyResult<PyRunStatus> {
        let run = self.0.clone();
        wait(py, None, false, || None, move |_| run.stop()).map(PyRunStatus)
    }
}

/// The outcome of a commit: committed, or satisfied with nothing to own.
#[pyclass(frozen, module = "bigip_control._native", name = "CommitOutcome")]
pub(crate) struct PyCommitOutcome(Mutex<blocking::CommitOutcome>);

impl PyCommitOutcome {
    pub(crate) fn new(outcome: blocking::CommitOutcome) -> Self {
        Self(Mutex::new(outcome))
    }

    fn get(&self) -> MutexGuard<'_, blocking::CommitOutcome> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[pymethods]
impl PyCommitOutcome {
    #[getter]
    fn committed(&self) -> bool {
        self.get().is_committed()
    }

    #[getter]
    fn attempt(&self) -> Option<String> {
        self.get().attempt().map(str::to_owned)
    }

    /// The audit of the commit, or `None`: the unit, the attempt, the
    /// verdict, the read, and the three images of each field.
    #[getter]
    fn audit<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.get()
            .audit()
            .map(|a| crate::preview::audit(py, a))
            .transpose()
    }

    #[getter]
    fn run(&self) -> PyRun {
        PyRun(self.get().run().clone())
    }

    /// Accepts the steps of the revert that have no inverse.
    fn accept_irreversible(&self) {
        self.get().accept_irreversible();
    }

    /// Refuses every step of the revert that has no inverse, also after an
    /// accept.
    fn forbid_irreversible(&self) {
        self.get().forbid_irreversible();
    }

    /// Accepts a revert that runs as ordered groups.
    fn accept_ordered(&self) {
        self.get().accept_ordered();
    }

    /// Commits a new transaction that restores the values from before the run, and
    /// waits for its outcome. It has its own request ID and run. After a
    /// `TimeoutError`, the revert can still go on, so read the device or call
    /// `adaptor.recover()` before you change the same objects.
    #[pyo3(signature = (*, timeout = None))]
    fn revert(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<Self> {
        let outcome = self.get().clone();
        wait(
            py,
            timeout,
            false,
            || None,
            move |call| outcome.revert(call),
        )
        .map(Self::new)
    }
}

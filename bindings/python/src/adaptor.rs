// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor in Python: the one front door, with its devices, transactions
//! and runs. A driver and a source of the customer run in Python through this
//! native module.

use std::collections::BTreeMap;

use bigip_control::{
    Report,
    blocking::{self, Providers as CoreProviders},
    logout,
};
use pyo3::{exceptions::PyValueError, prelude::*};

use crate::call::{async_in_sync, is_async, wait};
use crate::connection::{PyProviders, drivers_of};
use crate::device::PyDevice;
use crate::error::core;
use crate::estate::extension;
use crate::run::{PyRun, PyRunStatus};
use crate::source::{PyPlace, add_source};

/// The caller gave a value that the library does not accept.
pub(crate) fn value_error(error: impl std::error::Error) -> PyErr {
    PyValueError::new_err(Report::new(&error).to_string())
}

/// The one front door: devices, providers and the journal.
#[pyclass(frozen, module = "bigip_control._native", name = "Adaptor")]
pub(crate) struct PyAdaptor(pub(crate) blocking::Adaptor);

#[pymethods]
impl PyAdaptor {
    /// Opens an adaptor with one driver per authority. Use `ListDriver` with
    /// `rule="ordered"` to combine drivers. A legacy list or tuple of drivers
    /// uses the same ordered rule.
    #[staticmethod]
    #[pyo3(signature = (drivers, providers = None))]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a Python dict arrives by value"
    )]
    fn open(
        py: Python<'_>,
        drivers: BTreeMap<String, Bound<'_, PyAny>>,
        providers: Option<PyProviders>,
    ) -> PyResult<Self> {
        let drivers = drivers
            .iter()
            .map(|(a, d)| drivers_of(d).map(|d| (a.as_str(), d)))
            .collect::<PyResult<Vec<_>>>()?;
        if drivers.iter().any(|(_, d)| d.1) || providers.as_ref().is_some_and(|p| p.1) {
            return Err(async_in_sync(py));
        }
        let providers = providers.map_or_else(CoreProviders::in_memory, |p| p.0);
        core(
            py,
            blocking::Adaptor::open(drivers.into_iter().map(|(a, d)| (a, d.0)), providers),
        )
        .map(Self)
    }

    /// Registers a source of the customer for the reads of an authority: an
    /// object with `name` and `observe(keys)`.
    #[pyo3(signature = (authority, source, place = PyPlace::Any))]
    fn add_source(
        &self,
        authority: &str,
        source: &Bound<'_, PyAny>,
        place: PyPlace,
    ) -> PyResult<()> {
        if is_async(source, "observe")? {
            return Err(async_in_sync(source.py()));
        }
        add_source(&self.0, authority, source, place)
    }

    /// The device of an authority. No I/O.
    fn device(&self, py: Python<'_>, authority: &str) -> PyResult<PyDevice> {
        core(py, self.0.device(authority)).map(PyDevice)
    }

    /// Finds a run by its ID, from this or another process. It reads only the journal.
    fn run(&self, py: Python<'_>, id: &str) -> PyResult<PyRun> {
        core(py, self.0.run(id)).map(PyRun)
    }

    /// Finds the durable run for a request ID previously given to a transaction. It
    /// reads only the journal. Use it when a `TimeoutError` left no handle.
    fn run_for_request(&self, py: Python<'_>, request_id: &str) -> PyResult<PyRun> {
        core(py, self.0.run_for_request(request_id)).map(PyRun)
    }

    /// Continues each run without a final outcome, and removes the fences of
    /// ended runs once no late commit can use them. This can change the device: a run
    /// that was admitted and not sent goes on. Call it after a restart. It can take a
    /// minute or more while a device still works on a commit. A `TimeoutError` ends
    /// this pass at its next step, and a later call goes on.
    #[pyo3(signature = (*, timeout = None))]
    fn recover(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<Vec<PyRunStatus>> {
        let adaptor = self.0.clone();
        wait(
            py,
            timeout,
            false,
            || None,
            move |call| adaptor.recover(call),
        )
        .map(|v| v.into_iter().map(PyRunStatus).collect())
    }

    fn __enter__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    /// Gives back the tokens of the logins.
    fn __exit__(
        &self,
        py: Python<'_>,
        _kind: Option<&Bound<'_, PyAny>>,
        _value: Option<&Bound<'_, PyAny>>,
        _trace: Option<&Bound<'_, PyAny>>,
    ) -> bool {
        py.detach(|| {
            self.0.close();
            logout::wait();
        });
        false
    }

    /// The reservations of the allocator with this name. No I/O.
    fn allocations(&self, py: Python<'_>, name: &str) -> PyResult<extension::PyAllocations> {
        extension::allocations(self, py, name)
    }
}

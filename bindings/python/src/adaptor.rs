// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor in Python: the read session of the `adaptor` package, and the
//! one front door with its devices, transactions and runs. A driver and a
//! source of the customer run in Python through this native module.

use std::collections::BTreeMap;

use bigip_control::{
    ObjectId, Report,
    application::declared::ApplicationPath,
    blocking::{self, Providers as CoreProviders},
    driver::rest::routes::{InspectMethod, bind_catalogued},
};
use bigip_control_protocol::{
    Code, ReadError,
    adaptor::session::Session,
    driver::{
        declared,
        rest::{inspect_session, sample_connections, sample_rule_timing},
    },
};
use pyo3::{create_exception, exceptions::PyValueError, prelude::*, types::PyBytes};
use serde_json::{Map, Value};

use crate::call::{async_in_sync, is_async, wait};
use crate::connection::{PyArchiveDriver, PyProviders, drivers_of};
use crate::device::PyDevice;
use crate::driver::{self, PyTransport};
use crate::error::core;
use crate::run::{PyRun, PyRunStatus};
use crate::source::{PyPlace, add_source};

create_exception!(
    bigip_control,
    NativeDriverError,
    pyo3::exceptions::PyRuntimeError
);

#[pyclass(frozen, module = "bigip_control._native")]
pub(crate) struct ManagedSession(Session);

type NativeInspection = (u16, Vec<(String, String)>, Py<PyBytes>);

/// The caller gave a value that the library does not accept.
pub(crate) fn value_error(error: impl std::error::Error) -> PyErr {
    PyValueError::new_err(Report::new(&error).to_string())
}

fn read_error(py: Python<'_>, error: &ReadError, raised: Option<PyErr>) -> PyErr {
    let error = NativeDriverError::new_err((
        Report::new(error).to_string(),
        error.wire_class(),
        error
            .delivery()
            .map(bigip_control_protocol::legacy_delivery),
        Code::from(error).taxonomy_code(),
    ));
    error.set_cause(py, raised);
    error
}

fn read_with_driver<T: Send>(
    py: Python<'_>,
    read: impl FnOnce() -> Result<T, ReadError> + Send,
) -> PyResult<T> {
    let (result, raised) = py.detach(|| driver::capture(read));
    result.map_err(|error| {
        let raised = raised.filter(|_| matches!(&error, ReadError::Driver(problem) if problem.code == "bigip.driver.failed"));
        read_error(py, &error, raised)
    })
}

fn archive_error(py: Python<'_>, problem: bigip_control::Problem) -> PyErr {
    // Local archive errors have no device response classification.
    read_error(
        py,
        &ReadError::Invalid {
            subject: "archive input",
            reason: Box::new(problem),
        },
        None,
    )
}

#[pymethods]
impl ManagedSession {
    #[staticmethod]
    #[pyo3(signature = (driver, providers=None))]
    fn open_archive(
        py: Python<'_>,
        driver: &PyArchiveDriver,
        providers: Option<&PyProviders>,
    ) -> PyResult<Self> {
        if driver.is_async() || providers.is_some_and(|providers| providers.1) {
            return Err(async_in_sync(py));
        }
        let providers = providers.map_or_else(CoreProviders::in_memory, |p| p.0.clone());
        py.detach(|| {
            let codec = driver.driver().archive_codec(&providers)?;
            Session::open_archive_codec(&codec)
        })
        .map(Self)
        .map_err(|problem| archive_error(py, problem))
    }

    #[staticmethod]
    #[pyo3(signature = (driver, providers=None))]
    fn connect_rest_driver(
        py: Python<'_>,
        driver: &crate::connection::PyRestDriver,
        providers: Option<&PyProviders>,
    ) -> PyResult<Self> {
        let connection = driver.primary_connection();
        if connection.1 || providers.is_some_and(|provider| provider.1) {
            return Err(async_in_sync(py));
        }
        if let Some(providers) = providers {
            providers.0.configure_connection(&connection.0);
        }
        read_with_driver(py, || Session::over(connection.0.clone())).map(Self)
    }

    #[staticmethod]
    #[pyo3(signature = (driver, providers=None))]
    fn connect_tmsh(
        py: Python<'_>,
        driver: &crate::connection::PyTmshDriver,
        providers: Option<&PyProviders>,
    ) -> PyResult<Self> {
        let connection = driver.primary_connection();
        if connection.1 || providers.is_some_and(|provider| provider.1) {
            return Err(async_in_sync(py));
        }
        read_with_driver(py, || {
            Session::open_tmsh(&connection.0, providers.map(|p| &p.0))
        })
        .map(Self)
    }

    /// Uses the `send` method of a driver in Python.
    #[staticmethod]
    fn over(py: Python<'_>, driver: Py<PyAny>) -> PyResult<Self> {
        read_with_driver(py, || Session::over(PyTransport(driver))).map(Self)
    }

    fn inspect(
        &self,
        py: Python<'_>,
        method: &str,
        route: &str,
        parameters: &Bound<'_, PyAny>,
        query: &Bound<'_, PyAny>,
    ) -> PyResult<NativeInspection> {
        let method: InspectMethod = method.parse().map_err(value_error)?;
        let parameters = parameters.extract::<Vec<String>>()?;
        let query = query.extract::<Vec<(String, String)>>()?;
        let parameters: Vec<_> = parameters.iter().map(String::as_str).collect();
        let query: Vec<_> = query
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        let endpoint = bind_catalogued(route, &parameters)
            .map_err(value_error)?
            .with_query(&query);
        let response = read_with_driver(py, || inspect_session(&self.0, &endpoint, method))?;
        Ok((
            response.status,
            response.headers,
            PyBytes::new(py, &response.body).unbind(),
        ))
    }

    fn observe(&self, py: Python<'_>, identity: &str, fields: Vec<String>) -> PyResult<String> {
        let id: ObjectId = serde_json::from_str(identity).map_err(value_error)?;
        let projection = Value::Object(
            fields
                .into_iter()
                .map(|field| (field, Value::Null))
                .collect::<Map<_, _>>(),
        );
        let observation = read_with_driver(py, || self.0.observe(None, &id, &projection))?;
        serde_json::to_string(&observation).map_err(value_error)
    }

    fn connection_sample(&self, py: Python<'_>, listener_port: u16) -> PyResult<String> {
        let sample = read_with_driver(py, || sample_connections(&self.0, listener_port))?;
        serde_json::to_string(&sample).map_err(value_error)
    }

    fn declared_applications(&self, py: Python<'_>) -> PyResult<String> {
        let applications = read_with_driver(py, || {
            declared::DeclaredInventory::new(&self.0)?.applications()
        })?;
        serde_json::to_string(&applications).map_err(value_error)
    }

    fn declared_application(&self, py: Python<'_>, application: &str) -> PyResult<String> {
        let application: ApplicationPath = application.parse().map_err(value_error)?;
        let read = read_with_driver(py, || {
            declared::DeclaredInventory::new(&self.0)?.application(&application)
        })?;
        serde_json::to_string(&read).map_err(value_error)
    }

    fn check_declared(&self, py: Python<'_>, plan: &str) -> PyResult<String> {
        let plan = serde_json::from_str(plan).map_err(value_error)?;
        let plan = declared::plan(plan).map_err(value_error)?;
        let check = read_with_driver(py, || {
            declared::DeclaredInventory::new(&self.0)?.check(&plan)
        })?;
        let message = declared::check_message(&check).map_err(value_error)?;
        Ok(message.to_string())
    }

    fn profile_timing(&self, py: Python<'_>, rule: &str) -> PyResult<String> {
        let sample = read_with_driver(py, || sample_rule_timing(&self.0, rule))?;
        serde_json::to_string(&sample).map_err(value_error)
    }
}

/// The one front door: devices, providers and the journal.
#[pyclass(frozen, module = "bigip_control._native", name = "Adaptor")]
pub(crate) struct PyAdaptor(pub(crate) blocking::Adaptor);

#[pymethods]
impl PyAdaptor {
    /// Opens an adaptor for the drivers of each authority: one driver, or a
    /// list in order.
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

    /// Finds a run by its ID, from this or another process.
    fn run(&self, py: Python<'_>, id: &str) -> PyResult<PyRun> {
        core(py, self.0.run(id)).map(PyRun)
    }

    /// Finds the durable run for a request ID previously given to a transaction.
    fn run_for_request(&self, py: Python<'_>, request_id: &str) -> PyResult<PyRun> {
        core(py, self.0.run_for_request(request_id)).map(PyRun)
    }

    /// Continues each run without a final outcome, and releases what
    /// committed runs left once no late commit can use it.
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

    #[expect(clippy::unused_self, reason = "the protocol of a context manager")]
    fn __exit__(
        &self,
        _kind: Option<&Bound<'_, PyAny>>,
        _value: Option<&Bound<'_, PyAny>>,
        _trace: Option<&Bound<'_, PyAny>>,
    ) -> bool {
        false
    }
}

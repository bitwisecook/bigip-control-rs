// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor in Python: the read session of the `adaptor` package, and the
//! one front door with its devices, transactions and runs. A driver and a
//! source of the customer run in Python through this native module.

use std::collections::BTreeMap;
use std::path::PathBuf;

use bigip_control::{
    Report,
    blocking::{self, Providers as CoreProviders},
    declared::ApplicationPath,
    lifecycle::ObjectId,
    managed::{
        ArchiveFile, ConnectionQuery, ReadConnection, ReadError, ReadSession, RestConnection,
        SshConnection, timeout_from_seconds,
    },
    observe::{Class, Delivery},
    routes::{InspectMethod, bind_catalogued},
};
use bigip_control_protocol::{Code, driver::declared};
use pyo3::{create_exception, exceptions::PyValueError, prelude::*, types::PyBytes};
use serde_json::{Map, Value};

use crate::call::{async_in_sync, is_async, wait};
use crate::connection::{PyProviders, drivers_of};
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
pub(crate) struct ManagedSession(ReadSession);

type NativeInspection = (u16, Vec<(String, String)>, Py<PyBytes>);

/// The caller gave a value that the library does not accept.
pub(crate) fn value_error(error: impl std::error::Error) -> PyErr {
    PyValueError::new_err(Report::new(&error).to_string())
}

pub(crate) fn read_error(py: Python<'_>, error: &ReadError) -> PyErr {
    let raised = driver::raised(error).map(|cause| cause.clone_ref(py));
    let error = NativeDriverError::new_err((
        Report::new(error).to_string(),
        error.class().map(Class::as_str),
        error.delivery().map(Delivery::as_str),
        Code::from(error).as_str(),
    ));
    error.set_cause(py, raised);
    error
}

#[pymethods]
impl ManagedSession {
    #[staticmethod]
    fn open_archive(
        py: Python<'_>,
        path: &Bound<'_, PyAny>,
        format: &str,
        passphrase: Option<String>,
    ) -> PyResult<Self> {
        let path: PathBuf = path.extract()?;
        let format = format.parse().map_err(value_error)?;
        Self::open(
            py,
            ArchiveFile {
                path,
                format,
                passphrase,
            },
        )
    }

    #[staticmethod]
    fn connect_rest(
        py: Python<'_>,
        endpoint: (&str, u16),
        credentials: (&str, &str),
        verify_tls: bool,
        timeout_seconds: f64,
        tmsh: bool,
    ) -> PyResult<Self> {
        let (host, port) = endpoint;
        let (username, password) = credentials;
        Self::open(
            py,
            RestConnection {
                port,
                verify_tls,
                timeout: timeout_from_seconds(timeout_seconds).map_err(value_error)?,
                tmsh,
                ..RestConnection::new(host, username, password)
            },
        )
    }

    #[staticmethod]
    fn connect_ssh(
        py: Python<'_>,
        endpoint: (String, u16),
        credentials: (String, String),
        known_hosts: PathBuf,
    ) -> PyResult<Self> {
        Self::open(
            py,
            SshConnection {
                host: endpoint.0,
                port: endpoint.1,
                username: credentials.0,
                password: credentials.1,
                known_hosts,
            },
        )
    }

    /// Uses the `send` method of a driver in Python.
    #[staticmethod]
    fn over(py: Python<'_>, driver: Py<PyAny>) -> PyResult<Self> {
        py.detach(|| ReadSession::over(PyTransport(driver)))
            .map(Self)
            .map_err(|error| read_error(py, &error))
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
        let response = py
            .detach(|| self.0.inspect_endpoint(&endpoint, method))
            .map_err(|error| read_error(py, &error))?;
        let headers = response
            .headers()
            .iter()
            // ISO 8859-1 keeps a byte that is not ASCII.
            .map(|(name, value)| {
                let value = value.as_bytes().iter().copied().map(char::from).collect();
                (name.to_string(), value)
            })
            .collect();
        Ok((
            response.status().as_u16(),
            headers,
            PyBytes::new(py, response.body()).unbind(),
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
        let observation = py
            .detach(|| self.0.observe(None, &id, &projection))
            .map_err(|error| read_error(py, &error))?;
        serde_json::to_string(&observation).map_err(value_error)
    }

    fn connection_sample(&self, py: Python<'_>, listener_port: u16) -> PyResult<String> {
        let sample = py
            .detach(|| self.0.connection_sample(ConnectionQuery { listener_port }))
            .map_err(|error| read_error(py, &error))?;
        serde_json::to_string(&sample).map_err(value_error)
    }

    fn declared_applications(&self, py: Python<'_>) -> PyResult<String> {
        let applications = py
            .detach(|| self.0.declared_applications())
            .map_err(|error| read_error(py, &error))?;
        serde_json::to_string(&applications).map_err(value_error)
    }

    fn declared_application(&self, py: Python<'_>, application: &str) -> PyResult<String> {
        let application: ApplicationPath = application.parse().map_err(value_error)?;
        let read = py
            .detach(|| self.0.declared_application(&application))
            .map_err(|error| read_error(py, &error))?;
        serde_json::to_string(&read).map_err(value_error)
    }

    fn check_declared(&self, py: Python<'_>, plan: &str) -> PyResult<String> {
        let plan = serde_json::from_str(plan).map_err(value_error)?;
        let plan = declared::plan(plan).map_err(value_error)?;
        let check = py
            .detach(|| self.0.check_declared(&plan))
            .map_err(|error| read_error(py, &error))?;
        let message = declared::check_message(&check).map_err(value_error)?;
        Ok(message.to_string())
    }

    fn profile_timing(&self, py: Python<'_>, rule: &str) -> PyResult<String> {
        let sample = py
            .detach(|| self.0.profile_timing(rule))
            .map_err(|error| read_error(py, &error))?;
        serde_json::to_string(&sample).map_err(value_error)
    }
}

impl ManagedSession {
    fn open(py: Python<'_>, connection: impl Into<ReadConnection> + Send) -> PyResult<Self> {
        py.detach(|| ReadSession::open(connection))
            .map(Self)
            .map_err(|error| read_error(py, &error))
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

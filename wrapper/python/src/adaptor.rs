// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::path::PathBuf;

use pyo3::{create_exception, exceptions::PyValueError, prelude::*};
use serde_json::{Map, Value};
use tcl_bigip_rest::{
    lifecycle::ObjectId,
    managed::{ArchiveFormat, ReadConnection, ReadError, ReadSession},
};

create_exception!(
    f5orchestrator,
    NativeDriverError,
    pyo3::exceptions::PyRuntimeError
);

#[pyclass(frozen, module = "f5orchestrator._native")]
pub(crate) struct ManagedSession(ReadSession);

fn read_error(error: &ReadError) -> PyErr {
    let class = error.class().map(|class| format!("{class:?}"));
    let delivery = error.delivery().map(|delivery| format!("{delivery:?}"));
    NativeDriverError::new_err((error.to_string(), class, delivery))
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
        let format = match format {
            "scf" => ArchiveFormat::Scf,
            "ucs" => ArchiveFormat::Ucs,
            "qkview" => ArchiveFormat::Qkview,
            _ => return Err(PyValueError::new_err("expected scf, ucs or qkview")),
        };
        let path: PathBuf = path.extract()?;
        Self::open(
            py,
            ReadConnection::Archive {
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
        if !timeout_seconds.is_finite() || timeout_seconds <= 0.0 {
            return Err(PyValueError::new_err(
                "timeout must be a positive finite number",
            ));
        }
        Self::open(
            py,
            ReadConnection::Rest {
                host: endpoint.0.into(),
                port: endpoint.1,
                username: credentials.0.into(),
                password: credentials.1.into(),
                verify_tls,
                timeout_seconds,
                tmsh,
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
            ReadConnection::Ssh {
                host: endpoint.0,
                port: endpoint.1,
                username: credentials.0,
                password: credentials.1,
                known_hosts,
            },
        )
    }

    fn observe(&self, py: Python<'_>, identity: &str, fields: Vec<String>) -> PyResult<String> {
        let invalid = |error: serde_json::Error| PyValueError::new_err(error.to_string());
        let id: ObjectId = serde_json::from_str(identity).map_err(invalid)?;
        let projection = Value::Object(
            fields
                .into_iter()
                .map(|field| (field, Value::Null))
                .collect::<Map<_, _>>(),
        );
        let observation = py
            .detach(|| self.0.observe(None, &id, &projection))
            .map_err(|error| read_error(&error))?;
        serde_json::to_string(&observation).map_err(invalid)
    }
}

impl ManagedSession {
    fn open(py: Python<'_>, options: ReadConnection) -> PyResult<Self> {
        py.detach(|| ReadSession::open(options))
            .map(Self)
            .map_err(|error| read_error(&error))
    }
}

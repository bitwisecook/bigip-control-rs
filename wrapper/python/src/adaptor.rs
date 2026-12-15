// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::path::PathBuf;

use pyo3::{create_exception, exceptions::PyValueError, prelude::*, types::PyBytes};
use serde_json::{Map, Value};
use tcl_bigip_rest::{
    lifecycle::ObjectId,
    managed::{ArchiveFormat, ConnectionQuery, ReadConnection, ReadError, ReadSession},
    routes::{InspectMethod, RouteCatalog},
};

create_exception!(
    f5orchestrator,
    NativeDriverError,
    pyo3::exceptions::PyRuntimeError
);

#[pyclass(frozen, module = "f5orchestrator._native")]
pub(crate) struct ManagedSession(ReadSession);

type NativeInspection = (u16, Vec<(String, String)>, Py<PyBytes>);

fn read_error(error: &ReadError) -> PyErr {
    let class = match error {
        ReadError::Rest(tcl_bigip_rest::appliance::Error::WrongDevice(_)) => {
            Some("WrongDevice".into())
        }
        _ => error.class().map(|class| format!("{class:?}")),
    };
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

    fn inspect(
        &self,
        py: Python<'_>,
        method: &str,
        route: &str,
        parameters: &Bound<'_, PyAny>,
        query: &Bound<'_, PyAny>,
    ) -> PyResult<NativeInspection> {
        let method = match method {
            "GET" => InspectMethod::Get,
            "HEAD" => InspectMethod::Head,
            "OPTIONS" => InspectMethod::Options,
            _ => {
                return Err(PyValueError::new_err(
                    "native inspection accepts GET, HEAD and OPTIONS",
                ));
            }
        };
        let parameters = parameters.extract::<Vec<String>>()?;
        let query = query.extract::<Vec<(String, String)>>()?;
        let parameters: Vec<_> = parameters.iter().map(String::as_str).collect();
        let query: Vec<_> = query
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        let endpoint = RouteCatalog::v21()
            .endpoint(route)
            .ok_or_else(|| PyValueError::new_err("route is not in the v21 catalogue"))?
            .bind(&parameters)
            .map_err(|error| PyValueError::new_err(error.to_string()))?
            .with_query(&query);
        let response = py
            .detach(|| self.0.inspect_endpoint(&endpoint, method))
            .map_err(|error| read_error(&error))?;
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| Some((name.as_str().into(), value.to_str().ok()?.into())))
            .collect();
        Ok((
            response.status().as_u16(),
            headers,
            PyBytes::new(py, response.body()).unbind(),
        ))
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

    fn connection_sample(&self, py: Python<'_>, listener_port: u16) -> PyResult<String> {
        let sample = py
            .detach(|| self.0.connection_sample(ConnectionQuery { listener_port }))
            .map_err(|error| read_error(&error))?;
        serde_json::to_string(&sample).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    fn profile_timing(&self, py: Python<'_>, rule: &str) -> PyResult<String> {
        let sample = py
            .detach(|| self.0.profile_timing(rule))
            .map_err(|error| read_error(&error))?;
        serde_json::to_string(&sample).map_err(|error| PyValueError::new_err(error.to_string()))
    }
}

impl ManagedSession {
    fn open(py: Python<'_>, options: ReadConnection) -> PyResult<Self> {
        py.detach(|| ReadSession::open(options))
            .map(Self)
            .map_err(|error| read_error(&error))
    }
}

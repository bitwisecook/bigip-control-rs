// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::path::PathBuf;

use pyo3::{create_exception, exceptions::PyValueError, prelude::*};
use serde_json::{Map, Value};
use tcl_bigip_io::PassphraseOptions;
use tcl_bigip_rest::{
    archive::{ArchiveDriver, Format},
    lifecycle::ObjectId,
    managed::{
        BasicConnection, NativeAppliance, ReadDriver, ReadError, TmshDriver, TmshList,
        TmshTransport,
    },
    ssh::SshConnection,
};

create_exception!(
    f5orchestrator,
    NativeDriverError,
    pyo3::exceptions::PyRuntimeError
);

#[pyclass(frozen, module = "f5orchestrator._native")]
pub(crate) struct ManagedSession {
    driver: Box<dyn ReadDriver + Send + Sync>,
    writer: String,
}

struct Ssh {
    host: String,
    port: u16,
    user: String,
    password: String,
    known_hosts: PathBuf,
}

impl TmshTransport for Ssh {
    fn list(&self, request: &TmshList<'_>) -> Result<String, ReadError> {
        SshConnection {
            host: &self.host,
            port: self.port,
            user: &self.user,
            password: &self.password,
            known_hosts: self.known_hosts.clone(),
        }
        .list(request)
    }
}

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
            "scf" => Format::Scf,
            "ucs" => Format::Ucs,
            "qkview" => Format::Qkview,
            _ => return Err(PyValueError::new_err("expected scf, ucs or qkview")),
        };
        let options = PassphraseOptions {
            explicit: passphrase,
            allow_prompt: false,
            ..Default::default()
        };
        let path: PathBuf = path.extract()?;
        let archive = py
            .detach(|| ArchiveDriver::open(&path, format, &options))
            .map_err(|error| read_error(&ReadError::Driver(error.to_string())))?;
        Ok(Self {
            driver: Box::new(archive),
            writer: "archive".into(),
        })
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
        let connection = BasicConnection {
            host: endpoint.0,
            port: endpoint.1,
            username: credentials.0,
            password: credentials.1,
            verify_tls,
            timeout_seconds,
        };
        let appliance = py
            .detach(|| {
                NativeAppliance::basic(&connection)
                    .map_err(tcl_bigip_rest::appliance::Error::from)?
                    .identify()
            })
            .map_err(|error| read_error(&error.into()))?;
        let writer = appliance
            .identity()
            .ok_or_else(|| PyValueError::new_err("device identity was not established"))?
            .member
            .clone();
        let driver: Box<dyn ReadDriver + Send + Sync> = if tmsh {
            Box::new(TmshDriver::new(writer.clone(), appliance))
        } else {
            Box::new(appliance)
        };
        Ok(Self { driver, writer })
    }

    #[staticmethod]
    fn connect_ssh(
        endpoint: (String, u16),
        credentials: (String, String),
        known_hosts: PathBuf,
    ) -> Self {
        let writer = endpoint.0.clone();
        let ssh = Ssh {
            host: endpoint.0,
            port: endpoint.1,
            user: credentials.0,
            password: credentials.1,
            known_hosts,
        };
        Self {
            driver: Box::new(TmshDriver::new(writer.clone(), ssh)),
            writer,
        }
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
            .detach(|| self.driver.observe(&self.writer, &id, &projection))
            .map_err(|error| read_error(&error))?;
        serde_json::to_string(&observation).map_err(invalid)
    }
}

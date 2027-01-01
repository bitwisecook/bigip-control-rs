// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Inspect an open verified TLS connection from a synchronous Python callback.

use std::{
    cell::RefCell,
    ffi::c_void,
    io::{self, Read, Write},
    net::SocketAddr,
    ptr::NonNull,
    sync::Arc,
};

use bigip_control::{
    Class, Error, Problem,
    transport::https::{
        CaCertificates,
        handshake::{self, InspectionError, LiveConnection},
    },
};
use pyo3::{prelude::*, types::PyBytes};

use crate::{
    error::core,
    tls_handshake::{Record, inputs, record},
};

const MAX_IO: usize = 64 * 1024;
pub(super) type Address = (String, u16, u32);

struct Active {
    connection: NonNull<c_void>,
    token: Arc<()>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

struct Restore(Option<Active>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.replace(self.0.take()));
    }
}

#[pyclass(frozen, module = "bigip_control._native")]
#[derive(Debug)]
struct TLSInspection {
    token: Arc<()>,
}

impl TLSInspection {
    fn with_socket<T>(
        &self,
        work: impl FnOnce(&mut LiveConnection<'_>) -> io::Result<T>,
    ) -> Result<T, Error> {
        ACTIVE.with(|active| {
            let mut slot = active.try_borrow_mut().map_err(|_| inactive())?;
            let active = slot
                .as_mut()
                .filter(|active| Arc::ptr_eq(&active.token, &self.token))
                .ok_or_else(inactive)?;
            // SAFETY: run installs a reborrow of this exact connection on this
            // thread. Restore clears it before the borrow ends. The slot's
            // mutable borrow excludes any other access during this operation.
            unsafe { work(active.connection.cast::<LiveConnection<'_>>().as_mut()) }
                .map_err(|error| io_problem(error.kind()))
        })
    }
}

#[pymethods]
impl TLSInspection {
    fn remaining_ms(&self, py: Python<'_>) -> PyResult<u64> {
        let duration = core(py, self.with_socket(|connection| connection.remaining()))?;
        let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        if millis == 0 {
            return core(py, Err(deadline()));
        }
        Ok(millis)
    }

    fn read<'py>(&self, py: Python<'py>, limit: usize) -> PyResult<Bound<'py, PyBytes>> {
        size(py, limit)?;
        let bytes = core(
            py,
            py.detach(|| {
                let mut bytes = vec![0; limit];
                let count = self.with_socket(|socket| socket.read(&mut bytes))?;
                bytes.truncate(count);
                Ok(bytes)
            }),
        )?;
        Ok(PyBytes::new(py, &bytes))
    }

    fn write(&self, py: Python<'_>, data: &Bound<'_, PyBytes>) -> PyResult<usize> {
        let bytes = data.as_bytes();
        size(py, bytes.len())?;
        core(
            py,
            py.detach(|| self.with_socket(|socket| socket.write(bytes))),
        )
    }

    fn flush(&self, py: Python<'_>) -> PyResult<()> {
        core(py, py.detach(|| self.with_socket(|socket| socket.flush())))
    }
}

fn size(py: Python<'_>, length: usize) -> PyResult<()> {
    if (1..=MAX_IO).contains(&length) {
        Ok(())
    } else {
        core(
            py,
            Err(Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                "the TLS inspection I/O size must be from 1 through 65536 bytes",
            )
            .into()),
        )
    }
}

fn inactive() -> Error {
    Problem::new(
        Class::Invalid,
        "bigip.key.invalid",
        "the TLS inspection is inactive or already in use on this thread",
    )
    .into()
}

pub(super) fn deadline() -> Error {
    Problem::new(
        Class::Deadline,
        "bigip.tls.inspection-deadline",
        "the verified TLS inspection has no remaining budget",
    )
    .into()
}

fn io_problem(kind: io::ErrorKind) -> Error {
    match kind {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => deadline(),
        _ => Problem::new(
            Class::Unavailable,
            "bigip.tls.inspection-io",
            "application I/O on the verified TLS connection failed",
        )
        .os_error(kind)
        .into(),
    }
}

pub(super) fn address(socket: SocketAddr) -> Address {
    let scope = match socket {
        SocketAddr::V4(_) => 0,
        SocketAddr::V6(v6) => v6.scope_id(),
    };
    (socket.ip().to_string(), socket.port(), scope)
}

pub(super) fn run(
    connection: &mut LiveConnection<'_>,
    callback: &Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    Python::attach(|py| {
        let observation = record(py, connection.observation());
        let local = address(connection.local_addr());
        let peer = address(connection.peer_addr());
        let token = Arc::new(());
        let handle = Py::new(
            py,
            TLSInspection {
                token: Arc::clone(&token),
            },
        )?;
        let previous = ACTIVE.with(|active| {
            active.replace(Some(Active {
                connection: NonNull::from(connection).cast(),
                token,
            }))
        });
        let _restore = Restore(previous);
        callback.call1(py, (handle, observation, local, peer))
    })
}

#[pyfunction]
fn inspect_tls_handshake(
    py: Python<'_>,
    endpoint: &str,
    verification_name: &str,
    sni: &str,
    ca_pem: &Bound<'_, PyBytes>,
    timeout_ms: i64,
    callback: &Bound<'_, PyAny>,
) -> PyResult<(Record, Py<PyAny>)> {
    let (endpoint, mode, timeout) = core(py, inputs(endpoint, sni, timeout_ms))?;
    let pem = ca_pem.as_bytes();
    let roots = core(
        py,
        py.detach(|| CaCertificates::from_pem(pem).map_err(|error| error.problem().into())),
    )?;
    let callback = callback.clone().unbind();
    let result = py.detach(|| {
        handshake::with_verified_connection(
            endpoint,
            verification_name,
            mode,
            &roots,
            timeout,
            |connection| run(connection, &callback),
        )
    });
    match result {
        Ok((observation, value)) => Ok((record(py, &observation), value)),
        Err(InspectionError::Inspection(error)) => Err(error),
        Err(InspectionError::Deadline) => core(py, Err(deadline())),
        Err(InspectionError::Probe(error)) => core(py, Err(error.problem().into())),
        Err(_) => core(
            py,
            Err(Problem::new(
                Class::Unavailable,
                "bigip.tls.inspection-io",
                "unrecognized TLS inspection failure",
            )
            .into()),
        ),
    }
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<TLSInspection>()?;
    module.add_function(wrap_pyfunction!(inspect_tls_handshake, module)?)
}

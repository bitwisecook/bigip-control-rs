// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Transfer serving TLS evidence from the SDK without an application exchange.

use std::{net::SocketAddr, time::Duration};

use bigip_control::transport::https::{
    CaCertificates,
    handshake::{self, Sni},
};
use bigip_control::{Class, Error, Problem};
use pyo3::{prelude::*, types::PyBytes};

use crate::{error::core, tls::unix_ns};

pub(super) type Record = (String, String, &'static str, i128, Py<PyBytes>, Py<PyBytes>);

fn invalid(message: &str) -> Error {
    Problem::new(Class::Invalid, "bigip.tls.probe-input", message).into()
}

pub(super) fn inputs(
    endpoint: &str,
    sni: &str,
    timeout_ms: i64,
) -> Result<(SocketAddr, Sni, Duration), Error> {
    let (endpoint, timeout) = endpoint_and_timeout(endpoint, timeout_ms)?;
    let mode = match sni {
        "send" => Sni::Send,
        "omit" => Sni::Omit,
        _ => return Err(invalid("invalid TLS SNI mode")),
    };
    Ok((endpoint, mode, timeout))
}

pub(super) fn endpoint_and_timeout(
    endpoint: &str,
    timeout_ms: i64,
) -> Result<(SocketAddr, Duration), Error> {
    let endpoint = endpoint
        .parse::<SocketAddr>()
        .ok()
        .filter(|address| address.port() != 0)
        .ok_or_else(|| invalid("expected a literal TLS socket address and nonzero port"))?;
    let timeout = u64::try_from(timeout_ms)
        .ok()
        .filter(|&value| value != 0)
        .map(Duration::from_millis)
        .ok_or_else(|| invalid("the TLS timeout must be at least one millisecond"))?;
    Ok((endpoint, timeout))
}

#[pyfunction]
pub(crate) fn probe_tls_handshake(
    py: Python<'_>,
    endpoint: &str,
    verification_name: &str,
    sni: &str,
    ca_pem: &Bound<'_, PyBytes>,
    timeout_ms: i64,
) -> PyResult<Record> {
    let (endpoint, mode, timeout) = core(py, inputs(endpoint, sni, timeout_ms))?;
    // The immutable bytes and DNS text stay alive during this synchronous call.
    let pem = ca_pem.as_bytes();
    let observation = core(
        py,
        py.detach(|| {
            let roots = CaCertificates::from_pem(pem).map_err(|error| error.problem())?;
            Ok(
                handshake::verify(endpoint, verification_name, mode, &roots, timeout)
                    .map_err(|error| error.problem())?,
            )
        }),
    )?;
    Ok(record(py, &observation))
}

pub(super) fn record(py: Python<'_>, observation: &handshake::Observation) -> Record {
    (
        observation.endpoint.to_string(),
        observation.verified_name.clone(),
        match observation.sni {
            Sni::Send => "send",
            Sni::Omit => "omit",
        },
        unix_ns(observation.started_at),
        PyBytes::new(py, &observation.trust_roots_sha256).unbind(),
        PyBytes::new(py, &observation.leaf_der).unbind(),
    )
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::time::Duration;

use bigip_control::transport::{
    https::CaCertificates,
    probe::{self, Protocol, Request, Source, Trust, TrustEvidence, Verb},
};
use bigip_control::{Class, Error, Problem};
use pyo3::{prelude::*, types::PyBytes};

use crate::{error::core, tls::unix_ns};

type RequestFields<'a> = (
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    Option<&'a str>,
    &'a str,
    &'a str,
);
type TrustFields<'a> = (bool, &'a [u8], Option<&'a [u8]>);
type TrustRecord = (String, Py<PyBytes>, Option<Py<PyBytes>>);

#[pyclass(frozen, get_all, name = "_HTTPProbeEvidence")]
#[derive(Debug)]
struct Record {
    peer: String,
    local: Option<String>,
    observed_protocol: &'static str,
    trust: Option<TrustRecord>,
    status: u16,
    headers: Vec<(String, String)>,
    started_at_ns: i128,
    headers_elapsed_ns: u128,
}

fn invalid(message: &str) -> Error {
    Problem::new(Class::Invalid, "bigip.http.probe-argument", message).into()
}

fn parse(
    fields: RequestFields<'_>,
    trust: TrustFields<'_>,
    timeout_ms: i64,
) -> Result<Request, Error> {
    let (endpoint, vantage, scope, authority, resource, host, protocol, method) = fields;
    let (tls, ca, leaf) = trust;
    let timeout = u64::try_from(timeout_ms)
        .ok()
        .filter(|value| *value != 0)
        .map(Duration::from_millis)
        .ok_or_else(|| invalid("the HTTP probe timeout must be at least one millisecond"))?;
    if [vantage, scope]
        .iter()
        .any(|text| text.len() > 1024 || text.contains('\0'))
        || endpoint.len() > 128
        || authority.len() > 260
        || host.is_some_and(|text| text.len() > 260)
        || ca.len() > 64 * 1024
    {
        return Err(invalid(
            "HTTP probe input exceeds its byte limit or contains NUL",
        ));
    }
    let protocol = match protocol {
        "HTTP/1.0" => Protocol::Http10,
        "HTTP/1.1" => Protocol::Http11,
        "HTTP/2" => Protocol::Http2,
        "HTTP/3" => Protocol::Http3,
        _ => return Err(invalid("unknown HTTP probe protocol")),
    };
    let verb = match method {
        "HEAD" => Verb::Head,
        "GET" => Verb::Get,
        _ => return Err(invalid("unknown HTTP probe method")),
    };
    let trust = if tls {
        Trust::Tls {
            roots: (!ca.is_empty())
                .then(|| CaCertificates::from_pem(ca))
                .transpose()
                .map_err(|error| error.problem())?,
            leaf_sha256: leaf
                .map(<[u8; 32]>::try_from)
                .transpose()
                .map_err(|_| invalid("expected a 32-byte HTTP leaf fingerprint"))?,
        }
    } else {
        if !ca.is_empty() || leaf.is_some() {
            return Err(invalid("cleartext HTTP cannot carry TLS trust material"));
        }
        Trust::Plain
    };
    Ok(Request {
        source: Source {
            vantage: vantage.into(),
            scope_revision: scope.into(),
        },
        endpoint: endpoint
            .parse()
            .map_err(|_| invalid("expected a literal HTTP socket address and port"))?,
        authority: authority
            .parse()
            .map_err(|_| invalid("invalid HTTP probe authority"))?,
        resource: probe::origin_path(resource).map_err(|error| error.problem())?,
        http_host: host
            .map(str::parse)
            .transpose()
            .map_err(|_| invalid("invalid HTTP probe Host authority"))?,
        protocol,
        verb,
        trust,
        timeout,
    })
}

#[pyfunction]
fn observe_http(
    py: Python<'_>,
    fields: RequestFields<'_>,
    trust: TrustFields<'_>,
    timeout_ms: i64,
) -> PyResult<Record> {
    let evidence = core(
        py,
        py.detach(|| {
            let request = parse(fields, trust, timeout_ms)?;
            Ok(probe::observe_blocking(request).map_err(|error| error.problem())?)
        }),
    )?;
    let trust = match evidence.trust {
        TrustEvidence::Plain => None,
        TrustEvidence::Verified {
            name,
            leaf_sha256,
            roots_sha256,
        } => Some((
            name,
            PyBytes::new(py, &leaf_sha256).unbind(),
            roots_sha256.map(|roots| PyBytes::new(py, &roots).unbind()),
        )),
    };
    Ok(Record {
        peer: evidence.peer.to_string(),
        local: evidence.local.map(|address| address.to_string()),
        observed_protocol: evidence.observed.as_str(),
        trust,
        status: evidence.status.as_u16(),
        headers: evidence.headers,
        started_at_ns: unix_ns(evidence.started_at),
        headers_elapsed_ns: evidence.headers_elapsed.as_nanos(),
    })
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<Record>()?;
    module.add_function(wrap_pyfunction!(observe_http, module)?)
}

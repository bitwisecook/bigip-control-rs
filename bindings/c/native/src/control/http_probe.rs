// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{thread, time::Duration};

use bigip_control::transport::{
    https::CaCertificates,
    probe::{self, Evidence, Protocol, Request, Source, Trust, TrustEvidence, Verb},
};
use bigip_control::{Class, Problem, http::uri::Authority};

use crate::ffi::{Bytes, Out};

use super::{
    error::{ErrorOut, Outcome, invalid, status},
    tls::Timestamp,
};

#[repr(C)]
pub struct RequestIn {
    vantage: Bytes,
    scope_revision: Bytes,
    endpoint: Bytes,
    authority: Bytes,
    resource: Bytes,
    http_host: Bytes,
    ca_pem: Bytes,
    leaf_sha256: Bytes,
    timeout_ms: u64,
    protocol: u32,
    method: u32,
    trust: u32,
}

fn protocol_code(value: Protocol) -> u32 {
    match value {
        Protocol::Http10 => 1,
        Protocol::Http11 => 2,
        Protocol::Http2 => 3,
        Protocol::Http3 => 4,
    }
}

unsafe fn bounded(bytes: &Bytes, limit: usize) -> Outcome<&[u8]> {
    // SAFETY: the caller keeps each C span readable for the call.
    let bytes = unsafe { bytes.readable() }.map_err(|error| invalid(error.to_string()))?;
    if bytes.len() > limit {
        return Err(invalid("HTTP probe input exceeds its byte limit"));
    }
    Ok(bytes)
}

unsafe fn string(bytes: &Bytes, limit: usize) -> Outcome<&str> {
    // SAFETY: the caller keeps the C span readable for the call.
    let bytes = unsafe { bounded(bytes, limit)? };
    let value = std::str::from_utf8(bytes).map_err(|_| invalid("expected HTTP probe UTF-8"))?;
    if value.contains('\0') {
        return Err(invalid("HTTP probe text contains NUL"));
    }
    Ok(value)
}

impl RequestIn {
    unsafe fn parse(&self) -> Outcome<Request> {
        let protocol = match self.protocol {
            1 => Protocol::Http10,
            2 => Protocol::Http11,
            3 => Protocol::Http2,
            4 => Protocol::Http3,
            _ => return Err(invalid("unknown HTTP probe protocol")),
        };
        let verb = match self.method {
            1 => Verb::Head,
            2 => Verb::Get,
            _ => return Err(invalid("unknown HTTP probe method")),
        };
        // SAFETY: the C request keeps the supplied byte spans readable.
        let (vantage, scope, endpoint, authority, resource, host, ca, leaf) = unsafe {
            (
                string(&self.vantage, 1024)?,
                string(&self.scope_revision, 1024)?,
                string(&self.endpoint, 128)?,
                string(&self.authority, 260)?,
                string(&self.resource, 1024)?,
                string(&self.http_host, 260)?,
                bounded(&self.ca_pem, 64 * 1024)?,
                bounded(&self.leaf_sha256, 32)?,
            )
        };
        let trust = match self.trust {
            1 if ca.is_empty() && leaf.is_empty() => Trust::Plain,
            2 => Trust::Tls {
                roots: (!ca.is_empty())
                    .then(|| CaCertificates::from_pem(ca))
                    .transpose()
                    .map_err(|error| error.problem())?,
                leaf_sha256: (!leaf.is_empty())
                    .then(|| <[u8; 32]>::try_from(leaf))
                    .transpose()
                    .map_err(|_| invalid("expected a 32-byte HTTP leaf fingerprint"))?,
            },
            _ => return Err(invalid("invalid HTTP probe trust mode or trust material")),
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
            http_host: (!host.is_empty())
                .then(|| host.parse())
                .transpose()
                .map_err(|_| invalid("invalid HTTP probe Host authority"))?,
            protocol,
            verb,
            trust,
            timeout: Duration::from_millis(self.timeout_ms),
        })
    }
}

fn runtime_error() -> bigip_control::Error {
    Problem::new(
        Class::Internal,
        "bigip.http.probe-runtime",
        "could not run the HTTP probe",
    )
    .into()
}

fn run(request: &Request) -> Outcome<Evidence> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|_| runtime_error())?;
    runtime
        .block_on(probe::observe(request))
        .map_err(|error| error.problem().into())
}

pub struct Owned {
    evidence: Evidence,
    started_at: Timestamp,
    endpoint: String,
    peer: String,
    local: Option<String>,
}

#[repr(C)]
pub struct Summary {
    vantage: Bytes,
    scope_revision: Bytes,
    endpoint: Bytes,
    authority: Bytes,
    resource: Bytes,
    http_host: Bytes,
    peer: Bytes,
    local: Bytes,
    verified_name: Bytes,
    leaf_sha256: Bytes,
    roots_sha256: Bytes,
    started_at: Timestamp,
    headers_elapsed_seconds: u64,
    headers_elapsed_nanoseconds: u32,
    requested_protocol: u32,
    observed_protocol: u32,
    method: u32,
    trust: u32,
    status: u16,
}

impl Owned {
    fn new(evidence: Evidence) -> Outcome<Self> {
        let started_at = Timestamp::from_time(evidence.started_at).ok_or_else(|| {
            Problem::new(
                Class::Internal,
                "bigip.http.probe-clock",
                "HTTP observation time is out of range",
            )
        })?;
        Ok(Self {
            started_at,
            endpoint: evidence.endpoint.to_string(),
            peer: evidence.peer.to_string(),
            local: evidence.local.map(|local| local.to_string()),
            evidence,
        })
    }

    fn summary(&self) -> Summary {
        let evidence = &self.evidence;
        let (trust, verified_name, leaf_sha256, roots_sha256) = match &evidence.trust {
            TrustEvidence::Plain => (1, Bytes::default(), Bytes::default(), Bytes::default()),
            TrustEvidence::Verified {
                name,
                leaf_sha256,
                roots_sha256,
            } => (
                2,
                name.as_bytes().into(),
                leaf_sha256.as_slice().into(),
                roots_sha256
                    .as_ref()
                    .map_or_else(Bytes::default, |digest| digest.as_slice().into()),
            ),
        };
        Summary {
            vantage: evidence.source.vantage.as_bytes().into(),
            scope_revision: evidence.source.scope_revision.as_bytes().into(),
            endpoint: self.endpoint.as_bytes().into(),
            authority: evidence.authority.as_str().as_bytes().into(),
            resource: evidence.resource.as_str().as_bytes().into(),
            http_host: evidence.http_host.as_ref().map(Authority::as_str).into(),
            peer: self.peer.as_bytes().into(),
            local: self.local.as_deref().into(),
            verified_name,
            leaf_sha256,
            roots_sha256,
            started_at: self.started_at,
            headers_elapsed_seconds: evidence.headers_elapsed.as_secs(),
            headers_elapsed_nanoseconds: evidence.headers_elapsed.subsec_nanos(),
            requested_protocol: protocol_code(evidence.requested),
            observed_protocol: protocol_code(evidence.observed),
            method: match evidence.verb {
                Verb::Head => 1,
                Verb::Get => 2,
            },
            trust,
            status: evidence.status.as_u16(),
        }
    }
}

/// # Safety
/// All input byte spans must be readable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_http_probe_observe(
    request: Option<&RequestIn>,
    out: Out<'_, Option<Box<Owned>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let output_present = out.is_some();
    status(out, error, || {
        if !output_present {
            return Err(invalid("missing HTTP probe output slot"));
        }
        let request = request.ok_or_else(|| invalid("missing HTTP probe request"))?;
        // SAFETY: the C caller keeps the supplied byte spans live.
        let request = unsafe { request.parse()? };
        let evidence = if tokio::runtime::Handle::try_current().is_ok() {
            // Tokio cannot block a different runtime on an entered runtime's thread.
            thread::Builder::new()
                .spawn(move || run(&request))
                .map_err(|_| runtime_error())?
                .join()
                .map_err(|_| runtime_error())??
        } else {
            run(&request)?
        };
        Owned::new(evidence)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_http_probe_get_summary(
    evidence: Option<&Owned>,
    out: Out<'_, Summary>,
) -> bool {
    let (Some(evidence), Some(out)) = (evidence, out) else {
        return false;
    };
    out.write(evidence.summary());
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_http_probe_header_count(evidence: Option<&Owned>) -> usize {
    evidence.map_or(0, |value| value.evidence.headers.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_http_probe_get_header(
    evidence: Option<&Owned>,
    index: usize,
    name: Out<'_, Bytes>,
    value: Out<'_, Bytes>,
) -> bool {
    let (Some((key, text)), Some(name), Some(value)) = (
        evidence.and_then(|entry| entry.evidence.headers.get(index)),
        name,
        value,
    ) else {
        return false;
    };
    name.write(key.as_bytes().into());
    value.write(text.as_bytes().into());
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_http_probe_free(_: Option<Box<Owned>>) {}

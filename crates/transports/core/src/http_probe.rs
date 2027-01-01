// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Portable request constraints and verification for application HTTP evidence.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    ops::RangeInclusive,
    time::Duration,
};

use bigip_call::{Advice, Class, Delivery, Problem};
use http::{
    HeaderValue, Method, StatusCode, Version,
    uri::{Authority, PathAndQuery},
};
use rustls_pki_types::ServerName;

/// Maximum number of retained response header pairs.
pub const REPORTED_HEADERS: usize = 32;
/// Maximum UTF-8 bytes retained from one allowed response header.
pub const REPORTED_VALUE_BYTES: usize = 1024;

/// True for the lower-case response header names retained by the native collector.
#[must_use]
pub fn reported_header(name: &str) -> bool {
    matches!(
        name,
        "alt-svc"
            | "cache-control"
            | "content-length"
            | "content-type"
            | "date"
            | "server"
            | "server-timing"
            | "vary"
    )
}

/// Select the exact response protocol. The probe never tries another.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protocol {
    /// HTTP/1.0 over TCP.
    Http10,
    /// HTTP/1.1 over TCP.
    Http11,
    /// HTTP/2 using ALPN or prior knowledge on cleartext TCP.
    Http2,
    /// HTTP/3 over QUIC.
    Http3,
}

impl Protocol {
    /// The HTTP message version corresponding to the selected protocol.
    #[must_use]
    pub const fn version(self) -> Version {
        match self {
            Self::Http10 => Version::HTTP_10,
            Self::Http11 => Version::HTTP_11,
            Self::Http2 => Version::HTTP_2,
            Self::Http3 => Version::HTTP_3,
        }
    }

    /// The observed wire spelling, for logging and binding projections.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http10 => "HTTP/1.0",
            Self::Http11 => "HTTP/1.1",
            Self::Http2 => "HTTP/2",
            Self::Http3 => "HTTP/3",
        }
    }

    /// The TLS ALPN offer for the selected protocol.
    #[must_use]
    pub const fn alpn(self) -> &'static [u8] {
        match self {
            Self::Http10 | Self::Http11 => b"http/1.1",
            Self::Http2 => b"h2",
            Self::Http3 => b"h3",
        }
    }
}

/// A probe only requests response headers. A GET can still start a server response body.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verb {
    /// HEAD.
    Head,
    /// GET.
    Get,
}

impl Verb {
    /// The HTTP method to place on the wire.
    #[must_use]
    pub const fn method(self) -> Method {
        match self {
            Self::Head => Method::HEAD,
            Self::Get => Method::GET,
        }
    }
}

/// Verification actually applied to the socket that served the response.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrustEvidence {
    /// Cleartext HTTP.
    Plain,
    /// Certificate and name were verified on the live TLS or QUIC connection.
    Verified {
        /// Name or IP checked against the certificate.
        name: String,
        /// SHA-256 fingerprint of the presented DER leaf.
        leaf_sha256: [u8; 32],
        /// Fingerprint of the explicit root set, or absent for Web PKI roots.
        roots_sha256: Option<[u8; 32]>,
    },
}

/// Operator-provided names identifying the caller's vantage and approval scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Source {
    /// The vantage selected by the host. The SDK also observes the local socket address.
    pub vantage: String,
    /// The reviewed scope associated with this request.
    pub scope_revision: String,
}

/// Validate and parse an origin-form resource.
///
/// # Errors
/// Refuses absolute targets, authority-like paths, fragments and backslashes.
pub fn origin_path(value: &str) -> Result<PathAndQuery, &'static str> {
    if value.len() > 1024
        || !value.starts_with('/')
        || value.starts_with("//")
        || value.contains(['#', '\\'])
    {
        return Err("HTTP probe requires an origin-form resource");
    }
    value.parse().map_err(|_| "invalid HTTP probe resource")
}

fn authority_name(authority: &Authority) -> Result<(&str, ServerName<'_>), &'static str> {
    let host = authority.host();
    let name = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let suffix = authority.as_str().strip_prefix(host);
    if authority.as_str().contains('@')
        || suffix != Some("") && authority.port_u16().is_none_or(|port| port == 0)
    {
        return Err("invalid HTTP probe authority");
    }
    let verify =
        ServerName::try_from(name).map_err(|_| "HTTP probe authority requires a DNS name or IP")?;
    Ok((name, verify))
}

/// Request identity that can be compared without opening a socket.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target<'a> {
    /// Reviewed vantage and scope revision.
    pub source: &'a Source,
    /// Literal peer socket.
    pub endpoint: SocketAddr,
    /// HTTP authority and TLS verification name.
    pub authority: &'a Authority,
    /// Origin-form resource.
    pub resource: &'a PathAndQuery,
    /// Optional HTTP/1.x Host override.
    pub http_host: Option<&'a Authority>,
    /// Requested wire protocol.
    pub protocol: Protocol,
    /// Permitted request method.
    pub verb: Verb,
}

impl<'a> Target<'a> {
    /// Check the target before dispatch and return the name to verify in TLS mode.
    ///
    /// # Errors
    /// The authority, literal endpoint, scope, resource or protocol is invalid.
    pub fn validate(self, cleartext: bool) -> Result<(&'a str, ServerName<'a>), &'static str> {
        let (name, verify) = authority_name(self.authority)?;
        if [&self.source.vantage, &self.source.scope_revision]
            .iter()
            .any(|value| value.trim().is_empty() || value.contains('\0'))
        {
            return Err("HTTP probe requires a vantage and scope revision");
        }
        if self.endpoint.port() == 0
            || self.endpoint.ip().is_unspecified()
            || self.endpoint.ip().is_multicast()
            || self.endpoint.ip() == IpAddr::V4(Ipv4Addr::BROADCAST)
            || self
                .authority
                .port_u16()
                .is_some_and(|port| port != self.endpoint.port())
            || name
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip != self.endpoint.ip())
        {
            return Err("HTTP probe authority does not match the pinned endpoint");
        }
        origin_path(self.resource.as_str())?;
        if cleartext && self.protocol == Protocol::Http3 {
            return Err("HTTP/3 requires TLS");
        }
        if let Some(host) = self.http_host {
            if !matches!(self.protocol, Protocol::Http10 | Protocol::Http11) {
                return Err("HTTP/2 and HTTP/3 use the target authority");
            }
            authority_name(host)?;
        }
        Ok((name, verify))
    }
}

/// Independently approved trust for evidence imported from a native host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrustPolicy {
    /// Explicitly cleartext.
    Plain,
    /// TLS with a particular root set and an optional exact leaf.
    Tls {
        /// Fingerprint of the explicit root set, or None for the public Web PKI bundle.
        roots_sha256: Option<[u8; 32]>,
        /// Required presented leaf DER fingerprint, if independently pinned.
        leaf_sha256: Option<[u8; 32]>,
    },
}

/// Returned evidence from an independently trusted host.
#[derive(Debug)]
pub struct Receipt<'a> {
    /// Request identity reported by the host.
    pub target: Target<'a>,
    /// Actual peer.
    pub peer: SocketAddr,
    /// Local socket address, if the transport reports one.
    pub local: Option<SocketAddr>,
    /// Wire protocol observed by the host.
    pub observed_protocol: Protocol,
    /// Final response status.
    pub status: StatusCode,
    /// Safe projected headers, including repeated fields.
    pub headers: &'a [(String, String)],
    /// Certificate or cleartext evidence observed by the host.
    pub trust: &'a TrustEvidence,
    /// Probe start as Unix nanoseconds.
    pub started_at_unix_ns: u128,
    /// Monotonic time until complete response headers.
    pub headers_elapsed: Duration,
}

fn refusal(class: Class, code: &'static str, message: &'static str, delivery: Delivery) -> Problem {
    let mut problem = Problem::new(class, code, message)
        .operation("transport.http-probe")
        .delivered(delivery);
    problem.retry = Advice::Never;
    problem
}

/// Admit matching evidence from an already authenticated, authorized host.
///
/// This checks the receipt against independently reviewed constraints. Host
/// authentication and accurate observation are responsibilities of the caller.
/// The start window is inclusive and must use the authorized host's wall clock.
///
/// # Errors
/// Invalid constraints, missing trust, out-of-window evidence, or mismatched
/// or malformed observations are refused.
pub fn verify(
    target: Target<'_>,
    trust: TrustPolicy,
    timeout: Duration,
    start_window: RangeInclusive<u128>,
    receipt: &Receipt<'_>,
) -> Result<(), Problem> {
    let invalid = |message| {
        refusal(
            Class::Invalid,
            "bigip.http.probe-argument",
            message,
            Delivery::NotSent,
        )
    };
    let (name, _) = target
        .validate(trust == TrustPolicy::Plain)
        .map_err(invalid)?;
    if timeout.is_zero() || start_window.is_empty() {
        return Err(invalid(
            "HTTP probe evidence needs a positive timeout and a valid start window",
        ));
    }

    let mismatch = |message| {
        refusal(
            Class::Integrity,
            "bigip.http.probe-evidence",
            message,
            Delivery::Answered,
        )
    };
    if receipt.target != target
        || receipt.peer != target.endpoint
        || receipt.observed_protocol != target.protocol
    {
        return Err(mismatch(
            "HTTP probe evidence does not match the reviewed scope, peer or protocol",
        ));
    }
    if !start_window.contains(&receipt.started_at_unix_ns) || receipt.headers_elapsed >= timeout {
        return Err(mismatch(
            "HTTP probe evidence falls outside the reviewed time bounds",
        ));
    }
    match (trust, receipt.trust) {
        (TrustPolicy::Plain, TrustEvidence::Plain) => {}
        (
            TrustPolicy::Tls {
                roots_sha256,
                leaf_sha256,
            },
            TrustEvidence::Verified {
                name: observed_name,
                leaf_sha256: observed_leaf,
                roots_sha256: observed_roots,
            },
        ) if observed_name == name
            && *observed_roots == roots_sha256
            && leaf_sha256.is_none_or(|leaf| leaf == *observed_leaf) => {}
        _ => {
            return Err(mismatch(
                "HTTP probe evidence does not match the reviewed trust policy",
            ));
        }
    }
    if receipt.status.is_informational()
        || receipt.local.is_some_and(|address| address.port() == 0)
        || receipt.headers.len() > REPORTED_HEADERS
        || receipt.headers.iter().any(|(name, value)| {
            !reported_header(name)
                || value.len() > REPORTED_VALUE_BYTES
                || !HeaderValue::from_str(value).is_ok_and(|value| value.to_str().is_ok())
        })
    {
        return Err(mismatch(
            "HTTP probe evidence has an invalid socket, status or header projection",
        ));
    }
    Ok(())
}

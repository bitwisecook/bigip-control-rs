// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! JSON projection of the socket-free HTTP receipt verifier.

use std::{net::SocketAddr, ops::RangeInclusive, time::Duration};

use bigip_control::transport::http_probe::{
    self, Protocol, Receipt, Source, Target, TrustEvidence, TrustPolicy, Verb,
};
use http::{
    StatusCode,
    uri::{Authority, PathAndQuery},
};
use serde::Deserialize;
use serde_json::Value;

use crate::Failure;

#[derive(Deserialize)]
#[serde(remote = "Protocol")]
enum WireProtocol {
    #[serde(rename = "HTTP/1.0")]
    Http10,
    #[serde(rename = "HTTP/1.1")]
    Http11,
    #[serde(rename = "HTTP/2")]
    Http2,
    #[serde(rename = "HTTP/3")]
    Http3,
}

#[derive(Deserialize)]
#[serde(remote = "Verb", rename_all = "UPPERCASE")]
enum WireVerb {
    Head,
    Get,
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Digest([u8; 32]);

impl TryFrom<String> for Digest {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let mut bytes = [0; 32];
        hex::decode_to_slice(&value, &mut bytes).map_err(|_| "expected a SHA-256 digest")?;
        Ok(Self(bytes))
    }
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Nanos(u128);

impl TryFrom<String> for Nanos {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() > 29 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("expected unsigned decimal nanoseconds");
        }
        let nanos: u128 = value
            .parse()
            .map_err(|_| "expected unsigned decimal nanoseconds")?;
        if nanos > Duration::MAX.as_nanos() {
            return Err("nanoseconds exceed the supported range");
        }
        Ok(Self(nanos))
    }
}

impl Nanos {
    fn duration(&self) -> Duration {
        let seconds = u64::try_from(self.0 / 1_000_000_000).expect("decoded seconds fit in u64");
        let nanos = u32::try_from(self.0 % 1_000_000_000).expect("fraction fits in u32");
        Duration::new(seconds, nanos)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TargetFields {
    vantage: String,
    scope_revision: String,
    endpoint: SocketAddr,
    authority: String,
    resource: String,
    http_host: Option<String>,
    #[serde(with = "WireProtocol")]
    protocol: Protocol,
    #[serde(with = "WireVerb")]
    method: Verb,
}

struct ParsedTarget {
    source: Source,
    endpoint: SocketAddr,
    authority: Authority,
    resource: PathAndQuery,
    http_host: Option<Authority>,
    protocol: Protocol,
    verb: Verb,
}

impl TryFrom<TargetFields> for ParsedTarget {
    type Error = Failure;

    fn try_from(fields: TargetFields) -> Result<Self, Self::Error> {
        let authority = |value: &str| {
            value
                .parse()
                .map_err(|_| Failure::invalid("expected an HTTP authority"))
        };
        if fields.vantage.len() > 512
            || fields.scope_revision.len() > 512
            || fields.authority.len() > 512
            || fields
                .http_host
                .as_ref()
                .is_some_and(|host| host.len() > 512)
        {
            return Err(Failure::invalid(
                "HTTP target identity exceeds the supported size",
            ));
        }
        Ok(Self {
            source: Source {
                vantage: fields.vantage,
                scope_revision: fields.scope_revision,
            },
            endpoint: fields.endpoint,
            authority: authority(&fields.authority)?,
            resource: http_probe::origin_path(&fields.resource).map_err(Failure::invalid)?,
            http_host: fields.http_host.as_deref().map(authority).transpose()?,
            protocol: fields.protocol,
            verb: fields.method,
        })
    }
}

impl ParsedTarget {
    fn target(&self) -> Target<'_> {
        Target {
            source: &self.source,
            endpoint: self.endpoint,
            authority: &self.authority,
            resource: &self.resource,
            http_host: self.http_host.as_ref(),
            protocol: self.protocol,
            verb: self.verb,
        }
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "mode",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Trust {
    Plain,
    Tls {
        #[serde(rename = "rootsSHA256")]
        roots_sha256: Option<Digest>,
        #[serde(rename = "leafSHA256")]
        leaf_sha256: Option<Digest>,
    },
}

impl From<Trust> for TrustPolicy {
    fn from(value: Trust) -> Self {
        match value {
            Trust::Plain => Self::Plain,
            Trust::Tls {
                roots_sha256,
                leaf_sha256,
            } => Self::Tls {
                roots_sha256: roots_sha256.map(|digest| digest.0),
                leaf_sha256: leaf_sha256.map(|digest| digest.0),
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    target: TargetFields,
    trust: Trust,
    timeout_ms: u64,
    not_before_unix_ns: Nanos,
    not_after_unix_ns: Nanos,
}

impl Selection {
    fn window(&self) -> RangeInclusive<u128> {
        self.not_before_unix_ns.0..=self.not_after_unix_ns.0
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Verified {
    name: String,
    #[serde(rename = "leafSHA256")]
    leaf_sha256: Digest,
    #[serde(rename = "rootsSHA256")]
    roots_sha256: Option<Digest>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Capture {
    target: TargetFields,
    peer: SocketAddr,
    local: Option<SocketAddr>,
    #[serde(with = "WireProtocol")]
    observed_protocol: Protocol,
    status: u16,
    headers: Vec<(String, String)>,
    verified: Option<Verified>,
    started_at_unix_ns: Nanos,
    headers_elapsed_ns: Nanos,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    selection: Selection,
    receipt: Capture,
}

pub(crate) fn review(input: Value) -> Result<Value, Failure> {
    let selection: Selection = serde_json::from_value(input)?;
    if selection.timeout_ms == 0 || selection.window().is_empty() {
        return Err(Failure::invalid(
            "HTTP probe needs a positive timeout and a valid start window",
        ));
    }
    let target: ParsedTarget = selection.target.try_into()?;
    target
        .target()
        .validate(matches!(selection.trust, Trust::Plain))
        .map_err(Failure::invalid)?;
    Ok(Value::Null)
}

pub(crate) fn verify(input: Value) -> Result<Value, Failure> {
    let Import { selection, receipt } = serde_json::from_value(input)?;
    let window = selection.window();
    let expected: ParsedTarget = selection.target.try_into()?;
    let actual: ParsedTarget = receipt.target.try_into()?;
    let trust = match receipt.verified {
        Some(verified) => TrustEvidence::Verified {
            name: verified.name,
            leaf_sha256: verified.leaf_sha256.0,
            roots_sha256: verified.roots_sha256.map(|digest| digest.0),
        },
        None => TrustEvidence::Plain,
    };
    let receipt = Receipt {
        target: actual.target(),
        peer: receipt.peer,
        local: receipt.local,
        observed_protocol: receipt.observed_protocol,
        status: StatusCode::from_u16(receipt.status)
            .map_err(|_| Failure::invalid("expected an HTTP status code"))?,
        headers: &receipt.headers,
        trust: &trust,
        started_at_unix_ns: receipt.started_at_unix_ns.0,
        headers_elapsed: receipt.headers_elapsed_ns.duration(),
    };
    http_probe::verify(
        expected.target(),
        selection.trust.into(),
        Duration::from_millis(selection.timeout_ms),
        window,
        &receipt,
    )?;
    Ok(Value::Null)
}

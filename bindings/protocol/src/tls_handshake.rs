// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Validate host-supplied handshake evidence without opening a socket.

use std::{net::SocketAddr, ops::RangeInclusive};

use bigip_control::{Class, Problem};
use rustls_pki_types::DnsName;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::{
    Failure,
    receipt::{Digest, Nanos},
};

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Sni {
    Send,
    Omit,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Target {
    vantage: String,
    scope_revision: String,
    pub(crate) endpoint: SocketAddr,
    pub(crate) verification_name: String,
    pub(crate) sni: Sni,
    pub(crate) timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Review {
    pub(crate) target: Target,
    #[serde(rename = "trustRootsSHA256")]
    trust_roots: Digest,
    #[serde(rename = "leafSHA256")]
    pub(crate) leaf_pin: Option<Digest>,
    not_before_unix_ns: Nanos,
    not_after_unix_ns: Nanos,
}

impl Review {
    pub(crate) fn window(&self) -> RangeInclusive<u128> {
        self.not_before_unix_ns.0..=self.not_after_unix_ns.0
    }

    pub(crate) fn validate(&self) -> Result<(), Failure> {
        for label in [&self.target.vantage, &self.target.scope_revision] {
            if label.trim().is_empty() || label.len() > 512 || label.chars().any(char::is_control) {
                return Err(Failure::invalid(
                    "expected a bounded TLS observation identity",
                ));
            }
        }
        if !concrete(self.target.endpoint) || self.target.endpoint.ip().is_multicast() {
            return Err(Failure::invalid(
                "expected a literal unicast TLS endpoint and nonzero port",
            ));
        }
        DnsName::try_from(self.target.verification_name.as_str())
            .map_err(|_| Failure::invalid("expected a DNS verification name"))?;
        if self.target.timeout_ms == 0
            || self.target.timeout_ms > 9_007_199_254_740_991
            || self.window().is_empty()
        {
            return Err(Failure::invalid(
                "TLS evidence needs a positive timeout and a valid start window",
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Receipt {
    pub(crate) target: Target,
    pub(crate) peer: SocketAddr,
    pub(crate) local: SocketAddr,
    pub(crate) started_at_unix_ns: Nanos,
    #[serde(rename = "trustRootsSHA256")]
    trust_roots: Digest,
    #[serde(rename = "leafSHA256")]
    leaf_fingerprint: Digest,
    #[serde(rename = "leafDER")]
    leaf_der: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    review: Review,
    receipt: Receipt,
}

fn concrete(address: SocketAddr) -> bool {
    address.port() != 0 && !address.ip().is_unspecified()
}

fn mismatch(message: &str) -> Failure {
    Problem::new(Class::Integrity, "bigip.tls.probe-evidence", message).into()
}

pub(crate) fn review(input: Value) -> Result<Value, Failure> {
    serde_json::from_value::<Review>(input)?.validate()?;
    Ok(Value::Null)
}

/// Check the native host's explicit CA input before it opens a connection.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn prepare(input: Value) -> Result<Value, Failure> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Capture {
        review: Review,
        ca_pem: String,
    }

    let Capture { review, ca_pem } = serde_json::from_value(input)?;
    review.prepare_roots(&ca_pem)?;
    Ok(Value::Null)
}

#[cfg(not(target_family = "wasm"))]
impl Review {
    pub(crate) fn prepare_roots(
        &self,
        ca_pem: &str,
    ) -> Result<bigip_control::transport::https::CaCertificates, Failure> {
        use bigip_control::transport::https::{CaCertificates, handshake::trust_roots_fingerprint};
        self.validate()?;
        let now = bigip_control::clock::wall_time()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .map_err(|_| mismatch("the native TLS host clock precedes the Unix epoch"))?;
        if !self.window().contains(&now.as_nanos()) {
            return Err(mismatch("the native TLS observation window is inactive"));
        }
        if ca_pem.len() > 256 * 1024 {
            return Err(Failure::invalid(
                "TLS authorities exceed the supported size",
            ));
        }
        let authorities = CaCertificates::from_pem(ca_pem)
            .map_err(|error| Failure::invalid(error.to_string()))?;
        if trust_roots_fingerprint(&authorities) != self.trust_roots.0 {
            return Err(mismatch(
                "the native TLS authorities differ from the reviewed roots",
            ));
        }
        Ok(authorities)
    }
}

pub(crate) fn verify(input: Value) -> Result<Value, Failure> {
    let Import { review, receipt } = serde_json::from_value(input)?;
    check(&review, &receipt)?;
    Ok(Value::Null)
}

pub(crate) fn check(review: &Review, receipt: &Receipt) -> Result<(), Failure> {
    review.validate()?;
    if receipt.target != review.target
        || receipt.peer != review.target.endpoint
        || !concrete(receipt.local)
        || receipt.local.ip().is_multicast()
        || receipt.peer.is_ipv4() != receipt.local.is_ipv4()
    {
        return Err(mismatch("the TLS socket differs from the reviewed target"));
    }
    if !review.window().contains(&receipt.started_at_unix_ns.0) {
        return Err(mismatch(
            "the TLS handshake started outside the reviewed time window",
        ));
    }
    if receipt.trust_roots != review.trust_roots {
        return Err(mismatch("the handshake used a different trust root set"));
    }

    if receipt.leaf_der.is_empty() || receipt.leaf_der.len() > 128 * 1024 {
        return Err(Failure::invalid("expected a bounded DER leaf certificate"));
    }
    let leaf = hex::decode(&receipt.leaf_der)
        .map_err(|_| Failure::invalid("expected hexadecimal DER certificate bytes"))?;
    let (trailing, _) = x509_parser::parse_x509_certificate(&leaf)
        .map_err(|_| Failure::invalid("expected a DER leaf certificate"))?;
    if !trailing.is_empty() {
        return Err(Failure::invalid(
            "unexpected bytes after the DER leaf certificate",
        ));
    }
    let fingerprint: [u8; 32] = Sha256::digest(leaf).into();
    if fingerprint != receipt.leaf_fingerprint.0
        || review
            .leaf_pin
            .as_ref()
            .is_some_and(|pin| pin.0 != fingerprint)
    {
        return Err(mismatch(
            "the serving leaf does not match the reviewed certificate evidence",
        ));
    }
    Ok(())
}

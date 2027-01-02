// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Protected reads of a single-cluster `OpenBao` PKI issuer.

mod audit;
mod sign;
pub use audit::OpenBaoSigningAudit;
pub use sign::{OpenBaoIssue, OpenBaoIssued, OpenBaoPkiSigner, OpenBaoSignRequest};

use std::fmt;

use bigip_orchestrator::estate::{
    definitions::Digest,
    history::certificates::{StatusProof, Version},
    inventory::Time,
};
use serde::Deserialize;

use super::{CompleteCrl, openbao::segment, validate_complete_crl};
use crate::{
    Call, Class, Error, Problem,
    transport::{HttpExchange, HttpRequest},
};

/// A PKI issuer whose issuance and revocations are owned by one cluster.
/// A cluster-local CRL cannot establish status for a multi-cluster issuer.
#[derive(Clone, Debug)]
pub struct OpenBaoPkiScope {
    pub cluster_id: String,
    pub mount: String,
    pub issuer_id: String,
    pub issuer: Digest,
    pub issuer_certificate: Digest,
    pub maximum_crl_age_seconds: u64,
}

/// Reads the complete local CRL from a pinned, protected `OpenBao` endpoint.
/// This API uses public issuer resources and carries no PKI write credentials.
pub struct OpenBaoPki<'a> {
    exchange: &'a dyn HttpExchange,
    scope: OpenBaoPkiScope,
    issuer_der: &'a [u8],
}

impl fmt::Debug for OpenBaoPki<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("OpenBaoPki")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<'a> OpenBaoPki<'a> {
    /// Pin the immutable issuer identifier and certificate fingerprint.
    ///
    /// # Errors
    /// The route, grant or pinned issuer cannot be qualified.
    pub fn new(
        exchange: &'a dyn HttpExchange,
        scope: OpenBaoPkiScope,
        issuer_der: &'a [u8],
    ) -> Result<Self, Problem> {
        if !exchange.protects_secrets()
            || !uuid(&scope.cluster_id)
            || !uuid(&scope.issuer_id)
            || !scope.mount.split('/').all(segment)
            || scope.maximum_crl_age_seconds == 0
            || CompleteCrl::issuer_fingerprint(issuer_der).ok() != Some(scope.issuer_certificate)
        {
            return Err(scope_mismatch());
        }
        Ok(Self {
            exchange,
            scope,
            issuer_der,
        })
    }

    /// Check the exact issued leaf against the current signed issuer list.
    /// Reads the cluster identity around the CRL and retains a bounded proof.
    ///
    /// # Errors
    /// The route is unavailable, the cluster or issuer differs, or the CRL
    /// cannot prove current status.
    pub fn status(
        &self,
        call: &Call,
        issued: &Version,
        leaf_der: &[u8],
        intermediates_der: &[Vec<u8>],
        now: Time,
    ) -> Result<StatusProof, Error> {
        if issued.issuer != self.scope.issuer {
            return Err(scope_mismatch().into());
        }
        self.verify_cluster(call)?;
        let path = format!(
            "/v1/{}/issuer/{}/crl/der",
            self.scope.mount, self.scope.issuer_id
        );
        let crl = self.get(call, path, "application/pkix-crl", 2 * 1024 * 1024)?;
        self.verify_cluster(call)?;
        let supplied = CompleteCrl {
            issuer: self.scope.issuer,
            issuer_certificate: self.scope.issuer_certificate,
            issuer_der: self.issuer_der,
            leaf_der,
            intermediates_der,
            crl_der: &crl,
            maximum_age_seconds: self.scope.maximum_crl_age_seconds,
        };
        validate_complete_crl(issued, &supplied, now).map_err(|error| {
            Problem::new(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                error.to_string(),
            )
            .into()
        })
    }

    fn verify_cluster(&self, call: &Call) -> Result<(), Error> {
        let reply = self.get(
            call,
            "/v1/sys/seal-status".into(),
            "application/json",
            64 * 1024,
        )?;
        let installed: Cluster = serde_json::from_slice(&reply).map_err(|_| scope_mismatch())?;
        if !installed.initialized || installed.sealed || installed.id != self.scope.cluster_id {
            return Err(scope_mismatch().into());
        }
        Ok(())
    }

    fn get(&self, call: &Call, path: String, accept: &str, limit: usize) -> Result<Vec<u8>, Error> {
        call.check()?;
        let request = HttpRequest::new("GET", path)
            .header("Accept", accept)
            .header("Cache-Control", "no-cache");
        let unavailable = || {
            Problem::new(
                Class::Unavailable,
                "bigip.transport.failed",
                "the scoped OpenBao PKI read did not return verifiable evidence",
            )
        };
        let reply = self.exchange.exchange(call, &request).map_err(|failure| {
            if failure.class == Class::Denied {
                scope_mismatch()
            } else {
                unavailable()
            }
        })?;
        match reply.status {
            200 if reply.body.len() <= limit => Ok(reply.body),
            401 | 403 => Err(scope_mismatch().into()),
            _ => Err(unavailable().into()),
        }
    }
}

#[derive(Deserialize)]
struct Cluster {
    initialized: bool,
    sealed: bool,
    #[serde(rename = "cluster_id")]
    id: String,
}

fn scope_mismatch() -> Problem {
    Problem::new(
        Class::Denied,
        "bigip.ownership.other",
        "the OpenBao PKI route does not match the reviewed issuer",
    )
}

fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
            }
        })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU8, Ordering};

    use rcgen::{CertificateParams, KeyPair};
    use serde_json::json;

    use super::*;
    use crate::transport::HttpReply;

    #[test]
    fn a_foreign_cluster_cannot_supply_a_local_revocation_list() {
        #[derive(Default)]
        struct Foreign(AtomicU8);

        impl HttpExchange for Foreign {
            fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
                assert_eq!(request.method, "GET");
                assert_eq!(request.path, "/v1/sys/seal-status");
                assert_eq!(request.header_value("X-Vault-Token"), None);
                self.0.fetch_add(1, Ordering::Relaxed);
                Ok(HttpReply {
                    status: 200, headers: vec![], body: json!({
                        "initialized":true, "sealed":false, "cluster_id":"76d0522c-7f97-4077-a189-a528970ca67a",
                    }).to_string().into_bytes(),
                })
            }
            fn protects_secrets(&self) -> bool {
                true
            }
        }

        let transport = Foreign::default();
        let ca = CertificateParams::new(Vec::new())
            .unwrap()
            .self_signed(&KeyPair::generate().unwrap())
            .unwrap();
        let pin = Digest::of("pki-fixture", &"issuer").unwrap();
        let reader = OpenBaoPki::new(
            &transport,
            OpenBaoPkiScope {
                cluster_id: "8b378fef-5d7b-4a56-9a7d-e964a1db176e".into(),
                mount: "test-pki".into(),
                issuer_id: "d7a8664a-0f38-47c6-9db6-9c052c640529".into(),
                issuer: pin,
                issuer_certificate: CompleteCrl::issuer_fingerprint(ca.der()).unwrap(),
                maximum_crl_age_seconds: 900,
            },
            ca.der(),
        )
        .unwrap();
        let issued = Version {
            issuer: pin,
            names: ["shop.example.test.".into()].into(),
            order: pin,
            csr: pin,
            public_key: pin,
            key_version: pin,
            chain: pin,
            serial: "1".into(),
            valid_from: Time(1),
            valid_until: Time(1000),
            proof: pin,
        };
        let refused = reader
            .status(&Call::new(), &issued, &[], &[], Time(12))
            .unwrap_err();
        assert_eq!(refused.problem().class, Class::Denied);
        assert_eq!(transport.0.load(Ordering::Relaxed), 1);
    }
}

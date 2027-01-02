// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded inspection of one `OpenBao` dynamic secret lease.

use std::{fmt, num::NonZeroU32, sync::Arc, time::Duration};

use bigip_call::secret::SecretToken;
use bigip_orchestrator::estate::{definitions::Digest, inventory::Time};
use bigip_secrets::{
    SecretValue,
    zeroize::{Zeroize, Zeroizing},
};
use serde::Deserialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{matches_cluster, segment, uuid, valid_bearer};
use crate::{
    Call, Class, Error, Problem,
    transport::{HttpExchange, HttpRequest},
};

/// The exact worker token and reviewed temporal bounds for a lease read.
#[derive(Clone, Debug)]
pub struct OpenBaoLeaseScope {
    pub cluster_id: String,
    pub credential: SecretToken,
    pub freshness_seconds: NonZeroU32,
    pub maximum_clock_skew_seconds: u32,
}

/// A short-lived receipt without the native lease identifier or credential.
#[derive(Clone, Debug)]
pub struct OpenBaoLeaseProof {
    pub credential: SecretToken,
    pub observed: Time,
    pub fresh_until: Time,
    pub expires: Time,
    pub renewable: bool,
    pub proof: Digest,
}

impl OpenBaoLeaseProof {
    /// Whether this exact version is usable for the required time window.
    #[must_use]
    pub fn covers(&self, credential: &SecretToken, now: Time, required_until: Time) -> bool {
        credential == &self.credential
            && self.observed <= now
            && now <= required_until
            && required_until < self.fresh_until
            && required_until < self.expires
    }
}

/// Reads the metadata of the exact native lease already issued to this
/// worker. The lookup token and native lease identifier remain in custody.
pub struct OpenBaoLease {
    exchange: Arc<dyn HttpExchange>,
    scope: OpenBaoLeaseScope,
    lease: SecretValue,
    token: SecretValue,
}

impl fmt::Debug for OpenBaoLease {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("OpenBaoLease").finish_non_exhaustive()
    }
}

impl OpenBaoLease {
    /// Bind an already acquired lease to one exact credential version and an
    /// authenticated cluster. The lookup token needs the lease metadata grant.
    ///
    /// # Errors
    /// The route, protected identifier, worker grant or scope is invalid.
    pub fn new(
        exchange: Arc<dyn HttpExchange>,
        scope: OpenBaoLeaseScope,
        lease: SecretValue,
        token: SecretValue,
    ) -> Result<Self, Problem> {
        if !exchange.protects_secrets()
            || !uuid(&scope.cluster_id)
            || scope.credential.source().is_none()
            || scope.credential.version().is_none()
            || lease.reveal_text().map_or(true, |id| {
                id.len() > 2048 || !id.contains('/') || !id.split('/').all(segment)
            })
            || token
                .reveal_text()
                .map_or(true, |token| !valid_bearer(token))
        {
            return Err(scope_mismatch());
        }
        Ok(Self {
            exchange,
            scope,
            lease,
            token,
        })
    }

    /// Read the exact lease once and prove its cluster, positive remaining TTL,
    /// reported lifetime and agreement with the supplied UTC observation time.
    ///
    /// # Errors
    /// Missing, expired, inaccessible or different lease, unprotected reply,
    /// skew beyond the configured bound, or an unfinished cluster read.
    pub fn inspect(
        &self,
        call: &Call,
        credential: &SecretToken,
        now: Time,
    ) -> Result<OpenBaoLeaseProof, Error> {
        if credential != &self.scope.credential {
            return Err(scope_mismatch().into());
        }
        let freshness = u64::from(self.scope.freshness_seconds.get());
        let call = call.capped_within(Duration::from_secs(freshness));
        self.verify_cluster(&call)?;
        let lease = self.lease.reveal_text().map_err(|_| scope_mismatch())?;
        let token = self.token.reveal_text().map_err(|_| scope_mismatch())?;
        let mut request = HttpRequest::new("POST", "/v1/sys/leases/lookup")
            .header("X-Vault-Token", token)
            .header("Content-Type", "application/json")
            .header("Cache-Control", "no-cache");
        request.body =
            serde_json::to_vec(&Lookup { lease_id: lease }).map_err(|_| scope_mismatch())?;
        let reply = self.exchange.exchange(&call, &request);
        request.headers[0].1.zeroize();
        request.body.zeroize();
        let reply = reply.map_err(|_| unavailable())?;
        let body = Zeroizing::new(reply.body);
        if reply.status != 200 || body.len() > 64 * 1024 {
            return Err(unavailable().into());
        }
        let envelope: Envelope<'_> = serde_json::from_slice(&body).map_err(|_| unavailable())?;
        if envelope.data.id != lease {
            return Err(scope_mismatch().into());
        }
        let proof = checked_proof(&self.scope, &envelope.data, now)?;
        self.verify_cluster(&call)?;
        Ok(proof)
    }

    fn verify_cluster(&self, call: &Call) -> Result<(), Error> {
        call.check()?;
        let request =
            HttpRequest::new("GET", "/v1/sys/seal-status").header("Cache-Control", "no-cache");
        let reply = self
            .exchange
            .exchange(call, &request)
            .map_err(|_| unavailable())?;
        if reply.status != 200 || reply.body.len() > 64 * 1024 {
            return Err(unavailable().into());
        }
        if !matches_cluster(&reply.body, &self.scope.cluster_id) {
            return Err(scope_mismatch().into());
        }
        Ok(())
    }
}

#[derive(serde::Serialize)]
struct Lookup<'a> {
    lease_id: &'a str,
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(borrow)]
    data: Lease<'a>,
}

#[derive(Deserialize)]
struct Lease<'a> {
    id: &'a str,
    issue_time: &'a str,
    expire_time: &'a str,
    renewable: bool,
    ttl: u64,
}

fn checked_proof(
    scope: &OpenBaoLeaseScope,
    lease: &Lease<'_>,
    now: Time,
) -> Result<OpenBaoLeaseProof, Problem> {
    let issued = epoch(lease.issue_time)?;
    let expires = epoch(lease.expire_time)?;
    let skew = u64::from(scope.maximum_clock_skew_seconds);
    let freshness = u64::from(scope.freshness_seconds.get());
    let server_now = expires.checked_sub(lease.ttl).ok_or_else(unavailable)?;
    let valid_until = expires
        .min(now.0.saturating_add(lease.ttl))
        .saturating_sub(skew);
    if lease.ttl == 0
        || issued > server_now
        || now.0.abs_diff(server_now) > skew + 1
        || now.0 >= valid_until
    {
        return Err(unavailable());
    }
    let expires = Time(valid_until);
    let fresh_until = expires.min(Time(now.0.saturating_add(freshness)));
    let proof = Digest::of(
        "estate.openbao-lease",
        &(
            &scope.cluster_id,
            &scope.credential,
            issued,
            now,
            expires,
            fresh_until,
            lease.renewable,
        ),
    )
    .map_err(|_| unavailable())?;
    Ok(OpenBaoLeaseProof {
        credential: scope.credential.clone(),
        observed: now,
        fresh_until,
        expires,
        renewable: lease.renewable,
        proof,
    })
}

fn epoch(timestamp: &str) -> Result<u64, Problem> {
    let value = OffsetDateTime::parse(timestamp, &Rfc3339).map_err(|_| unavailable())?;
    u64::try_from(value.unix_timestamp()).map_err(|_| unavailable())
}

fn scope_mismatch() -> Problem {
    Problem::new(
        Class::Denied,
        "bigip.ownership.other",
        "the OpenBao lease is outside the reviewed cluster or credential version",
    )
}

fn unavailable() -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.transport.failed",
        "OpenBao did not establish current lease metadata and clock agreement",
    )
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use serde_json::{Value, json};

    use super::*;
    use crate::transport::HttpReply;

    const CLUSTER: &str = "aa000000-0000-0000-0000-000000000001";
    const OTHER_CLUSTER: &str = "bb000000-0000-0000-0000-000000000002";
    const LEASE: &str = "dynamic/issue/test/opaque-lease-id";
    const TOKEN: &str = "opaque-lookup-token";

    struct Exchange(Mutex<VecDeque<(&'static str, &'static str, Value)>>);

    impl HttpExchange for Exchange {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let (method, path, body) = self.0.lock().unwrap().pop_front().unwrap();
            assert_eq!(request.method, method);
            assert_eq!(request.path, path);
            if method == "POST" {
                assert_eq!(request.header_value("X-Vault-Token"), Some(TOKEN));
                assert_eq!(
                    serde_json::from_slice::<Value>(&request.body).unwrap(),
                    json!({"lease_id":LEASE})
                );
            } else {
                assert!(request.header_value("X-Vault-Token").is_none());
            }
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: serde_json::to_vec(&body).unwrap(),
            })
        }

        fn protects_secrets(&self) -> bool {
            true
        }
    }

    fn scope() -> OpenBaoLeaseScope {
        OpenBaoLeaseScope {
            cluster_id: CLUSTER.into(),
            credential: SecretToken::at("estate-vault", "service-credential")
                .unwrap()
                .with_version("issued-1")
                .unwrap(),
            freshness_seconds: NonZeroU32::new(30).unwrap(),
            maximum_clock_skew_seconds: 2,
        }
    }

    fn identity(cluster: &str) -> (&'static str, &'static str, Value) {
        (
            "GET",
            "/v1/sys/seal-status",
            json!({"initialized":true,"sealed":false,"cluster_id":cluster}),
        )
    }

    fn metadata(id: &str, ttl: u64) -> (&'static str, &'static str, Value) {
        (
            "POST",
            "/v1/sys/leases/lookup",
            json!({"data":{"id":id,"issue_time":"1970-01-01T00:01:00Z",
            "expire_time":"1970-01-01T00:03:00.25Z","renewable":true,"ttl":ttl}}),
        )
    }

    fn reader(exchange: Arc<Exchange>) -> OpenBaoLease {
        OpenBaoLease::new(
            exchange,
            scope(),
            SecretValue::from(LEASE.to_owned()),
            SecretValue::from(TOKEN.to_owned()),
        )
        .unwrap()
    }

    #[test]
    fn protected_lookup_proves_only_the_exact_live_credential_and_bounded_time() {
        let exchanges = Arc::new(Exchange(Mutex::new(
            [identity(CLUSTER), metadata(LEASE, 60), identity(CLUSTER)].into(),
        )));
        let scoped = scope();
        let wrong_version = scoped.credential.clone().with_version("issued-2").unwrap();
        let reader = reader(exchanges.clone());
        let call = Call::new();
        assert!(reader.inspect(&call, &wrong_version, Time(120)).is_err());
        assert_eq!(exchanges.0.lock().unwrap().len(), 3);
        let proof = reader
            .inspect(&call, &scoped.credential, Time(120))
            .unwrap();
        assert!(proof.renewable && proof.covers(&scoped.credential, Time(120), Time(129)));
        assert_eq!(proof.expires, Time(178));
        assert!(!proof.covers(&scoped.credential, Time(120), Time(150)));
        assert!(!proof.covers(&wrong_version, Time(120), Time(129)));
        assert!(exchanges.0.lock().unwrap().is_empty());
        assert!(!format!("{reader:?} {proof:?}").contains(LEASE));
        assert!(!format!("{reader:?} {proof:?}").contains(TOKEN));
    }

    #[test]
    fn mismatched_lease_expiry_clock_and_cluster_cannot_produce_a_receipt() {
        let credential = scope().credential;
        let call = Call::new();
        for (lease, ttl, now) in [("foreign", 60, 120), (LEASE, 0, 120), (LEASE, 60, 100)] {
            let source = Arc::new(Exchange(Mutex::new(
                [identity(CLUSTER), metadata(lease, ttl)].into(),
            )));
            assert!(
                reader(source.clone())
                    .inspect(&call, &credential, Time(now))
                    .is_err()
            );
            assert!(source.0.lock().unwrap().is_empty());
        }
        let source = Arc::new(Exchange(Mutex::new(
            [
                identity(CLUSTER),
                metadata(LEASE, 60),
                identity(OTHER_CLUSTER),
            ]
            .into(),
        )));
        assert!(
            reader(source.clone())
                .inspect(&call, &credential, Time(120))
                .is_err()
        );
        assert!(source.0.lock().unwrap().is_empty());
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Protected reads of explicitly versioned `OpenBao` KV v2 secrets.

use std::{fmt, num::NonZeroU32, sync::Arc, time::Duration};

use bigip_call::secret::{SecretLookup, SecretToken};
use bigip_secrets::{
    ResolverError, SecretResolver, SecretValue,
    zeroize::{Zeroize, Zeroizing},
};
use serde::{
    Deserialize,
    de::{self, DeserializeSeed},
};
use serde_json::value::RawValue;

mod lease;

pub use lease::{OpenBaoLease, OpenBaoLeaseProof, OpenBaoLeaseScope};

use super::valid_bearer;
use crate::{
    Call,
    transport::{HttpExchange, HttpRequest},
};

/// A grant for one version and field within one `OpenBao` KV v2 mount.
#[derive(Clone, Debug)]
pub struct OpenBaoScope {
    pub source: String,
    pub mount: String,
    pub path: String,
    pub field: String,
    pub version: NonZeroU32,
    pub timeout_seconds: NonZeroU32,
}

impl OpenBaoScope {
    /// The opaque credential reference used in a transaction.
    ///
    /// # Errors
    /// The source or location cannot be represented as a secret token.
    pub fn token(&self) -> Result<SecretToken, bigip_call::secret::FormatError> {
        SecretToken::at(&self.source, self.location())?.with_version(self.version.to_string())
    }

    fn location(&self) -> String {
        format!("{}/{}#{}", self.mount, self.path, self.field)
    }
}

/// Resolves one pinned text credential over an authenticated management route.
/// Each lookup reads that version once. Workloads retain the token reference.
pub struct OpenBaoKv {
    exchange: Arc<dyn HttpExchange>,
    scope: OpenBaoScope,
    token: SecretValue,
}

impl fmt::Debug for OpenBaoKv {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("OpenBaoKv").finish_non_exhaustive()
    }
}

impl OpenBaoKv {
    /// Bind one configured credential location to an authenticated `OpenBao`
    /// exchange. The exchange keeps the origin fixed for the duration of a read.
    ///
    /// # Errors
    /// The route cannot protect credentials or the grant is invalid.
    pub fn new(
        exchange: Arc<dyn HttpExchange>,
        scope: OpenBaoScope,
        token: SecretValue,
    ) -> Result<Self, ResolverError> {
        if !exchange.protects_secrets()
            || !scope.mount.split('/').all(segment)
            || !scope.path.split('/').all(segment)
            || !segment(&scope.field)
            || token
                .reveal_text()
                .map_or(true, |value| !valid_bearer(value))
        {
            return Err("the OpenBao KV v2 scope or protected route is invalid".into());
        }
        scope.token()?;
        Ok(Self {
            exchange,
            scope,
            token,
        })
    }
}

impl SecretResolver for OpenBaoKv {
    fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
        if lookup.source != self.scope.source {
            return Ok(None);
        }
        if lookup.location != self.scope.location()
            || lookup.version.as_deref() != Some(self.scope.version.to_string().as_str())
            || (!lookup.kind.is_empty() && lookup.kind != "openbao-kv-v2")
        {
            return Err("the OpenBao secret request is outside its versioned scope".into());
        }

        let call = Call::within(Duration::from_secs(u64::from(
            self.scope.timeout_seconds.get(),
        )));
        let mut request = HttpRequest::new(
            "GET",
            format!(
                "/v1/{}/data/{}?version={}",
                self.scope.mount, self.scope.path, self.scope.version
            ),
        )
        .header("X-Vault-Token", self.token.reveal_text()?)
        .header("Accept", "application/json")
        .header("Cache-Control", "no-cache");
        let response = self.exchange.exchange(&call, &request);
        request.headers[0].1.zeroize();
        let response = response.map_err(|_| "the protected OpenBao request failed")?;
        let body = Zeroizing::new(response.body);
        if response.status != 200 {
            return Err("OpenBao did not authorize and return the pinned secret version".into());
        }
        let response: Envelope<'_> = serde_json::from_slice(&body)
            .map_err(|_| "OpenBao returned an invalid KV v2 response")?;
        let metadata = response.data.metadata;
        if metadata.version != self.scope.version.get()
            || metadata.destroyed
            || !metadata.deletion_time.is_empty()
            || !response.lease_id.is_empty()
            || response.lease_duration != 0
            || response.renewable
        {
            return Err("OpenBao did not establish the live static secret version".into());
        }
        let mut fields = serde_json::Deserializer::from_str(response.data.data.get());
        let field = Field(&self.scope.field)
            .deserialize(&mut fields)
            .map_err(|_| "OpenBao returned ambiguous KV v2 fields")?
            .ok_or("OpenBao omitted the scoped secret field")?;
        let secret: String = serde_json::from_str(field.get())
            .map_err(|_| "the scoped OpenBao secret field is not text")?;
        Ok(Some(SecretValue::from(secret)))
    }
}

pub(super) fn segment(text: &str) -> bool {
    !text.is_empty()
        && !matches!(text, "." | "..")
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

#[derive(Deserialize)]
struct Cluster {
    initialized: bool,
    sealed: bool,
    #[serde(rename = "cluster_id")]
    id: String,
}

pub(super) fn matches_cluster(body: &[u8], expected: &str) -> bool {
    serde_json::from_slice::<Cluster>(body)
        .is_ok_and(|cluster| cluster.initialized && !cluster.sealed && cluster.id == expected)
}

pub(super) fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
            }
        })
}

#[derive(Deserialize)]
struct Envelope<'a> {
    lease_id: &'a str,
    lease_duration: u64,
    renewable: bool,
    #[serde(borrow)]
    data: Version<'a>,
}

#[derive(Deserialize)]
struct Version<'a> {
    #[serde(borrow)]
    data: &'a RawValue,
    #[serde(borrow)]
    metadata: Metadata<'a>,
}

#[derive(Deserialize)]
struct Metadata<'a> {
    version: u32,
    deletion_time: &'a str,
    destroyed: bool,
}

struct Field<'a>(&'a str);

impl<'de> DeserializeSeed<'de> for Field<'_> {
    type Value = Option<&'de RawValue>;

    fn deserialize<D: serde::Deserializer<'de>>(self, source: D) -> Result<Self::Value, D::Error> {
        source.deserialize_map(self)
    }
}

impl<'de> de::Visitor<'de> for Field<'_> {
    type Value = Option<&'de RawValue>;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a map of OpenBao secret fields")
    }

    fn visit_map<A: de::MapAccess<'de>>(self, mut source: A) -> Result<Self::Value, A::Error> {
        let mut field = None;
        while let Some((key, value)) = source.next_entry::<String, &RawValue>()? {
            if key == self.0 && field.replace(value).is_some() {
                return Err(de::Error::custom("a scoped secret field occurs twice"));
            }
        }
        Ok(field)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use super::*;
    use crate::{Problem, transport::HttpReply};

    struct Vault(Mutex<VecDeque<HttpReply>>);

    impl HttpExchange for Vault {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, "/v1/shop/data/dns/challenge?version=3");
            assert_eq!(request.header_value("X-Vault-Token"), Some("fixture-token"));
            assert!(!format!("{request:?}").contains("fixture-token"));
            Ok(self.0.lock().unwrap().pop_front().unwrap())
        }

        fn protects_secrets(&self) -> bool {
            true
        }
    }

    fn scope() -> OpenBaoScope {
        OpenBaoScope {
            source: "shop-bao".into(),
            mount: "shop".into(),
            path: "dns/challenge".into(),
            field: "password".into(),
            version: NonZeroU32::new(3).unwrap(),
            timeout_seconds: NonZeroU32::new(5).unwrap(),
        }
    }

    fn response(version: u32, deleted: &str, lease: &str, fields: &str) -> HttpReply {
        HttpReply {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"{{"lease_id":"{lease}","lease_duration":0,"renewable":false,"data":{{"metadata":{{"version":{version},"deletion_time":"{deleted}","destroyed":false}},"data":{fields}}}}}"#
            ).into_bytes(),
        }
    }

    #[test]
    fn openbao_reads_only_the_requested_static_version_and_redacts_values() {
        const FIELD: &str = r#"{"password":"fixture-password","unrelated":{"a":3}}"#;
        let scope = scope();
        let vault = Arc::new(Vault(Mutex::new(VecDeque::from([
            response(3, "", "", FIELD),
            response(4, "", "", FIELD),
            response(3, "2027-01-01T22:00:00Z", "", FIELD),
            response(3, "", "unexpected-lease", FIELD),
            response(
                3,
                "",
                "",
                r#"{"password":"first","password":"fixture-password"}"#,
            ),
        ]))));
        let lookup = SecretLookup::from(&scope.token().unwrap());
        let resolver =
            OpenBaoKv::new(vault.clone(), scope, "fixture-token".to_owned().into()).unwrap();
        let mut foreign = lookup.clone();
        foreign.source = "other".into();
        assert!(resolver.resolve(&foreign).unwrap().is_none());
        let mut unversioned = lookup.clone();
        unversioned.version = None;
        assert!(resolver.resolve(&unversioned).is_err());
        assert_eq!(vault.0.lock().unwrap().len(), 5);
        let secret = resolver.resolve(&lookup).unwrap().unwrap();
        assert_eq!(secret.reveal(), b"fixture-password");
        assert_eq!(format!("{secret:?}"), "SecretValue(hidden)");
        for _ in 0..4 {
            let error = resolver.resolve(&lookup).unwrap_err();
            assert!(!error.to_string().contains("fixture-password"));
            assert!(!error.to_string().contains("fixture-token"));
        }
    }
}

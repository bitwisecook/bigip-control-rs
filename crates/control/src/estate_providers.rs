// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Stock transports for scoped estate observations.

use std::{fmt, num::NonZeroU16};

mod acme;
mod aws_query;
mod certificate;
mod cloud_map;
mod consul;
mod dns;
mod docker;
mod ec2;
mod netbox;
mod ntp;
mod openbao;
mod pki;
mod rfc2136;
mod target_group;
pub use acme::{
    AcmeCertificate, AcmeClient, AcmeDirectory, AcmeDnsChallenge, AcmeDnsRoute, AcmeObservation,
    AcmeOrderReceipt, AcmeRequest, AcmeStart, AcmeSubmission,
};
pub use certificate::{
    CertificateRequestEvidence, CertificateValidationError, CompleteCrl, ImportedCertificate,
    IssuerTrust, certificate_public_key, validate_complete_crl, validate_imported_certificate,
};
pub use cloud_map::{CloudMapHttp, CloudMapScope};
pub use consul::{ConsulHttp, ConsulScope};
pub use dns::{DnsHttp, DnsScope};
pub use docker::{DockerHttp, DockerScope};
pub use ec2::{Ec2Http, Ec2Scope};
pub use netbox::{NetBoxHttp, NetBoxScope};
pub use ntp::{NtpEvidence, NtpScope, read_ntp};
pub use openbao::{OpenBaoKv, OpenBaoLease, OpenBaoLeaseProof, OpenBaoLeaseScope, OpenBaoScope};
pub use pki::{
    OpenBaoIssue, OpenBaoIssued, OpenBaoPki, OpenBaoPkiScope, OpenBaoPkiSigner, OpenBaoSignRequest,
    OpenBaoSigningAudit,
};
pub use rfc2136::{Rfc2136Scope, Rfc2136Tcp};
pub use target_group::{TargetGroupHttp, TargetGroupScope};

use bigip_driver_rest::encode;
use bigip_orchestrator::estate::{
    endpoints::{
        SourceError, Visibility,
        kubernetes::{Client, Observation, Request},
    },
    inventory::Time,
};
use serde_json::Value;

use crate::{
    Call, Class,
    secret::SecretValue,
    transport::{HttpExchange, HttpReply, HttpRequest},
};

/// The immutable route and read grant for one Kubernetes namespace.
#[derive(Clone, Debug)]
pub struct KubernetesScope {
    pub cluster: String,
    pub namespace: String,
    pub visibility: Visibility,
    pub page_size: NonZeroU16,
    pub valid_until: Time,
}

/// Kubernetes core/v1 Services and discovery/v1 `EndpointSlices` over one
/// authenticated and bounded HTTP exchange. A worker supplies a short-lived
/// bearer token scoped to the namespace and wires this client into
/// [`EndpointSlices`](bigip_orchestrator::estate::endpoints::kubernetes::EndpointSlices).
/// No transfer is started until the reader asks for a page.
pub struct KubernetesHttp<'a> {
    call: &'a Call,
    exchange: &'a dyn HttpExchange,
    scope: KubernetesScope,
    bearer: SecretValue,
}

impl fmt::Debug for KubernetesHttp<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("KubernetesHttp")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<'a> KubernetesHttp<'a> {
    /// Associate a pinned route and short-lived token with one namespace.
    ///
    /// # Errors
    /// The configured transport cannot protect authentication or the route
    /// lacks a namespace or a valid bearer token.
    pub fn new(
        call: &'a Call,
        exchange: &'a dyn HttpExchange,
        scope: KubernetesScope,
        bearer: SecretValue,
    ) -> Result<Self, SourceError> {
        if !exchange.protects_secrets()
            || scope.cluster.is_empty()
            || !label(&scope.namespace)
            || bearer
                .reveal_text()
                .map_or(true, |value| !valid_bearer(value))
        {
            return Err(SourceError::Denied);
        }
        Ok(Self {
            call,
            exchange,
            scope,
            bearer,
        })
    }

    fn get(&self, path: String) -> Result<Value, SourceError> {
        let token = self.bearer.reveal_text().map_err(|_| SourceError::Denied)?;
        let request = HttpRequest::new("GET", path)
            .header("Accept", "application/json")
            .header("Authorization", format!("Bearer {token}"));
        let reply = read_http(self.call, self.exchange, &request)?;
        serde_json::from_slice(&reply.body).map_err(|_| SourceError::Unsupported)
    }
}

impl Client for KubernetesHttp<'_> {
    fn page(&mut self, request: &Request<'_>) -> Result<Observation, SourceError> {
        if request.cluster != self.scope.cluster
            || request.namespace != self.scope.namespace
            || !label(request.service)
            || request.service_uid.is_empty()
        {
            return Err(SourceError::Denied);
        }
        let namespace = request.namespace;
        let service = self.get(format!(
            "/api/v1/namespaces/{namespace}/services/{}",
            request.service
        ))?;
        if service["metadata"]["uid"].as_str() != Some(request.service_uid)
            || service["metadata"]["namespace"].as_str() != Some(namespace)
            || service["metadata"]["name"].as_str() != Some(request.service)
        {
            return Err(SourceError::Denied);
        }
        let label_selector = encode(&format!("kubernetes.io/service-name={}", request.service));
        let limit = self.scope.page_size;
        let mut path = format!(
            "/apis/discovery.k8s.io/v1/namespaces/{namespace}/endpointslices?labelSelector={label_selector}&limit={limit}"
        );
        if let Some(token) = request.next {
            path.push_str("&continue=");
            path.push_str(&encode(token));
        }
        Ok(Observation {
            service,
            slices: self.get(path)?,
            visibility: self.scope.visibility,
            valid_until: self.scope.valid_until,
        })
    }
}

fn read_http(
    call: &Call,
    exchange: &dyn HttpExchange,
    request: &HttpRequest,
) -> Result<HttpReply, SourceError> {
    call.check().map_err(|_| SourceError::Unavailable)?;
    let reply = exchange.exchange(call, request).map_err(|error| {
        if error.class == Class::Denied {
            SourceError::Denied
        } else {
            SourceError::Unavailable
        }
    })?;
    match reply.status {
        200 => Ok(reply),
        401 | 403 => Err(SourceError::Denied),
        404 | 410 | 429 | 500..=599 => Err(SourceError::Unavailable),
        _ => Err(SourceError::Unsupported),
    }
}

fn label(value: &str) -> bool {
    let bytes = value.as_bytes();
    let alphanumeric = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    value.len() <= 63
        && bytes.first().is_some_and(alphanumeric)
        && bytes.last().is_some_and(alphanumeric)
        && bytes.iter().all(|b| alphanumeric(b) || *b == b'-')
}

fn valid_bearer(value: &str) -> bool {
    let payload = value.trim_end_matches('=');
    !payload.is_empty()
        && payload
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._~+/".contains(&byte))
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use serde_json::json;

    use super::*;
    use crate::Problem;

    struct Api {
        protected: bool,
        replies: Mutex<VecDeque<(String, HttpReply)>>,
    }

    impl HttpExchange for Api {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let (path, reply) = self.replies.lock().unwrap().pop_front().unwrap();
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, path);
            assert_eq!(
                request.header_value("Authorization"),
                Some("Bearer fake-worker-token")
            );
            assert!(!format!("{request:?}").contains("fake-worker-token"));
            Ok(reply)
        }

        fn protects_secrets(&self) -> bool {
            self.protected
        }
    }

    fn scope() -> KubernetesScope {
        KubernetesScope {
            cluster: "east-cluster".into(),
            namespace: "store".into(),
            visibility: Visibility::Complete,
            page_size: NonZeroU16::new(25).unwrap(),
            valid_until: Time(60),
        }
    }

    #[test]
    fn kubernetes_exchange_bounds_origin_and_encodes_continuation() {
        let service = json!({"metadata": {"namespace": "store", "name": "shop", "uid": "shop-v1"}});
        let api = Api {
            protected: true,
            replies: Mutex::new([
                ("/api/v1/namespaces/store/services/shop".into(), HttpReply {
                    status: 200,
                    headers: vec![],
                    body: service.to_string().into_bytes(),
                }),
                ("/apis/discovery.k8s.io/v1/namespaces/store/endpointslices?labelSelector=kubernetes.io%2Fservice-name%3Dshop&limit=25&continue=a%26b%3Dc%2F%2F".into(), HttpReply {
                    status: 410,
                    headers: vec![],
                    body: b"{}".to_vec(),
                }),
            ].into()),
        };
        let call = Call::new();
        let mut reader =
            KubernetesHttp::new(&call, &api, scope(), "fake-worker-token".to_owned().into())
                .unwrap();
        let request = Request {
            cluster: "east-cluster",
            namespace: "store",
            service: "shop",
            service_uid: "shop-v1",
            next: Some("a&b=c//"),
        };
        assert!(matches!(
            reader.page(&Request {
                namespace: "other",
                ..request
            }),
            Err(SourceError::Denied)
        ));
        assert!(matches!(
            reader.page(&request),
            Err(SourceError::Unavailable)
        ));
        assert!(api.replies.lock().unwrap().is_empty());
        assert!(matches!(
            KubernetesHttp::new(
                &call,
                &Api {
                    protected: false,
                    replies: Mutex::default()
                },
                scope(),
                "fake-worker-token".to_owned().into(),
            ),
            Err(SourceError::Denied)
        ));
    }
}

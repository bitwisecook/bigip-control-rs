// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Consul v1 Health API over the selected protected HTTP route.

use std::fmt;

use bigip_orchestrator::estate::{
    endpoints::{
        SourceError, Visibility,
        consul::{Client, Observation, Request},
    },
    inventory::Time,
};

use super::{read_http, valid_bearer};
use crate::{
    Call,
    secret::SecretValue,
    transport::{HttpExchange, HttpRequest},
};

/// The exact authorised Consul deployment and service in its default namespace
/// and partition. Any access filtering attested by the API narrows coverage.
#[derive(Clone, Debug)]
pub struct ConsulScope {
    pub instance: String,
    pub datacentre: String,
    pub service: String,
    pub valid_until: Time,
}

/// Read-only Consul v1 Health API client. Calls are bounded by the transport
/// and the endpoint reader. It issues an unfiltered consistent service read.
pub struct ConsulHttp<'a> {
    call: &'a Call,
    exchange: &'a dyn HttpExchange,
    scope: ConsulScope,
    token: SecretValue,
}

impl fmt::Debug for ConsulHttp<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ConsulHttp")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<'a> ConsulHttp<'a> {
    /// Associate a protected Consul HTTP route with its read grant and token.
    ///
    /// # Errors
    /// Invalid native path scope or unprotected credentials.
    pub fn new(
        call: &'a Call,
        exchange: &'a dyn HttpExchange,
        scope: ConsulScope,
        token: SecretValue,
    ) -> Result<Self, SourceError> {
        if !exchange.protects_secrets()
            || scope.instance.is_empty()
            || !part(&scope.datacentre)
            || !part(&scope.service)
            || token
                .reveal_text()
                .map_or(true, |value| !valid_bearer(value))
        {
            return Err(SourceError::Denied);
        }
        Ok(Self {
            call,
            exchange,
            scope,
            token,
        })
    }
}

impl Client for ConsulHttp<'_> {
    fn observe(&mut self, request: &Request<'_>) -> Result<Observation, SourceError> {
        if request.instance != self.scope.instance
            || request.datacentre != self.scope.datacentre
            || request.service != self.scope.service
        {
            return Err(SourceError::Denied);
        }
        let http = HttpRequest::new(
            "GET",
            format!(
                "/v1/health/service/{}?dc={}&consistent",
                request.service, request.datacentre,
            ),
        )
        .header("Accept", "application/json")
        .header(
            "X-Consul-Token",
            self.token.reveal_text().map_err(|_| SourceError::Denied)?,
        );
        let reply = read_http(self.call, self.exchange, &http)?;
        let mut indexes = reply
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("X-Consul-Index"));
        let index = indexes
            .next()
            .and_then(|(_, index)| index.parse::<u64>().ok())
            .filter(|&value| value != 0)
            .ok_or(SourceError::Unsupported)?;
        if indexes.next().is_some() {
            return Err(SourceError::Unsupported);
        }
        let visibility = if reply.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("X-Consul-Results-Filtered-By-ACLs")
                && !value.eq_ignore_ascii_case("false")
        }) {
            Visibility::Filtered
        } else {
            Visibility::Complete
        };
        Ok(Observation {
            members: serde_json::from_slice(&reply.body).map_err(|_| SourceError::Unsupported)?,
            index,
            visibility,
            valid_until: self.scope.valid_until,
        })
    }
}

fn part(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::{Problem, transport::HttpReply};

    struct Api(AtomicUsize);

    impl HttpExchange for Api {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            self.0.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, "/v1/health/service/shop?dc=east&consistent");
            assert_eq!(
                request.header_value("X-Consul-Token"),
                Some("fixture-token")
            );
            Ok(HttpReply {
                status: 200,
                headers: vec![
                    ("X-Consul-Index".into(), "934".into()),
                    ("X-Consul-Results-Filtered-By-ACLs".into(), "true".into()),
                ],
                body: b"[]".to_vec(),
            })
        }
        fn protects_secrets(&self) -> bool {
            true
        }
    }

    #[test]
    fn consul_transport_preserves_filtered_coverage_for_an_empty_result() {
        let api = Api(AtomicUsize::new(0));
        let call = Call::new();
        let mut reader = ConsulHttp::new(
            &call,
            &api,
            ConsulScope {
                instance: "estate-consul".into(),
                datacentre: "east".into(),
                service: "shop".into(),
                valid_until: Time(60),
            },
            "fixture-token".to_owned().into(),
        )
        .unwrap();
        assert!(matches!(
            reader.observe(&Request {
                instance: "estate-consul",
                datacentre: "west",
                service: "shop",
            }),
            Err(SourceError::Denied)
        ));
        assert_eq!(api.0.load(Ordering::SeqCst), 0);
        let reply = reader
            .observe(&Request {
                instance: "estate-consul",
                datacentre: "east",
                service: "shop",
            })
            .unwrap();
        assert_eq!(api.0.load(Ordering::SeqCst), 1);
        assert_eq!(reply.index, 934);
        assert_eq!(reply.visibility, Visibility::Filtered);
        assert_eq!(reply.members, serde_json::json!([]));
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Docker Engine v1.45 network inspection over a protected route.

use std::fmt;

use bigip_orchestrator::estate::{
    endpoints::{
        SourceError, Visibility,
        docker::{Client, Observation, Request, full_id},
    },
    inventory::Time,
};

use super::read_http;
use crate::{
    Call,
    transport::{HttpExchange, HttpRequest},
};

/// A grant for one pinned engine and one full native network ID.
#[derive(Clone, Debug)]
pub struct DockerScope {
    pub engine: String,
    pub network: String,
    pub visibility: Visibility,
    pub valid_until: Time,
}

/// A read-only Docker API client. The exchange authenticates the engine and
/// supplies any client authentication required by that route.
pub struct DockerHttp<'a> {
    call: &'a Call,
    exchange: &'a dyn HttpExchange,
    scope: DockerScope,
}

impl fmt::Debug for DockerHttp<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("DockerHttp")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<'a> DockerHttp<'a> {
    /// Bounds network inspection to a protected engine and the exact native
    /// ID specified in its grant.
    ///
    /// # Errors
    /// The exchange is unprotected or the scope is incomplete.
    pub fn new(
        call: &'a Call,
        exchange: &'a dyn HttpExchange,
        scope: DockerScope,
    ) -> Result<Self, SourceError> {
        if !exchange.protects_secrets() || scope.engine.is_empty() || !full_id(&scope.network) {
            return Err(SourceError::Denied);
        }
        Ok(Self {
            call,
            exchange,
            scope,
        })
    }
}

impl Client for DockerHttp<'_> {
    fn inspect(&mut self, request: &Request<'_>) -> Result<Observation, SourceError> {
        if request.engine != self.scope.engine || request.network != self.scope.network {
            return Err(SourceError::Denied);
        }
        let http = HttpRequest::new("GET", format!("/v1.45/networks/{}", request.network))
            .header("Accept", "application/json")
            .header("Cache-Control", "no-cache");
        let reply = read_http(self.call, self.exchange, &http)?;
        if reply.status != 200 {
            return Err(SourceError::Unsupported);
        }
        Ok(Observation {
            inspection: reply.body,
            visibility: self.scope.visibility,
            valid_until: self.scope.valid_until,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::{Problem, transport::HttpReply};

    struct Engine(AtomicUsize, bool);

    impl HttpExchange for Engine {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            self.0.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, format!("/v1.45/networks/{}", "a".repeat(64)));
            assert_eq!(request.header_value("Cache-Control"), Some("no-cache"));
            Ok(HttpReply {
                status: 200,
                headers: Vec::new(),
                body: b"{}".to_vec(),
            })
        }

        fn protects_secrets(&self) -> bool {
            self.1
        }
    }

    #[test]
    fn docker_http_reads_only_its_exact_network_on_a_protected_engine() {
        let call = Call::new();
        let engine = Engine(AtomicUsize::new(0), true);
        let scope = DockerScope {
            engine: "engine-a".into(),
            network: "a".repeat(64),
            visibility: Visibility::Filtered,
            valid_until: Time(60),
        };
        assert!(matches!(
            DockerHttp::new(&call, &Engine(AtomicUsize::new(0), false), scope.clone()),
            Err(SourceError::Denied)
        ));
        let mut reader = DockerHttp::new(&call, &engine, scope.clone()).unwrap();
        assert!(matches!(
            reader.inspect(&Request {
                engine: "engine-b",
                network: &scope.network
            }),
            Err(SourceError::Denied)
        ));
        assert!(matches!(
            reader.inspect(&Request {
                engine: &scope.engine,
                network: "a"
            }),
            Err(SourceError::Denied)
        ));
        assert_eq!(engine.0.load(Ordering::SeqCst), 0);
        let reply = reader
            .inspect(&Request {
                engine: &scope.engine,
                network: &scope.network,
            })
            .unwrap();
        assert_eq!(reply.visibility, Visibility::Filtered);
        assert_eq!(engine.0.load(Ordering::SeqCst), 1);
    }
}

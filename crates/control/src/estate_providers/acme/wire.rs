// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded, origin-pinned transport for an ACME worker invocation.

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};

use bytes::Bytes;
use http::{Method, Uri};
use http_body_util::{BodyExt as _, Full};
use instant_acme::{BodyWrapper, BytesResponse, Error, HttpClient};

use crate::{
    Call,
    transport::{HttpExchange, HttpRequest},
};

pub(super) struct Wire {
    pub call: Call,
    pub exchange: Arc<dyn HttpExchange>,
    pub directory: Uri,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    exchanges: usize,
    new_order: Option<Uri>,
    permit: Option<Uri>,
    sent: bool,
}

impl Wire {
    pub fn new(call: Call, exchange: Arc<dyn HttpExchange>, directory: Uri) -> Self {
        Self {
            call,
            exchange,
            directory,
            state: Mutex::default(),
        }
    }

    pub fn new_order(&self) -> Result<Uri, Error> {
        self.state
            .lock()
            .map_err(|_| invalid())?
            .new_order
            .clone()
            .ok_or_else(invalid)
    }

    pub fn arm(&self, endpoint: Uri) -> Result<(), Error> {
        if !allowed(&self.directory, &endpoint) {
            return Err(invalid());
        }
        let mut state = self.state.lock().map_err(|_| invalid())?;
        if state.permit.is_some() || state.sent {
            return Err(invalid());
        }
        state.permit = Some(endpoint);
        Ok(())
    }

    async fn request(
        &self,
        outgoing: http::Request<BodyWrapper<Bytes>>,
    ) -> Result<BytesResponse, Error> {
        let (parts, body) = outgoing.into_parts();
        if !allowed(&self.directory, &parts.uri)
            || self.exchange.page_path(&parts.uri.to_string()).as_deref() != Some(parts.uri.path())
        {
            return Err(invalid());
        }
        let body = body.collect().await.map_err(|_| invalid())?.to_bytes();
        let mutation = match parts.method {
            Method::GET | Method::HEAD if body.is_empty() => false,
            Method::POST if body.len() <= 128 * 1024 => {
                let envelope: Jws<'_> = serde_json::from_slice(&body).map_err(|_| invalid())?;
                !envelope.payload.is_empty()
            }
            _ => return Err(invalid()),
        };
        self.take(&parts.uri, mutation)?;
        let mut request = HttpRequest::new(parts.method.as_str(), parts.uri.path());
        for (name, value) in &parts.headers {
            request = request.header(name.as_str(), value.to_str().map_err(|_| invalid())?);
        }
        request.body = body.to_vec();
        let reply = self
            .exchange
            .exchange(&self.call, &request)
            .map_err(|_| Error::from("the ACME exchange could not be established"))?;
        if reply.body.len() > 2 * 1024 * 1024 || (300..400).contains(&reply.status) {
            return Err(invalid());
        }
        if parts.method == Method::GET && parts.uri == self.directory && reply.status == 200 {
            self.record_directory(&reply.body)?;
        }
        let mut response = http::Response::builder().status(reply.status);
        for (name, value) in reply.headers {
            response = response.header(name, value);
        }
        response
            .body(Full::new(Bytes::from(reply.body)))
            .map(BytesResponse::from)
            .map_err(|_| invalid())
    }

    fn take(&self, uri: &Uri, mutation: bool) -> Result<(), Error> {
        let mut state = self.state.lock().map_err(|_| invalid())?;
        if state.exchanges >= 100 || (mutation && state.permit.as_ref() != Some(uri)) {
            return Err(invalid());
        }
        state.exchanges += 1;
        if mutation {
            state.permit = None;
            state.sent = true;
        }
        Ok(())
    }

    fn record_directory(&self, body: &[u8]) -> Result<(), Error> {
        let document: Directory<'_> = serde_json::from_slice(body).map_err(|_| invalid())?;
        let new_order = document.new_order.parse().map_err(|_| invalid())?;
        if !allowed(&self.directory, &new_order) {
            return Err(invalid());
        }
        self.state.lock().map_err(|_| invalid())?.new_order = Some(new_order);
        Ok(())
    }
}

pub(super) struct SharedWire(pub Arc<Wire>);

impl HttpClient for SharedWire {
    fn request(
        &self,
        req: http::Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, Error>> + Send>> {
        let wire = Arc::clone(&self.0);
        Box::pin(async move { wire.request(req).await })
    }
}

#[derive(serde::Deserialize)]
struct Directory<'a> {
    #[serde(rename = "newOrder")]
    new_order: &'a str,
}

#[derive(serde::Deserialize)]
struct Jws<'a> {
    payload: &'a str,
}

pub(super) fn allowed(directory: &Uri, endpoint: &Uri) -> bool {
    let path = endpoint.path();
    let directory_path = directory.path();
    let prefix = directory_path
        .rfind('/')
        .map_or("/", |last_slash| &directory_path[..=last_slash]);
    endpoint.scheme_str() == Some("https")
        && endpoint.authority().is_some_and(|authority| {
            Some(authority) == directory.authority() && !authority.as_str().contains('@')
        })
        && endpoint.query().is_none()
        && path.len() <= 2048
        && path.starts_with(prefix)
        && !path.contains("//")
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte))
        && !path.split('/').any(|segment| matches!(segment, "." | ".."))
}

fn invalid() -> Error {
    Error::from("the ACME request or response is outside the pinned exchange")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_stay_within_the_reviewed_tls_origin_and_directory() {
        let origin = "https://ca.example.test:8443/pki/acme/directory"
            .parse()
            .unwrap();
        let endpoint = "https://ca.example.test:8443/pki/acme/authorization/1"
            .parse()
            .unwrap();
        assert!(allowed(&origin, &endpoint));
        for escaped in [
            "https://ca.example.test:8443/pki/acme-sibling/new-order",
            "https://ca.example.test:8443/pki/acme/../other",
            "https://ca.example.test:8443/pki/acme/%2e%2e/other",
            "https://ca.example.test/pki/acme/new-order",
            "https://different.example.test:8443/pki/acme/new-order",
            "http://ca.example.test:8443/pki/acme/new-order",
        ] {
            assert!(!allowed(&origin, &escaped.parse().unwrap()), "{escaped}");
        }
    }
}

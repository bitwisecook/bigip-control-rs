// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Protected regional AWS Query requests and bounded XML envelopes.

use bigip_orchestrator::estate::endpoints::SourceError;
use quick_xml::events::Event;
use serde::de::DeserializeOwned;

use super::{encode, read_http};
use crate::{
    Call,
    transport::{HttpExchange, HttpRequest},
};

pub(super) struct Api<'a> {
    call: &'a Call,
    exchange: &'a dyn HttpExchange,
    host: String,
    version: &'static str,
    namespace: String,
}

impl<'a> Api<'a> {
    pub(super) fn new(
        call: &'a Call,
        exchange: &'a dyn HttpExchange,
        service: &'static str,
        region: &str,
        version: &'static str,
    ) -> Self {
        Self {
            call,
            exchange,
            host: format!("{service}.{region}.amazonaws.com"),
            version,
            namespace: format!("http://{service}.amazonaws.com/doc/{version}/"),
        }
    }

    pub(super) fn read<T: DeserializeOwned>(
        &self,
        action: &str,
        parameters: Vec<(String, String)>,
    ) -> Result<T, SourceError> {
        let mut request = HttpRequest::new("POST", "/")
            .header("Host", &self.host)
            .header(
                "Content-Type",
                "application/x-www-form-urlencoded; charset=utf-8",
            );
        let mut body = format!("Action={action}&Version={}", self.version);
        for (name, value) in parameters {
            body.push('&');
            body.push_str(&encode(&name));
            body.push('=');
            body.push_str(&encode(&value));
        }
        request.body = body.into_bytes();
        let reply = read_http(self.call, self.exchange, &request)?;
        response(action, &self.namespace, &reply.body)
    }
}

fn response<T: DeserializeOwned>(
    action: &str,
    namespace: &str,
    body: &[u8],
) -> Result<T, SourceError> {
    if body.len() > 2 * 1024 * 1024 {
        return Err(SourceError::Unsupported);
    }
    let expected = format!("{action}Response");
    let mut verified = false;
    let mut depth = 0_u8;
    let mut xml = quick_xml::Reader::from_reader(body);
    loop {
        match xml.read_event().map_err(|_| SourceError::Unsupported)? {
            Event::Start(node) => {
                if depth == 0 {
                    if verified
                        || node.name().as_ref() != expected.as_bytes()
                        || !node.attributes().any(|attr| {
                            attr.is_ok_and(|attr| {
                                attr.key.as_ref() == b"xmlns"
                                    && attr.value.as_ref() == namespace.as_bytes()
                            })
                        })
                    {
                        return Err(SourceError::Unsupported);
                    }
                    verified = true;
                }
                depth += 1;
                if depth > 64 {
                    return Err(SourceError::Unsupported);
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or(SourceError::Unsupported)?,
            Event::DocType(_) => return Err(SourceError::Unsupported),
            Event::Eof => break,
            _ => {}
        }
    }
    if !verified || depth != 0 {
        return Err(SourceError::Unsupported);
    }
    quick_xml::de::from_reader(body).map_err(|_| SourceError::Unsupported)
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::{
    Call, Class, Delivery, DeviceIdentity, Problem,
    stats::rest::{ConnectionLookup, lookup_connections_over},
    transport::{HttpReply, page_path},
};
use http::uri::Authority;
use js_sys::{Function, Promise};
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    member: String,
    version: String,
    build: String,
}

#[derive(Deserialize)]
struct Reply {
    status: u16,
    body: String,
    warning: Option<String>,
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.wasm.argument", message).delivered(Delivery::NotSent)
}

fn thrown(problem: Problem) -> JsValue {
    JsValue::from_str(&bigip_control::record::record(&problem.into()).to_string())
}

async fn read(send: &Function, path: &str) -> Result<HttpReply, Problem> {
    let dispatch = || {
        Problem::new(
            Class::Unavailable,
            "bigip.transport.failed",
            "the browser exchange failed",
        )
        .delivered(Delivery::MaybeDelivered)
    };
    let reply = send
        .call1(&JsValue::UNDEFINED, &JsValue::from_str(path))
        .map_err(|_| dispatch())?;
    let reply = JsFuture::from(Promise::resolve(&reply))
        .await
        .map_err(|_| dispatch())?;
    let parse = || {
        Problem::new(
            Class::Integrity,
            "bigip.rest.reply",
            "invalid browser response",
        )
        .delivered(Delivery::Answered)
    };
    let text = reply.as_string().ok_or_else(parse)?;
    if text.len() > bigip_control_protocol::MAX_REQUEST_BYTES {
        return Err(parse());
    }
    let reply: Reply = serde_json::from_str(&text).map_err(|_| parse())?;
    Ok(HttpReply {
        status: reply.status,
        headers: reply
            .warning
            .map(|value| ("X-F5-API-Status".into(), value))
            .into_iter()
            .collect(),
        body: reply.body.into_bytes(),
    })
}

/// Reads the scoped connection table from an asynchronous browser carrier.
/// `send` receives one origin-relative target at a time and returns a promise
/// for JSON with the status, raw body text and optional device warning.
/// # Errors
/// Invalid inputs, transport errors or unverified scope or identity.
#[wasm_bindgen(js_name = lookupConnections)]
pub async fn lookup_connections(
    authority: String,
    device: String,
    query: String,
    send: Function,
) -> Result<String, JsValue> {
    let authority = authority
        .parse::<Authority>()
        .ok()
        .filter(|authority| !authority.as_str().contains('@'))
        .ok_or_else(|| thrown(invalid("expected a management authority")))?;
    let Identity {
        member,
        version,
        build,
    } = serde_json::from_str(&device).map_err(|error| thrown(invalid(error.to_string())))?;
    let device = DeviceIdentity {
        member,
        version,
        build,
    };
    let query: ConnectionLookup =
        serde_json::from_str(&query).map_err(|error| thrown(invalid(error.to_string())))?;
    crate::use_browser_clock();
    let result = lookup_connections_over(
        &Call::new(),
        &device,
        query,
        |request| {
            let sender = &send;
            async move { read(sender, &request.path).await }
        },
        |link| page_path(link, Some(&authority)),
    )
    .await
    .map_err(thrown)?;
    serde_json::to_string(&result).map_err(|error| JsError::new(&error.to_string()).into())
}

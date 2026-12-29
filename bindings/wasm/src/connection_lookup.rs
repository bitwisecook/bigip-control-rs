// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::{
    Call, Class, Delivery, DeviceIdentity, Problem,
    stats::{
        persistence::PersistenceQuery,
        rest::{ConnectionLookup, lookup_connections_over, persistence_count_over},
    },
    transport::{HttpReply, HttpRequest, page_path},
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

async fn exchange(send: &Function, request: HttpRequest) -> Result<HttpReply, Problem> {
    let dispatch = || {
        Problem::new(
            Class::Unavailable,
            "bigip.transport.failed",
            "the browser exchange failed",
        )
        .delivered(Delivery::MaybeDelivered)
    };
    let path = JsValue::from_str(&request.path);
    let reply = if request.body.is_empty() {
        send.call1(&JsValue::UNDEFINED, &path)
    } else {
        let body =
            std::str::from_utf8(&request.body).map_err(|_| invalid("expected a JSON request"))?;
        send.call2(&JsValue::UNDEFINED, &path, &JsValue::from_str(body))
    }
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
    let device = identity(&device)?;
    let query: ConnectionLookup = decode(&query)?;
    crate::use_browser_clock();
    let result = lookup_connections_over(
        &Call::new(),
        &device,
        query,
        |request| {
            let sender = &send;
            exchange(sender, request)
        },
        |link| page_path(link, Some(&authority)),
    )
    .await
    .map_err(thrown)?;
    serde_json::to_string(&result).map_err(|error| JsError::new(&error.to_string()).into())
}

fn decode<T: serde::de::DeserializeOwned>(input: &str) -> Result<T, JsValue> {
    serde_json::from_str(input).map_err(|error| thrown(invalid(error.to_string())))
}

fn identity(device: &str) -> Result<DeviceIdentity, JsValue> {
    let Identity {
        member,
        version,
        build,
    } = decode(device)?;
    Ok(DeviceIdentity {
        member,
        version,
        build,
    })
}

/// Reads an appliance-projected persistence count over a protected browser exchange.
/// The callback receives a relative path and, only for the fixed utility request,
/// a JSON body. Unlike a general shell binding this operation accepts only a typed scope.
/// # Errors
/// Invalid inputs, transport errors or an unverified count, scope or identity.
#[wasm_bindgen(js_name = persistenceCount)]
pub async fn persistence_count(
    device: String,
    query: String,
    send: Function,
) -> Result<String, JsValue> {
    let device = identity(&device)?;
    let query: PersistenceQuery = decode(&query)?;
    crate::use_browser_clock();
    let result = persistence_count_over(&Call::new(), &device, query, |request| {
        exchange(&send, request)
    })
    .await
    .map_err(thrown)?;
    serde_json::to_string(&result).map_err(|error| JsError::new(&error.to_string()).into())
}

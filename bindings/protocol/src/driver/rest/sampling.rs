// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use crate::ReadError;
use bigip_control::{
    Call,
    profile::TimingSample,
    stats::rest::{ConnectionQuery, ConnectionSample, RestSamples, Rule},
};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    Failure,
    adaptor::{
        session::Session,
        source::{Source, rest_read_failure},
    },
    driver::pinned_rest::read_pinned,
};

const RESPONSE_LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimingInput {
    rule: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionInput {
    listener_port: u16,
}

pub(crate) fn timing(input: Value, source: impl Source) -> Result<Value, Failure> {
    let TimingInput { rule } = serde_json::from_value(input)?;
    let rule = rule.parse::<Rule>()?;
    let call = Call::new();
    let exchange = source.rest_exchange("rule timing", Some(RESPONSE_LIMIT))?;
    let samples = RestSamples::connect(&call, exchange).map_err(rest_read_failure)?;
    Ok(serde_json::to_value(
        samples
            .rule_timing(&call, &rule)
            .map_err(rest_read_failure)?,
    )?)
}

pub(crate) fn connections(input: Value, source: impl Source) -> Result<Value, Failure> {
    let ConnectionInput { listener_port } = serde_json::from_value(input)?;
    let call = Call::new();
    let exchange = source.rest_exchange("connection sampling", Some(RESPONSE_LIMIT))?;
    let samples = RestSamples::connect(&call, exchange).map_err(rest_read_failure)?;
    Ok(serde_json::to_value(
        samples
            .connections(&call, ConnectionQuery { listener_port })
            .map_err(rest_read_failure)?,
    )?)
}

/// Samples iRule timing on the original connection of a native binding.
/// # Errors
/// A path, transport, role, shape or identity error.
pub fn sample_rule_timing(session: &Session, rule: &str) -> Result<TimingSample, ReadError> {
    let name = rule;
    let rule = rule.parse()?;
    read_pinned(session, "rule timing", name, |wire, identity, call| {
        RestSamples::pinned(wire, identity.clone()).rule_timing(call, &rule)
    })
}

/// Samples the connections of a listener on the original native binding connection.
/// # Errors
/// A transport, role, shape or identity error.
pub fn sample_connections(
    session: &Session,
    listener_port: u16,
) -> Result<ConnectionSample, ReadError> {
    let subject = format!("connection table for port {listener_port}");
    read_pinned(
        session,
        "connection sampling",
        &subject,
        |wire, identity, call| {
            RestSamples::pinned(wire, identity.clone())
                .connections(call, ConnectionQuery { listener_port })
        },
    )
}

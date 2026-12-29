// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::time::SystemTime;

use crate::ReadError;
use bigip_control::{
    Call,
    profile::TimingSample,
    stats::{
        rest::{
            ConnectionLookup, ConnectionLookupSample, ConnectionQuery, ConnectionSample,
            RestSamples, Rule,
        },
        rrd,
    },
};
use bigip_transport::HttpExchange;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Failure,
    adaptor::{operations::rest_read_failure, session::Session},
    driver::pinned_rest::read_pinned,
};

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

pub(crate) fn timing(input: Value, transport: impl HttpExchange) -> Result<Value, Failure> {
    let TimingInput { rule } = serde_json::from_value(input)?;
    let rule = rule.parse::<Rule>()?;
    let call = Call::new();
    let samples = RestSamples::connect(&call, transport).map_err(rest_read_failure)?;
    Ok(serde_json::to_value(
        samples
            .rule_timing(&call, &rule)
            .map_err(rest_read_failure)?,
    )?)
}

pub(crate) fn connections(input: Value, transport: impl HttpExchange) -> Result<Value, Failure> {
    let ConnectionInput { listener_port } = serde_json::from_value(input)?;
    let call = Call::new();
    let samples = RestSamples::connect(&call, transport).map_err(rest_read_failure)?;
    Ok(serde_json::to_value(
        samples
            .connections(&call, ConnectionQuery { listener_port })
            .map_err(rest_read_failure)?,
    )?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RrdInput {
    dataset: rrd::Dataset,
    start: u64,
    end: u64,
    resolution: u32,
}

pub(crate) fn rrd_history(
    input: Value,
    transport: impl HttpExchange + 'static,
) -> Result<Value, Failure> {
    let RrdInput {
        dataset,
        start,
        end,
        resolution,
    } = serde_json::from_value(input)?;
    let query = rrd::Query::new(dataset, start, end, resolution)?;
    let sample = Session::over(transport)
        .and_then(|session| sample_rrd_history(&session, query))
        .map_err(|error| rest_read_failure(error.into()))?;
    let millis = sample
        .read_started_at
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis());
    Ok(json!({
        "device": sample.device,
        "read_started_at_ms": millis,
        "history": sample.history,
    }))
}

pub(crate) fn connection_lookup(
    input: Value,
    transport: impl HttpExchange,
) -> Result<Value, Failure> {
    let query: ConnectionLookup = serde_json::from_value(input)?;
    query.validate()?;
    let call = Call::new();
    let samples = RestSamples::connect(&call, transport).map_err(rest_read_failure)?;
    Ok(serde_json::to_value(
        samples
            .lookup_connections(&call, query)
            .map_err(rest_read_failure)?,
    )?)
}

/// Looks up a bounded two-leg connection table on an existing native session.
/// # Errors
/// Invalid input or a transport, role, shape or identity error.
pub fn lookup_connections(
    session: &Session,
    query: ConnectionLookup,
) -> Result<ConnectionLookupSample, ReadError> {
    query.validate()?;
    read_pinned(
        session,
        "connection lookup",
        "filtered connection table",
        |wire, identity, call| {
            RestSamples::pinned(wire, identity.clone()).lookup_connections(call, query)
        },
    )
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

/// Reads one RRD window on the original connection of a native binding.
/// # Errors
/// A transport, permission, shape or identity error.
pub fn sample_rrd_history(session: &Session, query: rrd::Query) -> Result<rrd::Sample, ReadError> {
    read_pinned(
        session,
        "RRD history",
        "RRD history",
        |wire, identity, call| RestSamples::pinned(wire, identity.clone()).rrd_history(call, query),
    )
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

#[cfg(test)]
mod tests {
    use bigip_control::Problem;
    use bigip_transport::{HttpReply, HttpRequest};
    use serde_json::json;

    use super::*;
    use crate::{Code, invoke_value_over};

    struct NoDevice;

    impl HttpExchange for NoDevice {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            panic!("unexpected request for {}", request.path)
        }
    }

    #[test]
    fn a_sample_refuses_its_input_before_a_request() {
        for (operation, input, reason) in [
            (
                "profile_timing_sample",
                json!({"rule": "checkout"}),
                "not a full object path",
            ),
            (
                "connection_sample",
                json!({"listener_port": 65_536}),
                "65536",
            ),
            (
                "connection_lookup",
                json!({"endpoints": {}, "max_rows": 10}),
                "needs a filter",
            ),
            (
                "connection_lookup",
                json!({"endpoints": {"origin": {"type": "port", "port": 0}}, "max_rows": 1}),
                "port must be positive",
            ),
        ] {
            let error = invoke_value_over(operation, input, NoDevice).unwrap_err();
            assert_eq!(error.code, Code::InvalidRequest);
            assert!(error.message.contains(reason), "{error}");
        }
    }
}

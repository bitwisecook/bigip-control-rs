// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Versioned requests for language bindings and Wasm hosts.
//!
//! ```
//! use bigip_control_protocol::invoke;
//!
//! let json = invoke(r#"{"version":1,"operation":"monitor_policy","input":"/Common/tcp"}"#)?;
//! let response: serde_json::Value = serde_json::from_str(&json)?;
//! assert_eq!(response["result"]["mode"], "all_of");
//! # Ok::<(), serde_json::Error>(())
//! ```

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use bigip_control::{
    application::{Release, Stage},
    estate::{
        Error as EstateError, Manifest,
        fixture::{ObservedObject, Rehearsal, RehearsalError, preview_observed},
    },
    managed::{Address, Destination, MonitorPolicy},
    profile::{
        RecordOrder, ReplayScope, disassemble, disassemble_value, parse_rule_timing, replay,
    },
};

#[cfg(not(target_family = "wasm"))]
mod native;
pub mod objects;
mod rest;

pub const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
pub const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    operation: String,
    input: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EstateInput {
    manifest: Manifest,
    #[serde(default)]
    observed: Vec<ObservedObject>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplayInput {
    virtual_path: String,
    rule: String,
    event: String,
    records: String,
    #[serde(default)]
    newest_first: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimingInput {
    rule: String,
    document: String,
}

#[derive(Debug, Serialize)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
}

/// Dispatch one request. The returned JSON always carries the protocol version.
///
/// # Errors
/// Returns a serialization error if the envelope could not be encoded.
pub fn invoke(request: &str) -> serde_json::Result<String> {
    invoke_bytes(request.as_bytes())
}

/// Dispatch a UTF-8 JSON request received as raw bytes.
///
/// # Errors
/// Returns a serialization error if the envelope could not be encoded.
pub fn invoke_bytes(request: &[u8]) -> serde_json::Result<String> {
    let result = if request.len() > MAX_REQUEST_BYTES {
        Err(Failure {
            code: "request_too_large",
            message: "requests are limited to 16 MiB".into(),
        })
    } else {
        serde_json::from_slice(request)
            .map_err(invalid)
            .and_then(dispatch)
    };
    match result {
        Ok(value) => serde_json::to_string(&json!({"version": VERSION, "result": value})),
        Err(error) => serde_json::to_string(&json!({"version": VERSION, "error": error})),
    }
}

fn dispatch(request: Request) -> Result<Value, Failure> {
    if request.version != VERSION {
        return Err(Failure {
            code: "unsupported_version",
            message: format!("expected version {VERSION}, received {}", request.version),
        });
    }
    invoke_value(&request.operation, request.input)
}

/// Dispatch a typed binding operation in-process.
pub fn invoke_value(operation: &str, input: Value) -> Result<Value, Failure> {
    match operation {
        "endpoint_parse" => endpoint_projection(input),
        "application_plan" => {
            application_preview(serde_json::from_value(input).map_err(invalid)?).map_err(invalid)
        }
        "estate_preview" => {
            let input: EstateInput = serde_json::from_value(input).map_err(invalid)?;
            let steps = preview_observed(input.manifest, input.observed).map_err(|error| {
                if matches!(error, RehearsalError::Duplicate(_)) {
                    invalid("duplicate estate observation")
                } else {
                    invalid(error)
                }
            })?;
            serde_json::to_value(steps).map_err(invalid)
        }
        #[cfg(not(target_family = "wasm"))]
        "managed_observe" => native::observe(input),
        #[cfg(not(target_family = "wasm"))]
        "rest_inspect" => native::inspect(input),
        "rest_bind" => rest::bind(input),
        #[cfg(not(target_family = "wasm"))]
        "estate_preview_drivers" => native::preview(input),
        #[cfg(not(target_family = "wasm"))]
        "estate_deploy" => native::deploy(input),
        #[cfg(not(target_family = "wasm"))]
        "estate_check_deployment" => native::check_deployment(input),
        "estate_deploy_fixture" | "estate_rehearse" => {
            let input: Rehearsal = serde_json::from_value(input).map_err(invalid)?;
            serde_json::to_value(input.run().map_err(invalid)?).map_err(invalid)
        }
        "estate_check_fixture" => {
            let input: Rehearsal = serde_json::from_value(input).map_err(invalid)?;
            Ok(deployment_check(input.check().map_err(invalid)?))
        }
        "monitor_policy" => {
            let expression: String = serde_json::from_value(input).map_err(invalid)?;
            Ok(MonitorPolicy::parse(&expression)
                .map_err(invalid)?
                .projection())
        }
        "profile_replay" => {
            let input: ReplayInput = serde_json::from_value(input).map_err(invalid)?;
            let order = if input.newest_first {
                RecordOrder::NewestFirst
            } else {
                RecordOrder::OldestFirst
            };
            let scope = ReplayScope {
                virtual_path: &input.virtual_path,
                rule: &input.rule,
                event: &input.event,
            };
            serde_json::to_value(replay(&input.records, &scope, order)).map_err(invalid)
        }
        "profile_disassemble" => {
            let output = match input {
                Value::String(bytecode) => disassemble(&bytecode),
                value => disassemble_value(value),
            };
            serde_json::to_value(output.map_err(invalid)?).map_err(invalid)
        }
        "profile_timing_decode" => {
            let input: TimingInput = serde_json::from_value(input).map_err(invalid)?;
            let timing = parse_rule_timing(&input.rule, &input.document).map_err(invalid)?;
            serde_json::to_value(timing).map_err(invalid)
        }
        #[cfg(not(target_family = "wasm"))]
        "profile_timing_sample" => native::profile_timing(input),
        #[cfg(not(target_family = "wasm"))]
        "connection_sample" => native::connection_sample(input),
        #[cfg(not(target_family = "wasm"))]
        "object_view" => {
            let view = native::object_view(input)?;
            serde_json::to_value(objects::ViewMessage::new(&view)).map_err(invalid)
        }
        "object_draft" => objects::draft(input),
        _ => Err(Failure {
            code: "unknown_operation",
            message: format!("unknown operation {operation}"),
        }),
    }
}

fn endpoint_projection(input: Value) -> Result<Value, Failure> {
    if input.is_array() {
        let sources: Vec<String> = serde_json::from_value(input).map_err(invalid)?;
        return sources
            .iter()
            .map(|source| endpoint_fields(source))
            .collect();
    }
    let source: String = serde_json::from_value(input).map_err(invalid)?;
    endpoint_fields(&source)
}

fn endpoint_fields(source: &str) -> Result<Value, Failure> {
    let value = Destination::parse(source).map_err(invalid)?;
    let (address, family, scoped_domain) = match &value.address {
        Address::Ip(ip) => (
            ip.addr.to_string(),
            Some(if ip.addr.is_ipv4() { 4 } else { 6 }),
            ip.route_domain,
        ),
        Address::Fqdn(name) => (name.to_string(), None, None),
    };
    let route_domain = value.route_domain.map(|domain| domain.id).or(scoped_domain);
    let explicit_port = !value.port.spelling.is_empty();
    Ok(json!({
        "address": address,
        "family": family,
        "route_domain": route_domain,
        "port": explicit_port.then_some(value.port.port),
        "port_spelling": explicit_port.then_some(value.port.spelling),
        "folder": value.folder.map(|folder| folder.to_string()),
    }))
}

fn deployment_check(errors: Vec<EstateError>) -> Value {
    let blockers: Vec<_> = errors
        .into_iter()
        .map(|error| match error {
            EstateError::Blocked { object, reason } => json!({"id": object, "reason": reason}),
            other => json!({"id": null, "reason": other.to_string()}),
        })
        .collect();
    json!({"ready": blockers.is_empty(), "blockers": blockers})
}

/// Render the same offline application preview used by the command line.
///
/// # Errors
/// Rejects an invalid release or topology.
pub fn application_preview(release: Release) -> Result<Value, bigip_control::application::Error> {
    let application = release.topology.application.clone();
    let blue = release.blue_revision.clone();
    let green = release.green_revision.clone();
    let stages: Vec<_> = release.plan()?.iter().map(stage_preview).collect();
    Ok(
        json!({"application": application, "blue_revision": blue, "green_revision": green, "stages": stages}),
    )
}

fn stage_preview(stage: &Stage) -> Value {
    let steps: Vec<_> = stage.estate.steps().iter().map(|step| {
        json!({"id": step.object.id, "requires": step.object.requires, "activation": step.activation})
    }).collect();
    json!({
        "stage": stage.number, "promotion": stage.promotion, "estate_revision": stage.estate.revision(),
        "allocations": stage.allocations, "steps": steps,
    })
}

fn invalid(error: impl std::fmt::Display) -> Failure {
    Failure {
        code: "invalid_request",
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_destination_matches_the_binding_projection() {
        let source = "/Common/apps/[2001:db8::1%0]:any";
        let endpoint = Destination::parse(source).unwrap();
        let Address::Ip(address) = endpoint.address else {
            panic!("expected an IPv6 address");
        };
        assert_eq!(address.addr.to_string(), "2001:db8::1");
        assert_eq!(endpoint.route_domain.unwrap().id, 0);
        assert_eq!(endpoint.port.port, 0);
        assert_eq!(endpoint.port.spelling, "any");
        assert_eq!(endpoint.folder.unwrap().to_string(), "/Common/apps");
        assert_eq!(
            invoke_value("endpoint_parse", json!(source)).unwrap(),
            json!({
                "address": "2001:db8::1",
                "family": 6,
                "route_domain": 0,
                "port": 0,
                "port_spelling": "any",
                "folder": "/Common/apps",
            })
        );
        let dns = Destination::parse("origin.example.test").unwrap();
        assert!(matches!(dns.address, Address::Fqdn(_)));
        assert!(dns.route_domain.is_none() && dns.port.spelling.is_empty());
        assert!(Destination::parse("[invalid]:443").is_err());
    }

    #[test]
    fn estate_preview_keeps_the_duplicate_observation_error() {
        let fixture = include_str!("../../../fixtures/estate/checkout-rehearsal.json");
        let fixture: Value = serde_json::from_str(fixture).unwrap();
        let duplicate = fixture["observed"][0].clone();
        let input = json!({
            "manifest": fixture["manifest"],
            "observed": [duplicate, duplicate],
        });
        let error = invoke_value("estate_preview", input).unwrap_err();
        assert_eq!(error.code, "invalid_request");
        assert_eq!(error.message, "duplicate estate observation");
    }

    #[test]
    fn offline_protocol_previews_an_application_and_preserves_errors() {
        let fixture = include_str!("../../../fixtures/estate/checkout-two-site-release.json");
        let input: Value = serde_json::from_str(fixture).unwrap();
        let request = json!({"version":1, "operation":"application_plan", "input":input});
        let response: Value = serde_json::from_str(&invoke(&request.to_string()).unwrap()).unwrap();
        assert_eq!(response["result"]["application"], "checkout");
        assert_eq!(response["result"]["stages"].as_array().unwrap().len(), 2);
        assert!(response.get("error").is_none());

        for (request, error) in [
            (
                r#"{"version":2,"operation":"monitor_policy","input":"none"}"#,
                "unsupported_version",
            ),
            (
                r#"{"version":1,"operation":"deploy","input":{}}"#,
                "unknown_operation",
            ),
            ("{", "invalid_request"),
        ] {
            let response: Value = serde_json::from_str(&invoke(request).unwrap()).unwrap();
            assert_eq!(response["error"]["code"], error);
            assert!(response.get("result").is_none());
        }
    }
}

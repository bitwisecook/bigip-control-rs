// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Versioned requests for the language bindings and Wasm hosts.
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

#[cfg(not(target_family = "wasm"))]
use bigip_control::transport::Transport;
use bigip_control::{
    Report,
    application::{Release, Stage},
    estate::{
        DeployError, Manifest,
        fixture::{ObservedObject, Rehearsal, RehearsalError, preview_observed},
    },
    managed::{Address, Destination, MonitorPolicy, ReadError},
    observe::Class,
    profile::{
        RecordOrder, ReplayScope, disassemble, disassemble_value, parse_rule_timing, replay,
    },
};

pub mod adaptor;
pub mod driver;
pub mod model;
pub mod secret;

#[cfg(not(target_family = "wasm"))]
use adaptor::{native, source};
use driver::{declared, rest};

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

/// The kind of a [`Failure`]. Every language binding gives these codes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Code {
    InvalidRequest,
    RequestTooLarge,
    UnsupportedVersion,
    UnknownOperation,
    EditRefused,
    DeploymentBlocked,
    WrongDevice,
    Denied,
    Unauthenticated,
    DriverError,
    /// The library has a fault.
    InternalError,
}

impl Code {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::RequestTooLarge => "request_too_large",
            Self::UnsupportedVersion => "unsupported_version",
            Self::UnknownOperation => "unknown_operation",
            Self::EditRefused => "edit_refused",
            Self::DeploymentBlocked => "deployment_blocked",
            Self::WrongDevice => "wrong_device",
            Self::Denied => "denied",
            Self::Unauthenticated => "unauthenticated",
            Self::DriverError => "driver_error",
            Self::InternalError => "internal_error",
        }
    }
}

impl From<&ReadError> for Code {
    fn from(error: &ReadError) -> Self {
        match error {
            #[cfg(not(target_family = "wasm"))]
            ReadError::Rest(bigip_control::appliance::Error::WrongDevice(_)) => Self::WrongDevice,
            _ => Self::for_class(error.class()),
        }
    }
}

impl Code {
    const fn for_class(class: Option<Class>) -> Self {
        match class {
            Some(Class::Denied) => Self::Denied,
            Some(Class::Unauthenticated) => Self::Unauthenticated,
            _ => Self::DriverError,
        }
    }
}

impl Code {
    /// The problem of the taxonomy for a code of this protocol
    /// (errors.md "Across the bridge"). A driver error keeps the class of
    /// its cause, when the cause has one.
    fn problem(self, message: &str, class: Option<bigip_control::Class>) -> bigip_control::Problem {
        use bigip_control::{Class as C, Problem};
        let (class, code) = match self {
            Self::InvalidRequest => (C::Invalid, "bigip.protocol.invalid-request"),
            Self::RequestTooLarge => (C::Invalid, "bigip.protocol.too-large"),
            Self::UnsupportedVersion => (C::Unsupported, "bigip.protocol.version"),
            Self::UnknownOperation => (C::Unsupported, "bigip.protocol.operation"),
            Self::EditRefused => (C::Invalid, "bigip.edit.refused"),
            Self::DeploymentBlocked => (C::Unsupported, "bigip.deploy.blocked"),
            Self::WrongDevice => (C::Integrity, "bigip.device.identity-changed"),
            Self::Denied => (C::Denied, "bigip.protocol.denied"),
            Self::Unauthenticated => (C::Unauthenticated, "bigip.protocol.unauthenticated"),
            Self::InternalError => (C::Internal, "bigip.protocol.internal"),
            Self::DriverError => (class.unwrap_or(C::Unavailable), "bigip.read.failed"),
        };
        Problem::new(class, code, message)
    }
}

/// The reason that an operation failed.
///
/// On the wire it is the record of the error, with the code of the
/// taxonomy, as the core gives it (errors.md "Across the bridge"). The code
/// of this protocol is `legacy_code` for one minor version.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct Failure {
    /// The code of this protocol. Deprecated: read the code and the class of
    /// the record.
    pub code: Code,
    pub message: String,
    /// The fields of the error, for a program. Only `secret_write`,
    /// `tmsh_change` and the operations on declared applications give them.
    pub detail: Option<Value>,
    record: Value,
}

impl Serialize for Failure {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = self.record.clone();
        out["legacy_code"] = json!(self.code.as_str());
        out["message"] = json!(self.message);
        if let Some(detail) = &self.detail {
            out["detail"] = detail.clone();
        }
        out.serialize(serializer)
    }
}

impl Failure {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        let message = message.into();
        let record = bigip_control::record::record(&code.problem(&message, None).into());
        Self {
            code,
            message,
            detail: None,
            record,
        }
    }

    /// The failure with the record of an error of the core.
    #[must_use]
    pub fn with_error(self, error: &bigip_control::Error) -> Self {
        Self {
            record: bigip_control::record::record(error),
            ..self
        }
    }

    /// The record of the error: the same record as every binding gives.
    #[must_use]
    pub const fn record(&self) -> &Value {
        &self.record
    }

    fn with_detail(self, detail: Value) -> Self {
        Self {
            detail: Some(detail),
            ..self
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::InvalidRequest, message)
    }
}

impl From<bigip_control::Problem> for Failure {
    fn from(problem: bigip_control::Problem) -> Self {
        use bigip_control::Class as Kind;
        let code = match problem.class {
            Kind::Invalid => Code::InvalidRequest,
            Kind::Denied => Code::Denied,
            Kind::Unauthenticated => Code::Unauthenticated,
            Kind::Internal => Code::InternalError,
            _ => Code::DriverError,
        };
        let message = format!("{}: {}", problem.code, problem.message);
        Self::new(code, message).with_error(&problem.into())
    }
}

impl From<serde_json::Error> for Failure {
    fn from(error: serde_json::Error) -> Self {
        Self::invalid(error.to_string())
    }
}

impl From<ReadError> for Failure {
    fn from(error: ReadError) -> Self {
        let code = Code::from(&error);
        let message = Report::new(&error).to_string();
        let problem = code.problem(&message, error.class().map(Into::into));
        Self::new(code, message).with_error(&problem.into())
    }
}

/// The input has the right form, but the library refuses it.
fn refused_input(error: impl std::error::Error) -> Failure {
    Failure::invalid(Report::new(&error).to_string())
}

/// Runs one JSON request. The response is JSON, and always contains the
/// protocol version. A failed operation is an `error` in the response.
///
/// # Errors
/// Returns an error only if the response cannot be encoded.
pub fn invoke(request: &str) -> serde_json::Result<String> {
    invoke_bytes(request.as_bytes())
}

/// Runs one JSON request from UTF-8 bytes, as [`invoke`] does.
///
/// # Errors
/// Returns an error only if the response cannot be encoded.
pub fn invoke_bytes(request: &[u8]) -> serde_json::Result<String> {
    reply(request, invoke_value)
}

/// Runs one JSON request over a transport of the caller, as [`invoke_value_over`]
/// does.
///
/// # Errors
/// Returns an error only if the response cannot be encoded.
#[cfg(not(target_family = "wasm"))]
pub fn invoke_bytes_over(
    request: &[u8],
    transport: impl Transport + Send + Sync + 'static,
) -> serde_json::Result<String> {
    reply(request, |operation, input| {
        invoke_value_over(operation, input, transport)
    })
}

fn reply(
    request: &[u8],
    run: impl FnOnce(&str, Value) -> Result<Value, Failure>,
) -> serde_json::Result<String> {
    let result = if request.len() > MAX_REQUEST_BYTES {
        Err(Failure::new(
            Code::RequestTooLarge,
            "requests are limited to 16 MiB",
        ))
    } else {
        serde_json::from_slice(request)
            .map_err(Failure::from)
            .and_then(|request| dispatch(request, run))
    };
    let catalogue = format!("sha256:{}", bigip_adaptor::catalogue().digest());
    match result {
        Ok(value) => serde_json::to_string(
            &json!({"version": VERSION, "catalogue": catalogue, "result": value}),
        ),
        Err(error) => serde_json::to_string(
            &json!({"version": VERSION, "catalogue": catalogue, "error": error}),
        ),
    }
}

fn dispatch(
    request: Request,
    run: impl FnOnce(&str, Value) -> Result<Value, Failure>,
) -> Result<Value, Failure> {
    if request.version != VERSION {
        return Err(Failure::new(
            Code::UnsupportedVersion,
            format!("expected version {VERSION}, received {}", request.version),
        ));
    }
    run(&request.operation, request.input)
}

/// Runs one operation on one device over a transport of the caller. The input has
/// no `driver`.
///
/// # Errors
/// Returns a failure if the operation needs a driver of the library, its input is not
/// valid, or it fails.
#[cfg(not(target_family = "wasm"))]
pub fn invoke_value_over(
    operation: &str,
    input: Value,
    transport: impl Transport + Send + Sync + 'static,
) -> Result<Value, Failure> {
    source::invoke(operation, input, source::Caller(transport))
}

/// Loads a read into a view over a transport of the caller, through the REST
/// codec of the adaptor.
///
/// # Errors
/// Returns a failure if the read is not valid, the driver fails, or the device
/// changes its identity during the read.
#[cfg(not(target_family = "wasm"))]
pub fn view_over(
    transport: impl Transport + Send + Sync + 'static,
    authority: &str,
    read: &bigip_control::Read,
) -> Result<bigip_control::View, Failure> {
    use adaptor::source::Source as _;
    source::Caller(transport).load(authority, read)
}

/// Runs one operation in this process, without the JSON envelope.
///
/// # Errors
/// Returns a failure if the operation is not known, its input is not valid, or
/// it fails.
pub fn invoke_value(
    operation: &str,
    #[cfg_attr(
        target_family = "wasm",
        expect(unused_mut, reason = "a browser has no driver")
    )]
    mut input: Value,
) -> Result<Value, Failure> {
    match operation {
        "endpoint_parse" => endpoint_projection(input),
        "application_plan" => {
            application_preview(serde_json::from_value(input)?).map_err(refused_input)
        }
        "estate_preview" => {
            let input: EstateInput = serde_json::from_value(input)?;
            let steps = preview_observed(input.manifest, input.observed).map_err(|error| {
                if matches!(error, RehearsalError::Duplicate(_)) {
                    Failure::invalid("duplicate estate observation")
                } else {
                    refused_input(error)
                }
            })?;
            Ok(serde_json::to_value(steps)?)
        }
        #[cfg(not(target_family = "wasm"))]
        "managed_observe"
        | "rest_inspect"
        | "profile_timing_sample"
        | "connection_sample"
        | "declared_applications"
        | "declared_application"
        | "declared_check"
        | "object_view"
        | "tmsh_read" => {
            let driver = source::take_driver(&mut input)?;
            source::invoke(operation, input, driver)
        }
        #[cfg(not(target_family = "wasm"))]
        "secret_write" | "tmsh_change" => {
            // An error from serde can repeat a field, so this error has no cause.
            let driver = source::take_driver(&mut input).map_err(|_| {
                Failure::invalid(format!("the driver of {operation} is not correct"))
            })?;
            source::invoke(operation, input, driver)
        }
        "rest_bind" => rest::bind(input),
        #[cfg(not(target_family = "wasm"))]
        "estate_preview_drivers" => native::preview(input),
        #[cfg(not(target_family = "wasm"))]
        "estate_deploy" => native::deploy(input),
        #[cfg(not(target_family = "wasm"))]
        "estate_check_deployment" => native::check_deployment(input),
        "estate_deploy_fixture" | "estate_rehearse" => {
            let input: Rehearsal = serde_json::from_value(input)?;
            Ok(serde_json::to_value(input.run().map_err(refused_input)?)?)
        }
        "estate_check_fixture" => {
            let input: Rehearsal = serde_json::from_value(input)?;
            Ok(deployment_check(input.check().map_err(refused_input)?))
        }
        "secret_map" => secret::map_message(input),
        "secret_lookup" => secret::lookup_message(input),
        "estate_secrets" => secret::estate_message(input),
        "monitor_policy" => {
            let expression: String = serde_json::from_value(input)?;
            let policy: MonitorPolicy = expression.parse().map_err(refused_input)?;
            Ok(policy.projection())
        }
        "profile_replay" => {
            let input: ReplayInput = serde_json::from_value(input)?;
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
            Ok(serde_json::to_value(replay(&input.records, &scope, order))?)
        }
        "profile_disassemble" => {
            let output = match input {
                Value::String(bytecode) => disassemble(&bytecode),
                value => disassemble_value(value),
            };
            Ok(serde_json::to_value(output.map_err(refused_input)?)?)
        }
        "profile_timing_decode" => {
            let input: TimingInput = serde_json::from_value(input)?;
            let timing = parse_rule_timing(&input.rule, &input.document).map_err(refused_input)?;
            Ok(serde_json::to_value(timing)?)
        }
        "declared_plan" => Ok(serde_json::to_value(declared::plan(input)?)?),
        "declared_compare" => Ok(serde_json::to_value(declared::compare(input)?)?),
        #[cfg(not(target_family = "wasm"))]
        "declared_apply" => declared::apply(input),
        #[cfg(not(target_family = "wasm"))]
        "declared_rehearse" => declared::rehearse(input),
        "object_draft" => model::draft(input),
        _ => Err(Failure::new(
            Code::UnknownOperation,
            format!("unknown operation {operation}"),
        )),
    }
}

fn endpoint_projection(input: Value) -> Result<Value, Failure> {
    if input.is_array() {
        let sources: Vec<String> = serde_json::from_value(input)?;
        return sources
            .iter()
            .map(|source| endpoint_fields(source))
            .collect();
    }
    let source: String = serde_json::from_value(input)?;
    endpoint_fields(&source)
}

fn endpoint_fields(source: &str) -> Result<Value, Failure> {
    let value = Destination::parse(source).map_err(refused_input)?;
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

fn deployment_check(errors: Vec<DeployError>) -> Value {
    let blockers: Vec<_> = errors
        .into_iter()
        .map(|error| match error {
            DeployError::Blocked { object, reason } => {
                json!({"id": object, "reason": Report::new(&*reason).to_string()})
            }
            other => json!({"id": null, "reason": Report::new(&other).to_string()}),
        })
        .collect();
    json!({"ready": blockers.is_empty(), "blockers": blockers})
}

/// Returns the plan of a release in the form that the `application_plan`
/// operation gives.
///
/// # Errors
/// Returns an error if the release or the topology is not valid.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declared_plan_has_the_changes_and_both_declarations() {
        let declaration = |description: &str| {
            json!({
                "name": "shop", "partition": "Common",
                "resources": [{
                    "kind": "tm:ltm:pool",
                    "properties": {"name": "web", "description": description},
                }],
            })
        };
        let plan = |previous: Value, desired: Value| {
            invoke_value(
                "declared_plan",
                json!({"previous": previous, "desired": desired}),
            )
        };
        let (before, after) = (declaration("one"), declaration("two"));
        assert_eq!(
            plan(before.clone(), after.clone()).unwrap(),
            json!({
                "application": "/Common/shop", "action": "replace",
                "changes": [{
                    "kind": "tm:ltm:pool", "name": "web",
                    "action": "update", "properties": ["description"],
                }],
                "previous": before, "desired": after,
            })
        );
        let error = plan(Value::Null, Value::Null).unwrap_err();
        assert_eq!(error.code, Code::InvalidRequest);
        let mut bad = declaration("one");
        bad["resources"][0]["properties"]["generation"] = json!(4);
        let error = plan(Value::Null, bad).unwrap_err();
        assert_eq!(
            error.message,
            "tm:ltm:pool web has the read-only property generation"
        );
    }

    #[test]
    fn each_reply_names_the_catalogue_it_was_made_with() {
        let digest = format!("sha256:{}", bigip_adaptor::catalogue().digest());
        for request in [
            r#"{"version":1,"operation":"endpoint_parse","input":"/Common/a:80"}"#,
            r#"{"version":1,"operation":"no_such_operation","input":null}"#,
        ] {
            let reply: Value = serde_json::from_str(&invoke(request).unwrap()).unwrap();
            assert_eq!(reply["catalogue"], digest, "{reply}");
        }
    }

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
        assert_eq!(error.code, Code::InvalidRequest);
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
            assert_eq!(response["error"]["legacy_code"], error);
            // The error is the record of the core, with the code and the
            // class of the taxonomy, and reads back as an error.
            let core = bigip_control::record::error(&response["error"]);
            assert!(
                core.problem().code.starts_with("bigip.protocol."),
                "{core:?}"
            );
            assert!(!core.retryable());
            assert!(response.get("result").is_none());
        }
    }
}

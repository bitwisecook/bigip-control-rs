// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use base64::Engine as _;
use bigip_control::{
    Read,
    object::{Kind, View},
};
use serde::Deserialize;
use serde_json::{Value, json};

use bigip_control::{
    Report,
    appliance::validate_path,
    estate::{
        Authority, Backend, BackendError, DeployError, Manifest, Plan, PlanStep,
        VirtualTransaction, fixture::FixtureCheckpoint,
    },
    lifecycle::{CheckedChange, ObjectId, Observation, WriteResult},
    managed::{ConnectionQuery, ReadConnection, ReadSession},
    observe::{ObservationSource, ReadFailure},
    routes::InspectMethod,
};

use crate::{
    Code, Failure, adaptor::source::Source, deployment_check, driver::rest::bind_route,
    refused_input,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObserveInput {
    id: ObjectId,
    fields: Vec<String>,
    writer: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectedPreview {
    manifest: Manifest,
    drivers: BTreeMap<String, ReadConnection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectInput {
    method: InspectMethod,
    route: String,
    #[serde(default)]
    parameters: Vec<String>,
    #[serde(default)]
    query: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimingSampleInput {
    rule: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewInput {
    authority: String,
    kind: String,
    #[serde(default)]
    follow: Vec<String>,
    #[serde(default)]
    whole: bool,
}

pub(crate) fn object_view(input: Value, source: impl Source) -> Result<View, Failure> {
    let input: ViewInput = serde_json::from_value(input)?;
    let read = Read {
        kind: Some(Kind::new(&input.kind)),
        follow: input.follow,
        whole: input.whole,
        ..Read::default()
    };
    source.load(&input.authority, &read)
}

pub(crate) fn profile_timing(input: Value, source: impl Source) -> Result<Value, Failure> {
    let input: TimingSampleInput = serde_json::from_value(input)?;
    validate_path(&input.rule).map_err(refused_input)?;
    let session = source.open_rest("rule timing")?;
    let sample = session.profile_timing(&input.rule)?;
    Ok(serde_json::to_value(sample)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionSampleInput {
    listener_port: u16,
}

pub(crate) fn connection_sample(input: Value, source: impl Source) -> Result<Value, Failure> {
    let input: ConnectionSampleInput = serde_json::from_value(input)?;
    let session = source.open_rest("connection sampling")?;
    let sample = session.connection_sample(ConnectionQuery {
        listener_port: input.listener_port,
    })?;
    Ok(serde_json::to_value(sample)?)
}

pub(crate) fn inspect(input: Value, source: impl Source) -> Result<Value, Failure> {
    let input: InspectInput = serde_json::from_value(input)?;
    let endpoint = bind_route(&input.route, &input.parameters, &input.query)?;
    let response = source
        .open_rest("route inspection")?
        .inspect_endpoint(&endpoint, input.method)?;
    Ok(inspection_result(&response))
}

fn inspection_result(response: &bigip_control::http::Response<Vec<u8>>) -> Value {
    let (encoding, body) = if let Ok(value) = serde_json::from_slice::<Value>(response.body()) {
        ("json", value)
    } else if let Ok(value) = std::str::from_utf8(response.body()) {
        ("text", json!(value))
    } else {
        (
            "base64",
            json!(base64::engine::general_purpose::STANDARD.encode(response.body())),
        )
    };
    let headers: Vec<_> = response
        .headers()
        .iter()
        // ISO 8859-1 keeps a byte that is not ASCII.
        .map(|(name, value)| {
            let value: String = value.as_bytes().iter().copied().map(char::from).collect();
            [name.to_string(), value]
        })
        .collect();
    let mut result = json!({
        "status":response.status().as_u16(), "headers":headers, "encoding":encoding, "body":body
    });
    if encoding != "base64" && !response.body().is_empty() {
        result["body_base64"] =
            json!(base64::engine::general_purpose::STANDARD.encode(response.body()));
    }
    result
}

pub(crate) fn observe(input: Value, source: impl Source) -> Result<Value, Failure> {
    let input: ObserveInput = serde_json::from_value(input)?;
    let session = source.open()?;
    let projection = Value::Object(
        input
            .fields
            .into_iter()
            .map(|field| (field, Value::Null))
            .collect(),
    );
    let observation = session.observe(input.writer.as_deref(), &input.id, &projection)?;
    Ok(json!({"writer": session.writer(), "observation": observation}))
}

pub(crate) fn preview(input: Value) -> Result<Value, Failure> {
    let ConnectedPreview { manifest, drivers } = serde_json::from_value(input)?;
    let ConnectedEstate { plan, sessions } = connect_estate(manifest, drivers)?;
    let readers = sessions
        .iter()
        .map(|(id, reader)| (id.as_str(), reader as &dyn ObservationSource))
        .collect();
    let preview = plan.preview_readers(&readers).map_err(refused_input)?;
    Ok(serde_json::to_value(preview)?)
}

struct ConnectedEstate {
    plan: Plan,
    sessions: BTreeMap<String, Reader>,
}

/// A driver that cannot connect fails the reads of its own authority, and the
/// other authorities stay readable.
struct Reader(Result<ReadSession, ReadFailure>);

impl ObservationSource for Reader {
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadFailure> {
        let session = self.0.as_ref().map_err(Clone::clone)?;
        ObservationSource::observe(session, writer, id, projection)
    }
}

fn connect_estate(
    manifest: Manifest,
    drivers: BTreeMap<String, ReadConnection>,
) -> Result<ConnectedEstate, Failure> {
    // Refuse an unknown authority before any session connects to a device.
    if let Some(id) = drivers
        .keys()
        .find(|id| !manifest.authorities.contains_key(*id))
    {
        return Err(Failure::invalid(format!("unknown authority {id}")));
    }
    let plan = Plan::build(manifest).map_err(refused_input)?;
    let sessions = drivers
        .into_iter()
        .map(|(id, driver)| (id, Reader(ReadSession::open(driver).map_err(Into::into))))
        .collect();
    Ok(ConnectedEstate { plan, sessions })
}

const LIVE_WRITE_BLOCKER: &str =
    "no qualified estate mutation and inverse are available on this transport";

struct ConnectedBackend<'a> {
    sessions: &'a BTreeMap<String, Reader>,
    desired: BTreeMap<&'a ObjectId, &'a Value>,
}

impl Backend for ConnectedBackend<'_> {
    fn observe(
        &mut self,
        authority: &Authority,
        object: &ObjectId,
    ) -> Result<Observation, BackendError> {
        let Reader(session) = self
            .sessions
            .get(&object.authority)
            .ok_or("no driver for this authority")?;
        let session = session.as_ref().map_err(Clone::clone)?;
        if session.writer() != Some(authority.writer.as_str()) {
            return Err("deployment requires a live connection to the designated writer".into());
        }
        Ok(session.observe(Some(&authority.writer), object, self.desired[object])?)
    }

    fn qualify(&mut self, _: &Authority, _: CheckedChange<'_>) -> Result<(), BackendError> {
        Err(LIVE_WRITE_BLOCKER.into())
    }

    fn write(&mut self, _: &Authority, _: CheckedChange<'_>) -> WriteResult {
        WriteResult::Refused(LIVE_WRITE_BLOCKER.into())
    }

    fn verify(&mut self, _: &Authority, _: &PlanStep) -> Result<(), BackendError> {
        Err("serving readiness and writer convergence are unqualified".into())
    }

    fn verify_restored(
        &mut self,
        authority: &Authority,
        step: &PlanStep,
        _: &Observation,
    ) -> Result<(), BackendError> {
        self.verify(authority, step)
    }

    fn drained(&mut self, _: &Authority, _: &PlanStep) -> Result<(), BackendError> {
        Err("traffic drain is unqualified".into())
    }
}

fn deployment_blockers(input: Value) -> Result<Vec<DeployError>, Failure> {
    let ConnectedPreview { manifest, drivers } = serde_json::from_value(input)?;
    let publication = manifest.publication.clone();
    let ConnectedEstate { plan, sessions, .. } = connect_estate(manifest, drivers)?;
    let desired = plan
        .steps()
        .iter()
        .map(|step| (&step.object.id, &step.object.desired))
        .collect();
    let mut backend = ConnectedBackend {
        sessions: &sessions,
        desired,
    };
    let mut store = FixtureCheckpoint::default();
    let mut blockers = VirtualTransaction::new(&plan, &mut backend, &mut store)
        .check()
        .err()
        .unwrap_or_default();
    blockers.push(DeployError::Blocked {
        object: Box::new(publication),
        reason: LIVE_WRITE_BLOCKER.into(),
    });
    Ok(blockers)
}

pub(crate) fn check_deployment(input: Value) -> Result<Value, Failure> {
    deployment_blockers(input).map(deployment_check)
}

pub(crate) fn deploy(input: Value) -> Result<Value, Failure> {
    let blockers = deployment_blockers(input)?;
    let lines: Vec<_> = blockers
        .iter()
        .map(|blocker| Report::new(blocker).to_string())
        .collect();
    Err(Failure::new(Code::DeploymentBlocked, lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invoke_value;
    use bigip_control::http::{HeaderValue, Response};

    #[test]
    fn timing_requires_direct_rest_and_a_qualified_rule() {
        let driver = json!({
            "kind": "rest", "host": "test.invalid", "username": "reader", "password": "fixture",
        });
        let sample = |driver: &Value, rule: &str| {
            let input = json!({"driver": driver, "rule": rule});
            invoke_value("profile_timing_sample", input).unwrap_err()
        };
        let path = sample(&driver, "checkout");
        assert_eq!(path.code, Code::InvalidRequest);
        assert!(path.message.contains("not a full object path"));
        let mut tmsh = driver;
        tmsh["tmsh"] = json!(true);
        let carrier = sample(&tmsh, "/Common/checkout");
        assert_eq!(carrier.code, Code::InvalidRequest);
        assert!(carrier.message.contains("native REST driver"));
    }

    #[test]
    fn connection_sample_rejects_non_native_rest_and_invalid_ports_before_opening() {
        let tmsh = json!({
            "kind": "rest", "host": "test.invalid", "username": "reader", "password": "fixture",
            "tmsh": true
        });
        let sample = |driver: &Value, port: u32| {
            let input = json!({"driver": driver, "listener_port": port});
            invoke_value("connection_sample", input).unwrap_err()
        };
        let error = sample(&tmsh, 443);
        assert_eq!(error.code, Code::InvalidRequest);
        assert!(error.message.contains("native REST driver"));
        let mut rest = tmsh;
        rest["tmsh"] = json!(false);
        let error = sample(&rest, 65_536);
        assert_eq!(error.code, Code::InvalidRequest);
    }

    fn request(method: &str, route: &str, parameters: &Value, query: &Value) -> Value {
        json!({"method":method, "route":route, "parameters":parameters,"query":query})
    }

    #[test]
    fn inspect_binds_collection_and_resource_inputs() {
        let collection: InspectInput = serde_json::from_value(request(
            "GET",
            "/mgmt/tm/ltm/virtual",
            &json!([]),
            &json!({"$select":"name,partition,destination,pool","$top":"10"}),
        ))
        .unwrap();
        assert_eq!(
            bind_route(&collection.route, &collection.parameters, &collection.query)
                .unwrap()
                .as_str(),
            "/mgmt/tm/ltm/virtual?%24select=name%2Cpartition%2Cdestination%2Cpool&%24top=10"
        );
        let object: InspectInput = serde_json::from_value(request(
            "GET",
            "/mgmt/tm/ltm/virtual/{resource-id}",
            &json!(["/Common/app/checkout"]),
            &json!({}),
        ))
        .unwrap();
        assert_eq!(
            bind_route(&object.route, &object.parameters, &object.query)
                .unwrap()
                .as_str(),
            "/mgmt/tm/ltm/virtual/~Common~app~checkout"
        );
    }

    #[test]
    fn inspect_rejects_mutations_and_uncatalogued_routes_without_opening_a_connection() {
        for input in [
            request("POST", "/mgmt/tm/ltm/virtual", &json!([]), &json!({})),
            request(
                "GET",
                "https://another.invalid/mgmt/tm/ltm/virtual",
                &json!([]),
                &json!({}),
            ),
            request(
                "GET",
                "/mgmt/tm/ltm/virtual/{resource-id}",
                &json!([]),
                &json!({}),
            ),
        ] {
            let mut input = input;
            input["driver"] = json!({
                "kind":"rest", "host":"test.invalid", "username":"reader", "password":"fixture",
            });
            let failure = invoke_value("rest_inspect", input).unwrap_err();
            assert_eq!(failure.code, Code::InvalidRequest);
        }
    }

    #[test]
    fn a_driver_that_cannot_connect_blocks_only_its_own_authority() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/estate/checkout-rehearsal.json"
        ))
        .unwrap();
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/estate");
        let archive =
            |file: &str| json!({"kind":"archive","format":"scf","path":format!("{folder}/{file}")});
        let result = preview(json!({
            "manifest": fixture["manifest"],
            "drivers": {"east": archive("checkout.scf"), "dns": archive("missing.scf")},
        }))
        .unwrap();
        let steps = result["steps"].as_array().unwrap();
        let readable = steps
            .iter()
            .filter(|step| step["id"]["authority"] == "east")
            .count();
        for step in steps {
            let expected = match step["id"]["authority"].as_str() {
                Some("east") => "already_satisfied",
                _ => "blocked",
            };
            assert_eq!(step["action"], expected, "{step}");
        }
        let diagnostics = result["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), steps.len() - readable);
        assert!(
            diagnostics
                .iter()
                .all(|row| row["id"]["authority"] == "dns")
        );
    }

    #[test]
    fn inspect_preserves_native_status_headers_and_json_error_bodies() {
        let response = Response::builder()
            .status(400)
            .header("content-type", "application/json")
            .header("x-note", HeaderValue::from_bytes(b"caf\xe9").unwrap())
            .body(br#"  {"code": 400, "message": "fixture response", "apiError": 7}  "#.to_vec())
            .unwrap();
        let result = inspection_result(&response);
        assert_eq!(result["status"], 400);
        assert_eq!(result["encoding"], "json");
        assert_eq!(result["body"]["apiError"], 7);
        assert_eq!(
            base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                result["body_base64"].as_str().unwrap(),
            )
            .unwrap(),
            *response.body()
        );
        assert_eq!(
            result["headers"],
            json!([
                ["content-type", "application/json"],
                ["x-note", "caf\u{e9}"]
            ])
        );
    }
}

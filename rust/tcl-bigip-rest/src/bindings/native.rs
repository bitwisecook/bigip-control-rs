// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    estate::{
        Authority, Backend, Error, Manifest, Plan, PlanStep, VirtualTransaction,
        fixture::FixtureCheckpoint,
    },
    lifecycle::{CheckedChange, ObjectId, Observation, WriteResult},
    managed::{ConnectionQuery, ReadConnection, ReadDriver, ReadError, ReadSession},
    routes::InspectMethod,
};

use super::{Failure, deployment_check, invalid, rest::bind_route};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObserveInput {
    driver: ReadConnection,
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
    driver: ReadConnection,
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
    driver: ReadConnection,
    rule: String,
}

pub(super) fn profile_timing(input: Value) -> Result<Value, Failure> {
    let input: TimingSampleInput = serde_json::from_value(input).map_err(invalid)?;
    if !matches!(input.driver, ReadConnection::Rest { tmsh: false, .. }) {
        return Err(invalid("rule timing requires the native REST driver"));
    }
    crate::appliance::validate_path(&input.rule).map_err(invalid)?;
    let session = ReadSession::open(input.driver).map_err(|error| driver_failure(&error))?;
    let sample = session
        .profile_timing(&input.rule)
        .map_err(|error| driver_failure(&error))?;
    serde_json::to_value(sample).map_err(invalid)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionSampleInput {
    driver: ReadConnection,
    listener_port: u16,
}

pub(super) fn connection_sample(input: Value) -> Result<Value, Failure> {
    let input: ConnectionSampleInput = serde_json::from_value(input).map_err(invalid)?;
    if !matches!(input.driver, ReadConnection::Rest { tmsh: false, .. }) {
        return Err(invalid(
            "connection sampling requires the native REST driver",
        ));
    }
    let session = ReadSession::open(input.driver).map_err(|error| driver_failure(&error))?;
    let sample = session
        .connection_sample(ConnectionQuery {
            listener_port: input.listener_port,
        })
        .map_err(|error| driver_failure(&error))?;
    serde_json::to_value(sample).map_err(invalid)
}

pub(super) fn inspect(input: Value) -> Result<Value, Failure> {
    let input: InspectInput = serde_json::from_value(input).map_err(invalid)?;
    let endpoint = bind_route(&input.route, &input.parameters, &input.query)?;
    if !matches!(input.driver, ReadConnection::Rest { tmsh: false, .. }) {
        return Err(invalid("route inspection requires the native REST driver"));
    }
    let appliance = input
        .driver
        .rest_appliance()
        .map_err(|error| driver_failure(&error))?;
    let response = appliance
        .inspect_endpoint(&endpoint, input.method)
        .map_err(|error| driver_failure(&error))?;
    Ok(inspection_result(&response))
}

fn inspection_result(response: &crate::http::Response<Vec<u8>>) -> Value {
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
        .filter_map(|(name, value)| Some([name.as_str(), value.to_str().ok()?]))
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

#[derive(Serialize)]
struct Diagnostic {
    id: ObjectId,
    message: String,
    class: Option<String>,
    delivery: Option<String>,
}

pub(super) fn observe(input: Value) -> Result<Value, Failure> {
    let input: ObserveInput = serde_json::from_value(input).map_err(invalid)?;
    let session = ReadSession::open(input.driver).map_err(|error| driver_failure(&error))?;
    let projection = Value::Object(
        input
            .fields
            .into_iter()
            .map(|field| (field, Value::Null))
            .collect(),
    );
    let observation = session
        .observe(input.writer.as_deref(), &input.id, &projection)
        .map_err(|error| driver_failure(&error))?;
    Ok(json!({"writer": session.writer(), "observation": observation}))
}

pub(super) fn preview(input: Value) -> Result<Value, Failure> {
    let ConnectedPreview { manifest, drivers } = serde_json::from_value(input).map_err(invalid)?;
    let ConnectedEstate {
        plan,
        writers,
        sessions,
    } = connect_estate(manifest, drivers)?;
    let mut observed = BTreeMap::new();
    let mut diagnostics = Vec::new();
    for step in plan.steps() {
        let id = &step.object.id;
        let result = sessions
            .get(&id.authority)
            .ok_or_else(|| ReadError::Driver("no driver for this authority".into()))
            .and_then(|session| {
                session.observe(Some(&writers[&id.authority]), id, &step.object.desired)
            });
        let observation = match result {
            Ok(observation) => observation,
            Err(error) => {
                diagnostics.push(Diagnostic {
                    id: id.clone(),
                    message: error.to_string(),
                    class: error.class().map(|kind| format!("{kind:?}")),
                    delivery: error.delivery().map(|delivery| format!("{delivery:?}")),
                });
                Observation::Unknown
            }
        };
        observed.insert(id.clone(), observation);
    }
    Ok(json!({"steps": plan.preview(&observed), "diagnostics": diagnostics}))
}

struct ConnectedEstate {
    plan: Plan,
    writers: BTreeMap<String, String>,
    sessions: BTreeMap<String, ReadSession>,
}

fn connect_estate(
    manifest: Manifest,
    drivers: BTreeMap<String, ReadConnection>,
) -> Result<ConnectedEstate, Failure> {
    let writers: BTreeMap<_, _> = manifest
        .authorities
        .iter()
        .map(|(id, authority)| (id.clone(), authority.writer.clone()))
        .collect();
    let plan = Plan::build(manifest).map_err(invalid)?;
    // Reject invalid bindings before opening any sessions.
    if let Some(id) = drivers.keys().find(|id| !writers.contains_key(*id)) {
        return Err(invalid(format!("unknown authority {id}")));
    }
    let mut sessions = BTreeMap::new();
    for (id, driver) in drivers {
        let session = ReadSession::open(driver).map_err(|error| driver_failure(&error))?;
        if session
            .writer()
            .is_some_and(|registered| registered != writers[&id])
        {
            return Err(invalid(format!(
                "driver for {id} is bound to a different writer"
            )));
        }
        sessions.insert(id, session);
    }
    Ok(ConnectedEstate {
        plan,
        writers,
        sessions,
    })
}

const LIVE_WRITE_BLOCKER: &str =
    "no qualified estate mutation and inverse are available on this transport";

struct ConnectedBackend<'a> {
    sessions: &'a BTreeMap<String, ReadSession>,
    desired: BTreeMap<&'a ObjectId, &'a Value>,
}

impl Backend for ConnectedBackend<'_> {
    fn observe(&mut self, authority: &Authority, object: &ObjectId) -> Result<Observation, String> {
        let session = self
            .sessions
            .get(&object.authority)
            .ok_or("no driver for this authority")?;
        if session.writer() != Some(authority.writer.as_str()) {
            return Err("deployment requires a live connection to the designated writer".into());
        }
        session
            .observe(Some(&authority.writer), object, self.desired[object])
            .map_err(|error| error.to_string())
    }

    fn qualify(&mut self, _: &Authority, _: CheckedChange<'_>) -> Result<(), String> {
        Err(LIVE_WRITE_BLOCKER.into())
    }

    fn write(&mut self, _: &Authority, _: CheckedChange<'_>) -> WriteResult {
        WriteResult::Refused(LIVE_WRITE_BLOCKER.into())
    }

    fn verify(&mut self, _: &Authority, _: &PlanStep) -> Result<(), String> {
        Err("serving readiness and writer convergence are unqualified".into())
    }

    fn verify_restored(
        &mut self,
        authority: &Authority,
        step: &PlanStep,
        _: &Observation,
    ) -> Result<(), String> {
        self.verify(authority, step)
    }

    fn drained(&mut self, _: &Authority, _: &PlanStep) -> Result<(), String> {
        Err("traffic drain is unqualified".into())
    }
}

fn deployment_blockers(input: Value) -> Result<Vec<Error>, Failure> {
    let ConnectedPreview { manifest, drivers } = serde_json::from_value(input).map_err(invalid)?;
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
    blockers.push(Error::Blocked {
        object: Box::new(publication),
        reason: LIVE_WRITE_BLOCKER.into(),
    });
    Ok(blockers)
}

pub(super) fn check_deployment(input: Value) -> Result<Value, Failure> {
    deployment_blockers(input).map(deployment_check)
}

pub(super) fn deploy(input: Value) -> Result<Value, Failure> {
    let blockers = deployment_blockers(input)?;
    Err(Failure {
        code: "deployment_blocked",
        message: blockers
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    })
}

fn driver_failure(error: &ReadError) -> Failure {
    let code = match error {
        ReadError::Rest(crate::appliance::Error::WrongDevice(_)) => "wrong_device",
        _ => match error.class() {
            Some(crate::api::Class::Denied) => "denied",
            Some(crate::api::Class::Unauthenticated) => "unauthenticated",
            _ => "driver_error",
        },
    };
    Failure {
        code,
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Response;

    #[test]
    fn timing_requires_direct_rest_and_a_qualified_rule() {
        let driver = json!({
            "kind": "rest", "host": "test.invalid", "username": "reader", "password": "fixture",
        });
        let path = profile_timing(json!({"driver": driver, "rule": "checkout"})).unwrap_err();
        assert_eq!(path.code, "invalid_request");
        assert!(path.message.contains("fully qualified object path"));
        let mut tmsh = driver;
        tmsh["tmsh"] = json!(true);
        let carrier =
            profile_timing(json!({"driver": tmsh, "rule": "/Common/checkout"})).unwrap_err();
        assert_eq!(carrier.code, "invalid_request");
        assert!(carrier.message.contains("native REST driver"));
    }

    #[test]
    fn connection_sample_rejects_non_native_rest_and_invalid_ports_before_opening() {
        let tmsh = json!({
            "kind": "rest", "host": "test.invalid", "username": "reader", "password": "fixture",
            "tmsh": true
        });
        let error = connection_sample(json!({"driver": tmsh, "listener_port": 443})).unwrap_err();
        assert_eq!(error.code, "invalid_request");
        assert!(error.message.contains("native REST driver"));
        let mut rest = tmsh;
        rest["tmsh"] = json!(false);
        let error =
            connection_sample(json!({"driver": rest, "listener_port": 65_536})).unwrap_err();
        assert_eq!(error.code, "invalid_request");
    }

    fn request(method: &str, route: &str, parameters: &Value, query: &Value) -> Value {
        json!({
            "driver":{"kind":"rest","host":"test.invalid","username":"reader","password":"fixture"},
            "method":method, "route":route, "parameters":parameters,"query":query,
        })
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
            assert_eq!(inspect(input).err().unwrap().code, "invalid_request");
        }
    }

    #[test]
    fn inspect_preserves_native_status_headers_and_json_error_bodies() {
        let response = Response::builder()
            .status(400)
            .header("content-type", "application/json")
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
            json!([["content-type", "application/json"]])
        );
    }
}

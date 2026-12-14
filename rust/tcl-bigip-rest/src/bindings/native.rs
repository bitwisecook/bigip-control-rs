// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    estate::{Manifest, Plan},
    lifecycle::{ObjectId, Observation},
    managed::{ReadConnection, ReadError, ReadSession},
    routes::{EndpointPath, InspectMethod, RouteCatalog},
};

use super::{Failure, invalid};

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

impl InspectInput {
    fn endpoint(&self) -> Result<EndpointPath, Failure> {
        let route = RouteCatalog::v21()
            .endpoint(&self.route)
            .ok_or_else(|| invalid("route is not in the v21 catalogue"))?;
        let parameters: Vec<_> = self.parameters.iter().map(String::as_str).collect();
        let query: Vec<_> = self
            .query
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        Ok(route.bind(&parameters).map_err(invalid)?.with_query(&query))
    }
}

pub(super) fn inspect(input: Value) -> Result<Value, Failure> {
    let input: InspectInput = serde_json::from_value(input).map_err(invalid)?;
    let endpoint = input.endpoint()?;
    if !matches!(input.driver, ReadConnection::Rest { tmsh: false, .. }) {
        return Err(invalid("route inspection requires the native REST driver"));
    }
    let appliance = input
        .driver
        .rest_appliance()
        .map_err(|error| driver_failure(&error))?;
    let response = appliance
        .api()
        .inspect_endpoint(&endpoint, input.method)
        .map_err(|error| driver_failure(&ReadError::Rest(error.into())))?;
    let actual = appliance
        .current_identity()
        .map_err(|error| driver_failure(&ReadError::Rest(error.into())))?;
    if appliance.identity() != Some(&actual) {
        return Err(Failure {
            code: "driver_error",
            message: "REST device changed during inspection".into(),
        });
    }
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
    json!({"status":response.status().as_u16(), "headers":headers, "encoding":encoding, "body":body})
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
    let writers: BTreeMap<_, _> = manifest
        .authorities
        .iter()
        .map(|(id, authority)| (id.clone(), authority.writer.clone()))
        .collect();
    let plan = Plan::build(manifest).map_err(invalid)?;
    let mut sessions = BTreeMap::new();
    for (id, driver) in drivers {
        let writer = writers
            .get(&id)
            .ok_or_else(|| invalid(format!("unknown authority {id}")))?;
        let session = ReadSession::open(driver).map_err(|error| driver_failure(&error))?;
        if session
            .writer()
            .is_some_and(|registered| registered != writer)
        {
            return Err(invalid(format!(
                "driver for {id} is bound to a different writer"
            )));
        }
        sessions.insert(id, session);
    }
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

fn driver_failure(error: &ReadError) -> Failure {
    let code = match error.class() {
        Some(crate::api::Class::Denied) => "denied",
        Some(crate::api::Class::Unauthenticated) => "unauthenticated",
        _ => "driver_error",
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
            collection.endpoint().unwrap().as_str(),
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
            object.endpoint().unwrap().as_str(),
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
            .body(br#"{"code":400,"message":"fixture response","apiError":7}"#.to_vec())
            .unwrap();
        let result = inspection_result(&response);
        assert_eq!(result["status"], 400);
        assert_eq!(result["encoding"], "json");
        assert_eq!(result["body"]["apiError"], 7);
        assert_eq!(
            result["headers"],
            json!([["content-type", "application/json"]])
        );
    }
}

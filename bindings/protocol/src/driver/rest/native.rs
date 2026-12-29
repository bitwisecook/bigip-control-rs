// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::time::SystemTime;

use crate::ReadError;
use base64::Engine as _;
use bigip_control::{Call, Kind, managed::InventoryRequest};
use bigip_driver_rest::{
    RestDriver,
    routes::{EndpointPath, InspectMethod},
};
use bigip_transport::{HttpExchange, HttpReply};
use serde::Deserialize;
use serde_json::{Value, json};

use super::bind_route;
use crate::{
    Failure,
    adaptor::{operations::rest_read_failure, session::Session},
    driver::pinned_rest::read_pinned,
};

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

pub(crate) fn inspect(input: Value, transport: impl HttpExchange) -> Result<Value, Failure> {
    let input: InspectInput = serde_json::from_value(input)?;
    let endpoint = bind_route(&input.route, &input.parameters, &input.query)?;
    let driver = RestDriver::new(transport);
    let call = Call::new();
    let identity = driver
        .appliance_identity(&call)
        .map_err(rest_read_failure)?;
    let response = driver
        .inspect_pinned(&call, &identity, &endpoint, input.method)
        .map_err(rest_read_failure)?;
    Ok(inspection_result(&response))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryInput {
    authority: String,
    kind: String,
    partition: String,
    #[serde(default)]
    fields: BTreeSet<String>,
    page_size: NonZeroUsize,
    max_rows: NonZeroUsize,
}

pub(crate) fn inventory(
    input: Value,
    transport: impl HttpExchange + 'static,
) -> Result<Value, Failure> {
    let input: InventoryInput = serde_json::from_value(input)?;
    let selection = InventoryRequest {
        authority: input.authority,
        kind: Kind::new(&input.kind),
        partition: input.partition,
        fields: input.fields,
        page_size: input.page_size,
        max_rows: input.max_rows,
    };
    let inventory = Session::over(transport)
        .and_then(|session| session.rest_inventory(&selection))
        .map_err(|error| rest_read_failure(error.into()))?;
    let millis = inventory
        .read_at
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis());
    Ok(json!({
        "authority": inventory.authority,
        "member": inventory.identity.member,
        "version": inventory.identity.version,
        "build": inventory.identity.build,
        "read_at_ms": millis,
        "observations": inventory.observations.iter().map(crate::observation::observation_out).collect::<Vec<_>>(),
    }))
}

/// Inspects the route over the original native REST session.
/// # Errors
/// The session must use direct REST. Transport and peer changes are reported.
pub fn inspect_session(
    session: &Session,
    endpoint: &EndpointPath,
    method: InspectMethod,
) -> Result<HttpReply, ReadError> {
    read_pinned(
        session,
        "route inspection",
        endpoint.as_str(),
        |wire, identity, call| {
            RestDriver::new(wire).inspect_pinned(call, identity, endpoint, method)
        },
    )
}

fn inspection_result(response: &HttpReply) -> Value {
    let (encoding, body) = if let Ok(value) = serde_json::from_slice::<Value>(&response.body) {
        ("json", value)
    } else if let Ok(value) = std::str::from_utf8(&response.body) {
        ("text", json!(value))
    } else {
        (
            "base64",
            json!(base64::engine::general_purpose::STANDARD.encode(&response.body)),
        )
    };
    let mut result = json!({
        "status": response.status, "headers": response.headers, "encoding": encoding, "body": body
    });
    if encoding != "base64" && !response.body.is_empty() {
        result["body_base64"] =
            json!(base64::engine::general_purpose::STANDARD.encode(&response.body));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Code, invoke_value_over};
    use bigip_control::http::Uri;
    use bigip_transport::HttpRequest;
    use std::sync::{Arc, Mutex};

    struct Peer {
        requests: Arc<Mutex<Vec<String>>>,
        changes: bool,
    }

    impl HttpExchange for Peer {
        fn exchange(
            &self,
            _: &bigip_control::Call,
            request: &HttpRequest,
        ) -> Result<HttpReply, bigip_control::Problem> {
            let uri: Uri = request.path.parse().unwrap();
            let mut requests = self.requests.lock().unwrap();
            let path = uri.path();
            requests.push(path.into());
            let document = match path {
                "/mgmt/tm/sys/version" => json!({"entries": {"version": {"nestedStats": {
                    "entries": {"Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.5"}}
                }}}}),
                "/mgmt/tm/cm/device" => {
                    let member = if self.changes && requests.len() == 5 {
                        "west"
                    } else {
                        "east"
                    };
                    json!({"items": [{"selfDevice": true, "machineId": member}]})
                }
                "/mgmt/tm/gtm/wideip" => {
                    assert_eq!(request.method, "OPTIONS");
                    assert_eq!(request.header_value("Accept"), Some("*/*"));
                    return Ok(HttpReply {
                        status: 404,
                        headers: vec![
                            ("x-note".into(), "café".into()),
                            ("x-note".into(), "again".into()),
                        ],
                        body: br#"  {"code": 404, "apiError": 7}  "#.to_vec(),
                    });
                }
                _ => panic!("unexpected path: {path}"),
            };
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: document.to_string().into_bytes(),
            })
        }
    }

    #[test]
    fn inspection_preserves_the_native_reply_only_while_the_peer_matches() {
        for changes in [false, true] {
            let requests = Arc::new(Mutex::new(Vec::new()));
            let result = invoke_value_over(
                "rest_inspect",
                json!({"method": "OPTIONS", "route": "/mgmt/tm/gtm/wideip"}),
                Peer {
                    requests: requests.clone(),
                    changes,
                },
            );
            assert_eq!(
                requests.lock().unwrap().as_slice(),
                [
                    "/mgmt/tm/sys/version",
                    "/mgmt/tm/cm/device",
                    "/mgmt/tm/gtm/wideip",
                    "/mgmt/tm/sys/version",
                    "/mgmt/tm/cm/device",
                ]
            );
            if changes {
                assert_eq!(result.unwrap_err().code, Code::WrongDevice);
            } else {
                let reply = result.unwrap();
                assert_eq!(reply["status"], 404);
                assert_eq!(reply["encoding"], "json");
                assert_eq!(
                    reply["headers"],
                    json!([["x-note", "café"], ["x-note", "again"]])
                );
                assert_eq!(reply["body"]["apiError"], 7);
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(reply["body_base64"].as_str().unwrap())
                    .unwrap();
                assert_eq!(bytes, br#"  {"code": 404, "apiError": 7}  "#);
            }
        }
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
    fn inspect_rejects_mutations_and_uncatalogued_routes_without_a_request() {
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
            let requests = Arc::new(Mutex::new(Vec::new()));
            let peer = Peer {
                requests: requests.clone(),
                changes: false,
            };
            let failure = invoke_value_over("rest_inspect", input, peer).unwrap_err();
            assert_eq!(failure.code, Code::InvalidRequest);
            assert!(requests.lock().unwrap().is_empty());
        }
    }
}

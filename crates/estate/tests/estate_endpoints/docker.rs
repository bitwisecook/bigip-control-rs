// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::endpoints::docker::{Client, LocalBridge, Observation, Request};
use serde_json::Value;

use super::{
    Coverage, Health, Profile, Query, ReadError, SourceError, Time, Visibility, json, query,
    read_with,
};

const NETWORK: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

struct Api(Option<Observation>);

impl Client for Api {
    fn inspect(&mut self, request: &Request<'_>) -> Result<Observation, SourceError> {
        assert_eq!(request.engine, "fixture-engine");
        assert_eq!(request.network, NETWORK);
        Ok(self.0.take().unwrap())
    }
}

fn selection() -> Query {
    let mut query = query(Profile::Docker, &["engine", "network"], "east");
    query.scope.insert("network".into(), NETWORK.into());
    query.selector = json!({"space": "east"});
    query.required_ready = 0;
    query
}

fn bridge(visibility: Visibility, body: Vec<u8>) -> LocalBridge<Api> {
    LocalBridge::new(Api(Some(Observation {
        inspection: body,
        visibility,
        valid_until: Time(20),
    })))
}

fn endpoint(address: &str, id: &str) -> Value {
    json!({"EndpointID": id.repeat(64), "IPv4Address": address, "IPv6Address": ""})
}

fn network(containers: &Value) -> Value {
    json!({"Id": NETWORK, "Scope": "local", "Driver": "bridge", "ConfigOnly": false, "Containers": containers})
}

#[test]
fn a_local_bridge_preserves_reattachment_identity_and_never_claims_health() {
    let selected = selection();
    let first = network(&json!({
        "a".repeat(64): endpoint("10.42.1.4/24", "1"),
        "b".repeat(64): endpoint("10.42.1.5/24", "2"),
    }));
    let first = read_with(
        &selected,
        &mut bridge(Visibility::Complete, first.to_string().into_bytes()),
        1,
    )
    .unwrap();
    assert_eq!(first.members.len(), 2);
    let previous = first.members.first_key_value().unwrap();
    assert_eq!(previous.1.health, Health::Unknown);
    assert_eq!(previous.0.port, 8080);
    let revised = network(&json!({"a".repeat(64): endpoint("10.42.1.4/24", "3")}));
    let partial = read_with(
        &selected,
        &mut bridge(Visibility::Filtered, revised.to_string().into_bytes()),
        1,
    )
    .unwrap();
    assert_eq!(partial.coverage, Coverage::Partial);
    assert!(!partial.permits_removal(&first, None, &selected, Time(12)));
    let current = read_with(
        &selected,
        &mut bridge(Visibility::Complete, revised.to_string().into_bytes()),
        1,
    )
    .unwrap();
    assert!(current.permits_removal(&first, None, &selected, Time(12)));
    let replaced = current.members.first_key_value().unwrap();
    assert_eq!(previous.0, replaced.0);
    assert_ne!(previous.1.identities, replaced.1.identities);
}

#[test]
fn a_foreign_missing_or_ambiguous_network_cannot_prove_absence() {
    let selected = selection();
    let mut foreign = network(&json!({}));
    foreign["Id"] = json!("f".repeat(64));
    assert!(matches!(
        read_with(
            &selected,
            &mut bridge(Visibility::Complete, foreign.to_string().into_bytes()),
            1
        ),
        Err(ReadError::Source(SourceError::Denied))
    ));
    let mut missing = network(&json!({}));
    missing.as_object_mut().unwrap().remove("Containers");
    let duplicate_socket = network(&json!({
        "a".repeat(64): endpoint("10.42.1.4/24", "1"),
        "b".repeat(64): endpoint("10.42.1.4/24", "2"),
    }));
    let duplicate_entry = format!("\"{}\":{}", "a".repeat(64), endpoint("10.42.1.4/24", "1"));
    let repeated_key = network(&json!({})).to_string().replace(
        "\"Containers\":{}",
        &format!("\"Containers\":{{{duplicate_entry},{duplicate_entry}}}"),
    );
    for body in [
        missing.to_string(),
        duplicate_socket.to_string(),
        repeated_key,
    ] {
        assert!(matches!(
            read_with(
                &selected,
                &mut bridge(Visibility::Complete, body.into_bytes()),
                1
            ),
            Err(ReadError::Source(SourceError::Unsupported))
        ));
    }
}

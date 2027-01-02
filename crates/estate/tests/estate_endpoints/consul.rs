// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_estate::endpoints::consul::{Client, ConsulHealth, Observation, Request};

use super::{
    Coverage, Health, Profile, Query, ReadError, SourceError, Time, Visibility, json, query,
    read_with,
};

struct Api(Option<Observation>);

impl Client for Api {
    fn observe(&mut self, request: &Request<'_>) -> Result<Observation, SourceError> {
        assert_eq!(request.instance, "fixture-instance");
        assert_eq!(request.datacentre, "fixture-datacentre");
        assert_eq!(request.service, "fixture-service");
        Ok(self.0.take().unwrap())
    }
}

fn selection() -> Query {
    let mut selected = query(
        Profile::Consul,
        &["instance", "datacentre", "service"],
        "east",
    );
    selected.selector = json!({"space": "east", "tags": ["public"]});
    selected
}

fn health(address: &str, host: u8, status: &str, tags: &[&str]) -> serde_json::Value {
    json!({
        "Node": {"ID": format!("node-{host}"), "Datacenter": "fixture-datacentre", "Address": format!("10.42.1.{host}")},
        "Service": {"ID": "shop", "Service": "fixture-service", "CreateIndex": 31, "Address": address, "Port": 8080, "Tags": tags},
        "Checks": [{"ServiceID": "shop", "Status": status}],
    })
}

fn source(index: u64, visibility: Visibility, members: serde_json::Value) -> ConsulHealth<Api> {
    ConsulHealth::new(Api(Some(Observation {
        members,
        index,
        visibility,
        valid_until: Time(20),
    })))
}

#[test]
fn consul_preserves_health_and_identity_and_rejects_acl_limited_removal() {
    let selected = selection();
    let first = read_with(
        &selected,
        &mut source(
            43,
            Visibility::Complete,
            json!([
                health("10.42.1.3", 3, "passing", &["public"]),
                health("10.42.1.4", 4, "critical", &["public"]),
                health("10.42.1.5", 5, "passing", &["private"]),
            ]),
        ),
        1,
    )
    .unwrap();
    assert_eq!(first.members.len(), 2);
    assert_eq!(
        first.members.first_key_value().unwrap().1.health,
        Health::Ready
    );
    assert_eq!(
        first.members.last_key_value().unwrap().1.health,
        Health::Unhealthy
    );
    let partial = read_with(
        &selected,
        &mut source(
            44,
            Visibility::Filtered,
            json!([health("10.42.1.3", 3, "passing", &["public"]),]),
        ),
        1,
    )
    .unwrap();
    assert_eq!(partial.coverage, Coverage::Partial);
    assert!(!partial.permits_removal(&first, None, &selected, Time(12)));
    let stale = read_with(
        &selected,
        &mut source(
            42,
            Visibility::Complete,
            json!([health("10.42.1.3", 3, "passing", &["public"]),]),
        ),
        1,
    )
    .unwrap();
    assert!(!stale.permits_removal(&first, None, &selected, Time(12)));
    let complete = read_with(
        &selected,
        &mut source(
            45,
            Visibility::Complete,
            json!([health("10.42.1.3", 3, "passing", &["public"]),]),
        ),
        1,
    )
    .unwrap();
    assert!(complete.permits_removal(&first, None, &selected, Time(12)));
}

#[test]
fn consul_node_address_requires_explicit_fallback_and_a_matching_datacentre() {
    let mut selected = selection();
    let entry = health("", 3, "passing", &["public"]);
    assert!(matches!(
        read_with(
            &selected,
            &mut source(43, Visibility::Complete, json!([entry])),
            1
        ),
        Err(ReadError::Source(SourceError::Unsupported))
    ));
    selected.selector["allow_node_address"] = json!(true);
    let accepted = read_with(
        &selected,
        &mut source(43, Visibility::Complete, json!([entry])),
        1,
    )
    .unwrap();
    assert!(accepted.ready(&selected, Time(12)));
    let mut foreign = entry;
    foreign["Node"]["Datacenter"] = json!("other");
    assert!(matches!(
        read_with(
            &selected,
            &mut source(43, Visibility::Complete, json!([foreign])),
            1
        ),
        Err(ReadError::Source(SourceError::Denied))
    ));
}

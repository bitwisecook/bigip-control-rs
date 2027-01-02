// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{cell::RefCell, rc::Rc};

use bigip_estate::endpoints::netbox::{Client, ExplicitService, Object, Selection};
use serde_json::Value;

use super::{
    Coverage, Health, Profile, Query, ReadError, SourceError, Time, Visibility, json, query,
    read_with,
};

type Reply = (Object, Value);

struct Api {
    calls: Rc<RefCell<Vec<Object>>>,
    replies: std::collections::VecDeque<Reply>,
    visibility: Visibility,
}

impl Client for Api {
    fn authorize(&self, selection: &Selection) -> Result<(Visibility, Time), SourceError> {
        let expected = Selection {
            instance: "fixture-instance".into(),
            tenant: id(12),
            site: id(42),
            vrf: Some(id(9)),
            device: id(77),
            service: id(501),
        };
        if *selection != expected {
            return Err(SourceError::Denied);
        }
        Ok((self.visibility, Time(20)))
    }

    fn get(&mut self, object: Object) -> Result<Vec<u8>, SourceError> {
        self.calls.borrow_mut().push(object);
        let (expected, value) = self.replies.pop_front().unwrap();
        assert_eq!(object, expected);
        Ok(serde_json::to_vec(&value).unwrap())
    }
}

fn id(value: u64) -> std::num::NonZeroU64 {
    value.try_into().unwrap()
}

fn selection() -> Query {
    let mut query = query(Profile::NetBox, &["instance"], "east");
    query.scope.extend([
        ("tenant".into(), "12".into()),
        ("site".into(), "42".into()),
        ("vrf".into(), "9".into()),
    ]);
    query.selector = json!({"device": "77", "service": "501", "space": "east"});
    query.required_ready = 0;
    query
}

fn records() -> [Reply; 6] {
    let brief = |id, address| json!({"id":id,"address":address,"url":"https://unrelated.invalid/never-follow"});
    let address = |id, cidr, interface| {
        json!({
            "id": id, "address": cidr, "vrf": {"id": 9}, "tenant": {"id": 12},
            "assigned_object_type": "dcim.interface", "assigned_object_id": interface,
            "status": {"value": "active"}, "created": "2026-03-01T10:00:00Z", "last_updated": "2026-04-03T10:00:00Z"
        })
    };
    let interface =
        |id| json!({"id": id, "device": {"id": 77}, "last_updated": "2026-03-01T10:00:00Z"});
    [
        (
            Object::Device(id(77)),
            json!({"id":77,"site":{"id":42},"tenant":{"id":12},"last_updated":"2026-03-01T10:00:00Z"}),
        ),
        (
            Object::Service(id(501)),
            json!({"id":501,"parent_object_type":"dcim.device","parent_object_id":77,
            "created":"2026-03-01T10:00:00Z","last_updated":"2026-04-01T10:00:00Z",
            "port_mappings":["udp/53","tcp/8080"],"ipaddresses":[brief(41,"10.42.1.4/24"),brief(51,"10.42.1.5/24")]}),
        ),
        (Object::Address(id(41)), address(41, "10.42.1.4/24", 11)),
        (Object::Interface(id(11)), interface(11)),
        (Object::Address(id(51)), address(51, "10.42.1.5/24", 12)),
        (Object::Interface(id(12)), interface(12)),
    ]
}

fn reader(
    records: impl IntoIterator<Item = Reply>,
    visibility: Visibility,
) -> (ExplicitService<Api>, Rc<RefCell<Vec<Object>>>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    (
        ExplicitService::new(Api {
            calls: calls.clone(),
            replies: records.into_iter().collect(),
            visibility,
        }),
        calls,
    )
}

#[test]
fn a_bound_service_preserves_ids_and_normalizes_wire_order_without_inventing_health() {
    let mut second = records();
    second[1].1["ipaddresses"].as_array_mut().unwrap().reverse();
    second[1].1["port_mappings"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let (mut client, calls) = reader(records().into_iter().chain(second), Visibility::Complete);
    let selected = selection();
    let result = read_with(&selected, &mut client, 1).unwrap();
    assert!(result.ready(&selected, Time(12)));
    assert_eq!(calls.borrow().len(), 12);
    assert_eq!(result.members.len(), 2);
    for (socket, member) in result.members {
        assert_eq!(socket.port, 8080);
        assert_eq!(socket.route_domain, Some(11));
        assert_eq!(member.health, Health::Unknown);
        assert_eq!(member.identities.first().unwrap().id, "501");
    }
}

#[test]
fn scope_mismatch_stops_before_following_references_and_missing_bindings_are_not_absence() {
    let mut selected = selection();
    selected.selector["service"] = json!("502");
    let (mut client, calls) = reader([], Visibility::Complete);
    assert!(matches!(
        read_with(&selected, &mut client, 1),
        Err(ReadError::Source(SourceError::Denied))
    ));
    assert!(calls.borrow().is_empty());

    let selected = selection();
    let mut cross_scope = records();
    cross_scope[1].1["parent_object_id"] = json!(88);
    let (mut client, calls) = reader(cross_scope, Visibility::Complete);
    assert!(matches!(
        read_with(&selected, &mut client, 1),
        Err(ReadError::Source(SourceError::Denied))
    ));
    assert_eq!(calls.borrow().len(), 2);

    for bindings in [
        json!([]),
        json!([{"id":41,"address":"10.42.1.4/24"},{"id":41,"address":"10.42.1.4/24"}]),
    ] {
        let mut malformed = records();
        malformed[1].1["ipaddresses"] = bindings;
        let (mut client, calls) = reader(malformed, Visibility::Complete);
        assert!(matches!(
            read_with(&selected, &mut client, 1),
            Err(ReadError::Source(SourceError::Unsupported))
        ));
        assert_eq!(calls.borrow().len(), 2);
    }
}

#[test]
fn a_moving_or_filtered_service_cannot_qualify_the_endpoint_set() {
    let selected = selection();
    let mut after = records();
    after[2].1["last_updated"] = json!("2026-04-05T10:00:00Z");
    let (mut client, _) = reader(records().into_iter().chain(after), Visibility::Complete);
    assert!(matches!(
        read_with(&selected, &mut client, 1),
        Err(ReadError::Source(SourceError::Unavailable))
    ));

    let (mut client, _) = reader(records().into_iter().chain(records()), Visibility::Filtered);
    let result = read_with(&selected, &mut client, 1).unwrap();
    assert_eq!(result.coverage, Coverage::Partial);
    assert!(!result.ready(&selected, Time(12)));
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::VecDeque, num::NonZeroUsize, sync::Mutex};

use bigip_adaptor::{
    codec::rest::{InventoryRequest, ManagedReads},
    projection::Projected,
};
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::{FieldState, Kind, ObjectId, UnreadReason};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value, json};

const POOL: &str = "/Tenant/Apps/backend";
const ROUTE: &str = "/mgmt/tm/ltm/pool/~Tenant~Apps~backend?expandSubcollections=true";

#[derive(Default)]
struct Fixture {
    replies: Mutex<VecDeque<(u16, Value)>>,
    peer_changes: bool,
    inventory_requests: Mutex<Vec<String>>,
}

impl HttpExchange for Fixture {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        let (status, body) = match request.path.as_str() {
            "/mgmt/tm/sys/version" => (
                200,
                json!({"entries": {"version": {"nestedStats": {"entries": {
                    "Version": {"description": "21.1.0.1"}, "Build": {"description": "0.0.26"}
                }}}}}),
            ),
            "/mgmt/tm/cm/device" => {
                let member = if self.peer_changes && self.replies.lock().unwrap().is_empty() {
                    "west"
                } else {
                    "east"
                };
                (
                    200,
                    json!({"items": [{"selfDevice": true, "machineId": member}]}),
                )
            }
            ROUTE => self.replies.lock().unwrap().pop_front().unwrap(),
            path if path.starts_with("/mgmt/tm/ltm/pool?") => {
                self.inventory_requests.lock().unwrap().push(path.into());
                self.replies.lock().unwrap().pop_front().unwrap()
            }
            other => panic!("unexpected REST path: {other}"),
        };
        Ok(HttpReply {
            status,
            headers: Vec::new(),
            body: body.to_string().into_bytes(),
        })
    }
}

fn pool(generation: u64, members: Option<Value>) -> Value {
    let mut reply = json!({
        "kind": "tm:ltm:pool:poolstate", "fullPath": POOL, "generation": generation,
        "monitor": "min 1 of { /Common/tcp /Common/http }"
    });
    if let Some(members) = members {
        let mut reference = json!({
            "link": "https://localhost/mgmt/tm/ltm/pool/~Tenant~Apps~backend/members",
            "isSubcollection": true,
        });
        // Expanded empty lists omit the items field.
        if members
            .as_array()
            .is_some_and(|members| !members.is_empty())
        {
            reference["items"] = members;
        }
        reply["membersReference"] = reference;
    }
    reply
}

#[test]
fn combined_pool_projection_preserves_unresolved_endpoints_and_revision_evidence() {
    let members = json!([
        {"fullPath":"/Tenant/Apps/front:0","address":"2001:db8::1%0"},
        {"fullPath":"/Tenant/Apps/pending:443"},
        {"fullPath":"/Common/192.0.2.10%7:443"}
    ]);
    let changed_members = json!([{"fullPath":"/Tenant/Apps/pending:443"}]);
    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([
            (200, pool(15, Some(members.clone()))),
            (200, pool(15, Some(members.clone()))),
            (200, pool(16, Some(members))),
            (200, pool(15, Some(changed_members))),
        ])),
        ..Fixture::default()
    };
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let id = ObjectId::new("site", "ltm/pool", POOL);
    let fields = json!({"member_endpoints":null, "monitor_policy":null});
    let results: Vec<_> = (0..4)
        .map(|_| {
            let result = reader
                .observe(&call, Some("machineId:east"), &id, &fields)
                .unwrap();
            let Projected::Present { revision, value } = result else {
                panic!("unexpected pool projection: {result:?}");
            };
            (revision, value)
        })
        .collect();
    assert_eq!(
        results[0].1,
        json!({
            "member_endpoints":[
                {"name":"/Common/192.0.2.10%7:443","endpoint":"/Common/192.0.2.10%7:443"},
                {"name":"/Tenant/Apps/front:0","endpoint":"/Tenant/Apps/[2001:db8::1%0]:0"},
                {"name":"/Tenant/Apps/pending:443","endpoint":null}
            ],
            "monitor_policy":{"mode":"at_least","minimum":1,"monitors":["/Common/tcp","/Common/http"]}
        })
    );
    assert!(
        results[0]
            .0
            .starts_with("machineId:east:21.1.0.1:0.0.26:15/")
    );
    assert_eq!(results[0], results[1]);
    assert_ne!(results[0].0, results[2].0);
    assert_ne!(results[0].0, results[3].0);
    assert!(fixture.replies.lock().unwrap().is_empty());
}

#[test]
fn expanded_empty_members_are_distinct_from_unavailable_or_ambiguous_members() {
    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([
            (200, pool(1, Some(json!([])))),
            (200, pool(1, None)),
            (200, pool(1, Some(json!([{"name":"only-short-name:443"}])))),
            (
                200,
                pool(
                    1,
                    Some(json!([
                        {"fullPath":"/Tenant/Apps/front:0"},
                        {"fullPath":"/Tenant/Apps/front:0"}
                    ])),
                ),
            ),
        ])),
        ..Fixture::default()
    };
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let id = ObjectId::new("site", "ltm/pool", POOL);
    let fields = json!({"members":null});
    assert!(matches!(
        reader.observe(&call, None, &id, &fields).unwrap(),
        Projected::Present { value, .. } if value == json!({"members":[]})
    ));
    for _ in 0..3 {
        assert!(matches!(
            reader.observe(&call, None, &id, &fields).unwrap(),
            Projected::Unknown
        ));
    }
    assert!(fixture.replies.lock().unwrap().is_empty());
}

#[test]
fn managed_rest_preserves_denial_and_discards_reads_after_a_peer_change() {
    let call = Call::new();
    let id = ObjectId::new("site", "ltm/pool", POOL);
    let fields = json!({"monitor_policy":null});
    let denial = json!({"code":403, "message":"Access Denied"});
    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([(403, denial)])),
        ..Fixture::default()
    };
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let error = reader.observe(&call, None, &id, &fields).unwrap_err();
    assert_eq!(error.class, Class::Denied);
    assert_eq!(error.delivery, Delivery::Answered);
    assert_eq!(error.native.text.as_deref(), Some("Access Denied"));

    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([(200, pool(1, None))])),
        peer_changes: true,
        ..Fixture::default()
    };
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let error = reader.observe(&call, None, &id, &fields).unwrap_err();
    assert_eq!(error.class, Class::Integrity);
    assert_eq!(error.code, "bigip.device.identity-changed");
    assert_eq!(error.delivery, Delivery::Answered);
}

fn inventory() -> InventoryRequest {
    InventoryRequest {
        authority: "site".into(),
        partition: "Tenant".into(),
        kind: Kind::new("ltm/pool"),
        fields: ["description".into()].into(),
        page_size: NonZeroUsize::new(2).unwrap(),
        max_rows: NonZeroUsize::new(3).unwrap(),
    }
}

fn collection(items: Value, total: usize) -> Value {
    let mut reply = json!({"kind": "tm:ltm:pool:poolcollectionstate", "totalItems": total});
    reply["items"] = items;
    reply
}

#[test]
fn inventory_projects_on_the_wire_and_preserves_a_missing_field() {
    let mut first = collection(
        json!([{
            "name": "backend", "partition": "Tenant", "fullPath": POOL, "description": "pool",
            "generation": 15, "monitor": "/Common/tcp"
        }]),
        2,
    );
    first["nextLink"] = json!("https://unrelated.invalid/more");
    let second = collection(
        json!([{
            "name": "other", "partition": "Tenant", "fullPath": "/Tenant/Apps/other", "generation": 7
        }]),
        2,
    );
    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([(200, first), (200, second)])),
        ..Fixture::default()
    };
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let result = reader.inventory(&call, &inventory()).unwrap();
    assert_eq!(result.identity.member, "machineId:east");
    assert_eq!(result.authority, "site");
    let [first, second] = result.observations.as_slice() else {
        panic!("expected two rows")
    };
    assert_eq!(first.key.name.as_deref(), Some(POOL));
    assert_eq!(first.provenance.revision, Some(15));
    assert!(!first.provenance.complete);
    assert_eq!(first.fields.len(), 1);
    assert_eq!(
        first.fields["description"].value(),
        Some(&bigip_object::Value::from("pool"))
    );
    assert_eq!(
        second.fields["description"],
        FieldState::Unread(UnreadReason::Unsupported)
    );
    let prefix = "/mgmt/tm/ltm/pool?%24select=description%2CfullPath%2Cgeneration%2Cname%2Cpartition&%24filter=partition%20eq%20Tenant";
    assert_eq!(
        *fixture.inventory_requests.lock().unwrap(),
        [
            format!("{prefix}&%24top=2&%24skip=0"),
            format!("{prefix}&%24top=2&%24skip=1")
        ]
    );
}

#[test]
fn inventory_rejects_an_out_of_scope_row_and_a_budget_overrun() {
    let wrong = collection(
        json!([{
            "name": "backend", "partition": "Tenant", "fullPath": "/Outside/backend"
        }]),
        1,
    );
    let over = collection(json!([]), 4);
    for (reply, code) in [
        (wrong, "bigip.inventory.reply"),
        (over, "bigip.inventory.budget"),
    ] {
        let fixture = Fixture {
            replies: Mutex::new(VecDeque::from([(200, reply)])),
            ..Fixture::default()
        };
        let call = Call::new();
        let reader = ManagedReads::connect(&call, &fixture).unwrap();
        let problem = reader.inventory(&call, &inventory()).unwrap_err();
        assert_eq!(problem.code, code);
        assert_eq!(fixture.inventory_requests.lock().unwrap().len(), 1);
    }
}

#[test]
fn inventory_rejects_a_repeated_identity_even_if_its_generation_changed() {
    let reply = |generation| {
        collection(
            json!([{
                "name": "backend", "partition": "Tenant", "fullPath": POOL, "generation": generation
            }]),
            2,
        )
    };
    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([(200, reply(12)), (200, reply(13))])),
        ..Fixture::default()
    };
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let problem = reader.inventory(&call, &inventory()).unwrap_err();
    assert_eq!(
        (problem.code.as_str(), problem.delivery),
        ("bigip.inventory.reply", Delivery::Answered)
    );
}

#[test]
fn inventory_rechecks_member_and_refuses_unqualified_projection_before_collection() {
    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([(200, collection(json!([]), 0))])),
        peer_changes: true,
        ..Fixture::default()
    };
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let mut request = inventory();
    request.fields = ["members".into()].into();
    assert_eq!(
        reader.inventory(&call, &request).unwrap_err().class,
        Class::Unsupported
    );
    assert!(fixture.inventory_requests.lock().unwrap().is_empty());
    assert_eq!(
        reader.inventory(&call, &inventory()).unwrap_err().code,
        "bigip.device.identity-changed"
    );
    assert_eq!(fixture.inventory_requests.lock().unwrap().len(), 1);
}

#[test]
fn identity_only_inventory_checks_exact_bound_without_inventing_coverage() {
    let response = |items| json!({"kind":"tm:ltm:pool:poolcollectionstate", "items":items});
    let row = |name| {
        json!({
            "name": name, "partition": "Tenant", "fullPath": format!("/Tenant/{name}"), "generation": 1
        })
    };
    let mut request = inventory();
    request.fields.clear();
    request.max_rows = NonZeroUsize::MIN;
    for (second, expected) in [
        (response(json!([])), None),
        (response(json!([row("b")])), Some("bigip.inventory.budget")),
    ] {
        let fixture = Fixture {
            replies: Mutex::new(VecDeque::from([
                (200, response(json!([row("a")]))),
                (200, second),
            ])),
            ..Fixture::default()
        };
        let call = Call::new();
        let reader = ManagedReads::connect(&call, &fixture).unwrap();
        let result = reader.inventory(&call, &request);
        if let Some(code) = expected {
            assert_eq!(result.unwrap_err().code, code);
        } else {
            let result = result.unwrap();
            assert_eq!(result.observations.len(), 1);
            assert!(result.observations[0].fields.is_empty());
            assert!(!result.observations[0].provenance.complete);
        }
        let paths = fixture.inventory_requests.lock().unwrap();
        assert_eq!(paths.len(), 2);
        assert!(paths[0].contains("%24select=fullPath%2Cgeneration%2Cname%2Cpartition&"));
        assert!(paths[0].ends_with("%24top=1&%24skip=0"));
        assert!(paths[1].ends_with("%24top=1&%24skip=1"));
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::VecDeque, sync::Mutex};

use bigip_adaptor::{codec::rest::ManagedReads, projection::Projected};
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::ObjectId;
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value, json};

const POOL: &str = "/Tenant/Apps/backend";
const ROUTE: &str = "/mgmt/tm/ltm/pool/~Tenant~Apps~backend?expandSubcollections=true";

#[derive(Default)]
struct Fixture {
    replies: Mutex<VecDeque<(u16, Value)>>,
    peer_changes: bool,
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
    };
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let error = reader.observe(&call, None, &id, &fields).unwrap_err();
    assert_eq!(error.class, Class::Integrity);
    assert_eq!(error.code, "bigip.device.identity-changed");
    assert_eq!(error.delivery, Delivery::Answered);
}

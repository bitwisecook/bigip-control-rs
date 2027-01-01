// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::VecDeque,
    num::NonZeroUsize,
    sync::{Arc, Mutex},
};

use bigip_adaptor::{
    codec::rest::{InventoryRequest, ManagedReads},
    inventory::{
        InventoryScope, ProjectedInventorySet, ProjectedSnapshot, Query, SearchCriterion,
        SearchQuery,
    },
    projection::Projected,
};
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::{FieldState, Kind, ObjectId, ObjectRef, Reason, UnreadReason};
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
            path if path.starts_with("/mgmt/tm/ltm/pool?")
                || path.starts_with("/mgmt/tm/ltm/virtual?") =>
            {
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
fn projected_rest_scans_and_relationships_share_a_discovery_revision() {
    const VIRTUAL: &str = "/Tenant/Apps/front";
    const DETACHED: &str = "/Tenant/Apps/other";
    let pools = collection(
        json!([{
            "name": "backend", "partition": "Tenant", "fullPath": POOL, "description": "checkout",
            "generation": 15
        }]),
        1,
    );
    let listeners = json!({
        "kind": "tm:ltm:virtual:virtualcollectionstate", "totalItems": 2, "items": [
            {"name": "front", "partition": "Tenant", "fullPath": VIRTUAL, "pool": POOL, "generation": 8},
            {"name": "other", "partition": "Tenant", "fullPath": DETACHED,
             "pool": "/Tenant/Apps/missing", "generation": 2}
        ]
    });
    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([(200, pools), (200, listeners)])),
        ..Fixture::default()
    };
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let pools = reader.inventory(&call, &inventory()).unwrap();
    let listeners = reader
        .inventory(
            &call,
            &InventoryRequest {
                kind: Kind::new("ltm/virtual"),
                fields: ["default-pool".into()].into(),
                ..inventory()
            },
        )
        .unwrap();
    let oldest = pools.read_at.min(listeners.read_at);
    let captured = ProjectedSnapshot::new(&call, [pools, listeners]).unwrap();
    let pinned = captured.snapshot();
    let query = |kind| Query {
        kind: Kind::new(kind),
        partition: Some("Tenant".into()),
        fields: None,
    };
    let pool_scan = pinned.scan(&call, query("ltm/pool")).unwrap();
    let listener_scan = captured
        .snapshot()
        .scan(&call, query("ltm/virtual"))
        .unwrap();
    let pool_page = pool_scan.page(&call, NonZeroUsize::MIN, None).unwrap();
    let listener_page = listener_scan.page(&call, NonZeroUsize::MIN, None).unwrap();
    assert_eq!(pool_page.revision, listener_page.revision);
    assert_eq!(pool_scan.read_at(), Some(oldest));
    assert!(!pool_scan.is_complete() && !listener_scan.is_complete());
    assert_eq!(captured.identity().member, "machineId:east");
    let front = ObjectRef::new(Kind::new("ltm/virtual"), VIRTUAL);
    let detached = ObjectRef::new(Kind::new("ltm/virtual"), DETACHED);
    assert_eq!(
        pinned.link(&front, "default-pool").unwrap().reference(),
        pool_page.rows[0].key()
    );
    assert_eq!(
        pinned.link(&detached, "default-pool").unwrap_err().reason,
        Reason::NotLoaded
    );
    assert_eq!(
        pinned.link(&front, "rules").unwrap_err().reason,
        Reason::NotLoaded
    );
    assert_eq!(pool_page.rows[0].provenance().revision, Some(15));
    assert_eq!(fixture.inventory_requests.lock().unwrap().len(), 2);
}

#[test]
fn inventory_snapshot_rejects_mixed_authorities_and_duplicate_keys() {
    let reply = collection(
        json!([{"name": "backend", "partition": "Tenant", "fullPath": POOL, "generation": 15}]),
        1,
    );
    let fixture = Fixture::default();
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let capture = || {
        fixture
            .replies
            .lock()
            .unwrap()
            .push_back((200, reply.clone()));
        reader.inventory(&call, &inventory()).unwrap()
    };
    let mut wrong_authority = capture();
    wrong_authority.authority = "another-site".into();
    let mut wrong_build = capture();
    wrong_build.identity.build = "another-build".into();
    let mut wrong_row = capture();
    wrong_row.observations[0].authority = "another-site".into();
    for (second, error) in [
        (wrong_authority, "bigip.inventory.authority"),
        (wrong_build, "bigip.device.identity-changed"),
        (wrong_row, "bigip.inventory.authority"),
        (capture(), "bigip.inventory.duplicate"),
    ] {
        let failure = ProjectedSnapshot::new(&call, [capture(), second]).unwrap_err();
        assert_eq!(failure.class, Class::Integrity);
        assert_eq!(failure.code, error);
    }
    let cancelled = Call::new();
    cancelled.cancel();
    assert_eq!(
        ProjectedSnapshot::new(&cancelled, [capture()])
            .unwrap_err()
            .class,
        Class::Cancelled
    );
}

fn scopes() -> (InventoryRequest, InventoryRequest) {
    (
        InventoryRequest {
            partition: "Shared".into(),
            ..inventory()
        },
        InventoryRequest {
            page_size: NonZeroUsize::new(3).unwrap(),
            ..inventory()
        },
    )
}

fn named_collection(partition: &str, rows: &[(&str, u64)]) -> (u16, Value) {
    let items = rows.iter().map(|(name, generation)| {
        json!({
            "name": name, "partition": partition, "fullPath": format!("/{partition}/Apps/{name}"),
            "description": name, "generation": generation
        })
    }).collect();
    (200, collection(Value::Array(items), rows.len()))
}

fn inventory_lifecycle_fixture() -> Fixture {
    let initial = [("backend", 15), ("other", 7)];
    Fixture {
        replies: Mutex::new(VecDeque::from([
            named_collection("Shared", &[("stable", 4)]),
            named_collection("Tenant", &initial),
            named_collection(
                "Tenant",
                &[("backend", 15), ("other", 7), ("scratch-old", 1)],
            ),
            named_collection(
                "Tenant",
                &[("backend", 15), ("other", 7), ("scratch-new", 2)],
            ),
            named_collection("Tenant", &initial),
        ])),
        ..Fixture::default()
    }
}

#[test]
fn scoped_inventory_refresh_handles_create_rename_and_delete_without_widening() {
    let fixture = inventory_lifecycle_fixture();
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let (shared, tenant) = scopes();
    let shared_scope = InventoryScope::from(&shared);
    let tenant_scope = InventoryScope::from(&tenant);
    let mut inventory = ProjectedInventorySet::capture(&call, &reader, [tenant, shared]).unwrap();
    let retained = inventory.projection(&shared_scope).unwrap();
    let retained_at = retained.read_at;
    let retained_rows = retained.observations.as_ptr();
    let original = inventory.snapshot(&call).unwrap();
    assert!(Arc::ptr_eq(&original, &inventory.snapshot(&call).unwrap()));
    let query = Query {
        kind: tenant_scope.kind.clone(),
        partition: Some(tenant_scope.partition.clone()),
        fields: None,
    };
    let search = SearchQuery {
        kind: Some(tenant_scope.kind.clone()),
        partition: Some(tenant_scope.partition.clone()),
        criteria: vec![SearchCriterion::Name {
            text: "scratch-".into(),
            max_edits: 0,
        }],
        fields: None,
    };
    let original_scan = original.snapshot().scan(&call, query.clone()).unwrap();
    let first = original_scan.page(&call, NonZeroUsize::MIN, None).unwrap();

    let mut old = Arc::clone(&original);
    for (old_name, new_name, generation) in [
        (None, Some("scratch-old"), 1),
        (Some("scratch-old"), Some("scratch-new"), 2),
        (Some("scratch-new"), None, 0),
    ] {
        inventory
            .refresh(
                &call,
                &reader,
                &[tenant_scope.clone(), tenant_scope.clone()],
            )
            .unwrap();
        let current = inventory.snapshot(&call).unwrap();
        let current = current.snapshot();
        assert_ne!(current.revision(), old.snapshot().revision());
        assert_eq!(current.revision(), inventory.revision());
        if let Some(name) = old_name {
            let removed = ObjectRef::new("ltm/pool", &format!("/Tenant/Apps/{name}"));
            assert!(current.view().observation(&removed).is_none());
            assert!(old.snapshot().view().observation(&removed).is_some());
        }
        if let Some(name) = new_name {
            let added = ObjectRef::new("ltm/pool", &format!("/Tenant/Apps/{name}"));
            assert_eq!(
                current
                    .view()
                    .observation(&added)
                    .unwrap()
                    .provenance
                    .revision,
                Some(generation)
            );
        }
        for (snapshot, expected) in [(old.snapshot(), old_name), (current.clone(), new_name)] {
            let found = snapshot.search(&call, search.clone()).unwrap();
            let page = found.page(&call, NonZeroUsize::MIN, None).unwrap();
            match expected {
                Some(name) => {
                    let expected = ObjectRef::new("ltm/pool", &format!("/Tenant/Apps/{name}"));
                    assert_eq!(page.rows.len(), 1);
                    assert_eq!(page.rows[0].key(), &expected);
                }
                None => assert!(page.rows.is_empty()),
            }
        }
        let scan = current.scan(&call, query.clone()).unwrap();
        assert!(!scan.is_complete());
        let refreshed_at = inventory.projection(&tenant_scope).unwrap().read_at;
        assert_eq!(scan.read_at(), Some(retained_at.min(refreshed_at)));
        assert_eq!(
            scan.page(&call, NonZeroUsize::MIN, first.next.as_ref())
                .unwrap_err()
                .class,
            Class::Stale
        );
        let retained = inventory.projection(&shared_scope).unwrap();
        assert_eq!(retained.read_at, retained_at);
        assert_eq!(retained.observations.as_ptr(), retained_rows);
        old = inventory.snapshot(&call).unwrap();
    }
    let requests = fixture.inventory_requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    assert!(requests[0].contains("%24filter=partition%20eq%20Shared"));
    assert!(requests[1..].iter().all(|target| {
        target.contains("%24filter=partition%20eq%20Tenant")
            && target.contains("%24select=description%2CfullPath%2Cgeneration%2Cname%2Cpartition")
    }));
}

#[test]
fn a_failed_multi_scope_refresh_keeps_the_previous_view_and_revision() {
    let fixture = Fixture {
        replies: Mutex::new(VecDeque::from([
            named_collection("Shared", &[("old", 1)]),
            named_collection("Tenant", &[("old", 1)]),
            named_collection("Shared", &[("new", 2)]),
            (403, json!({"message": "refused"})),
            named_collection("Shared", &[("new", 3)]),
            named_collection("Tenant", &[]),
        ])),
        ..Fixture::default()
    };
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let (shared, tenant) = scopes();
    let selection = [InventoryScope::from(&tenant), InventoryScope::from(&shared)];
    let mut set =
        ProjectedInventorySet::capture(&call, &reader, [shared.clone(), tenant.clone()]).unwrap();
    let original = set.snapshot(&call).unwrap();
    assert_eq!(
        set.refresh(&call, &reader, &selection).unwrap_err().class,
        Class::Denied
    );
    assert!(Arc::ptr_eq(&original, &set.snapshot(&call).unwrap()));
    assert_eq!(set.revision(), original.snapshot().revision());
    assert_eq!(
        set.projection(&selection[1]).unwrap().observations[0]
            .provenance
            .revision,
        Some(1)
    );

    let unknown = InventoryScope {
        partition: "Outside".into(),
        ..selection[0].clone()
    };
    assert_eq!(
        set.refresh(&call, &reader, &[selection[1].clone(), unknown])
            .unwrap_err()
            .code,
        "bigip.inventory.scope"
    );
    let wrong = ManagedReads::pinned(
        &fixture,
        bigip_call::DeviceIdentity {
            build: "different".into(),
            ..reader.identity().clone()
        },
    );
    assert_eq!(
        set.refresh(&call, &wrong, &selection).unwrap_err().code,
        "bigip.device.identity-changed"
    );
    let cancelled = Call::new();
    cancelled.cancel();
    assert_eq!(
        set.refresh(&cancelled, &reader, &selection)
            .unwrap_err()
            .class,
        Class::Cancelled
    );
    assert_eq!(
        set.snapshot(&cancelled).unwrap_err().class,
        Class::Cancelled
    );
    set.refresh(&call, &reader, &[]).unwrap();
    assert_eq!(fixture.inventory_requests.lock().unwrap().len(), 4);
    assert!(Arc::ptr_eq(&original, &set.snapshot(&call).unwrap()));

    set.refresh(&call, &reader, &selection).unwrap();
    assert_ne!(set.revision(), original.snapshot().revision());
    assert_eq!(
        set.projection(&InventoryScope::from(&tenant))
            .unwrap()
            .observations
            .as_slice(),
        &[]
    );
    assert_eq!(
        set.projection(&InventoryScope::from(&shared))
            .unwrap()
            .observations[0]
            .provenance
            .revision,
        Some(3)
    );
    assert_eq!(fixture.inventory_requests.lock().unwrap().len(), 6);
}

#[test]
fn a_refresh_plan_rejects_empty_repeated_or_mixed_authority_scopes_before_reading() {
    let fixture = Fixture::default();
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let (shared, tenant) = scopes();
    let other_authority = InventoryRequest {
        authority: "another-site".into(),
        ..shared
    };
    for (requests, code) in [
        (vec![], "bigip.inventory.scope"),
        (
            vec![tenant.clone(), tenant.clone()],
            "bigip.inventory.scope",
        ),
        (vec![tenant, other_authority], "bigip.inventory.authority"),
    ] {
        let problem = ProjectedInventorySet::capture(&call, &reader, requests).unwrap_err();
        assert_eq!(problem.code, code);
    }
    assert!(fixture.inventory_requests.lock().unwrap().is_empty());
}

#[test]
fn a_scoped_refresh_rechecks_the_running_member_before_publication() {
    let fixture = Fixture {
        peer_changes: true,
        replies: Mutex::new(VecDeque::from([
            named_collection("Tenant", &[("old", 1)]),
            named_collection("Tenant", &[("new", 2)]),
        ])),
        ..Fixture::default()
    };
    let call = Call::new();
    let reader = ManagedReads::connect(&call, &fixture).unwrap();
    let target = inventory();
    let scope = InventoryScope::from(&target);
    let mut set = ProjectedInventorySet::capture(&call, &reader, [target]).unwrap();
    let before = set.snapshot(&call).unwrap();
    let problem = set.refresh(&call, &reader, &[scope]).unwrap_err();
    assert_eq!(problem.code, "bigip.device.identity-changed");
    assert_eq!(problem.delivery, Delivery::Answered);
    assert!(Arc::ptr_eq(&before, &set.snapshot(&call).unwrap()));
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

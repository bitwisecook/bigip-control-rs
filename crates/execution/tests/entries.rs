// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Entries of an object: a create and a delete in one fenced transaction,
//! with recovery and an inverse that leaves the entries of others. No device
//! has qualified these routes, so the tests take the fresh preview of the
//! executor and not `qualify`, which refuses them.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions, Unit};
use bigip_adaptor::{Appliance, Bound, Preview, Writes};
use bigip_call::{Call, Problem};
use bigip_execution::{Claim, Executor, MemoryStore, RunRecord, RunState, Store, claims_against};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Change, Edit, FieldPath, Operation};
use bigip_transport_fixture::{Device, Point, gtm};
use serde_json::{Value as Json, json};

const POOL: &str = "/P/checkout";

struct NoStore;

impl Recorder for NoStore {
    fn receipt(&self, _attempt: &str, _receipt: &Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

fn appliance(device: &Device) -> Appliance {
    let codec = RestCodec::new(device.clone());
    let writes = Writes {
        transactions: Arc::new(codec.clone()),
        source: Arc::new(codec.clone()),
    };
    Appliance::new("east-a", Bound::Codec(Arc::new(codec)), Some(writes))
}

fn member(name: &str) -> ObjectRef {
    ObjectRef::new("ltm/pool", POOL).part("ltm/pool/members", name)
}

fn add(key: ObjectRef, fields: &[(&str, Value)]) -> Edit {
    Edit::Add {
        key,
        fields: fields
            .iter()
            .map(|(name, value)| ((*name).into(), value.clone()))
            .collect(),
    }
}

fn preview(device: &Device, edits: &[Edit]) -> Preview {
    let appliance = appliance(device);
    let mut keys: Vec<_> = edits.iter().map(|edit| edit.read_key().clone()).collect();
    keys.sort();
    keys.dedup();
    let view = appliance.load(&Call::new(), &keys).unwrap();
    appliance.preview(&view, edits)
}

/// Admits the edits as one run and drives it.
fn run(device: &Device, store: &MemoryStore, request: &str, edits: &[Edit]) -> RunRecord {
    let appliance = appliance(device);
    let call = Call::new();
    let planned = preview(device, edits);
    let unproven = "bigip.qualify.capability";
    assert!(planned.blockers.iter().all(|one| one.code == unproven));
    let fresh = appliance.refresh(&call, &planned, edits).unwrap();
    let executor = Executor::new(store, &appliance);
    let run = executor.admit(request, &fresh, edits).unwrap();
    executor.drive(&call, &run).unwrap()
}

/// The edits that undo a run, the last operation first.
fn inverse(record: &RunRecord) -> Vec<Edit> {
    let units = record
        .units
        .iter()
        .map(|unit| Unit::from_json(unit).unwrap());
    let units: Vec<_> = units.collect();
    units
        .iter()
        .rev()
        .flat_map(|unit| unit.each().collect::<Vec<_>>().into_iter().rev())
        .flat_map(Unit::inverse)
        .map(|op| match op.change {
            Change::Create(fields) => Edit::Restore {
                key: op.target,
                fields,
            },
            Change::Delete => Edit::Delete { key: op.target },
            Change::Set(value) => Edit::Set {
                path: FieldPath::new([
                    "members",
                    op.target.name.as_deref().unwrap(),
                    op.field.as_deref().unwrap(),
                ]),
                key: bigip_planner::root(&op.target).clone(),
                value,
            },
            other => panic!("{other:?}"),
        })
        .collect()
}

fn ratios(device: &Device) -> BTreeMap<String, i64> {
    let state = device.state();
    let members = &state.pools[POOL].members;
    members.iter().map(|(n, m)| (n.clone(), m.ratio)).collect()
}

fn writes(device: &Device) -> Vec<(String, String)> {
    let state = device.state();
    let log = state.log.iter().filter(|(method, _)| method != "GET");
    log.cloned().collect()
}

#[test]
fn a_member_is_added_and_removed_beside_the_others() {
    let device = Device::with_pool(POOL, &[("/P/web1:8443", 2), ("/P/web2:8443", 3)]);
    let store = MemoryStore::default();
    let edits = [
        add(member("/P/web3:8443"), &[("ratio", 5.into())]),
        Edit::Delete {
            key: member("/P/web1:8443"),
        },
        Edit::Set {
            key: ObjectRef::new("ltm/pool", POOL),
            path: FieldPath::new(["members", "/P/web2:8443", "ratio"]),
            value: 4.into(),
        },
    ];
    let planned = preview(&device, &edits);
    assert_eq!(planned.irreversible, vec![]);
    let units = planned.units_for_execution();
    assert_eq!(units.len(), 1);
    assert_eq!(
        units[0].footprint,
        ["web3", "web1", "web2"].map(|m| format!("{POOL}.members./P/{m}:8443"))
    );
    let record = run(&device, &store, "change", &edits);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    let after = [("/P/web2:8443".into(), 4), ("/P/web3:8443".into(), 5)];
    assert_eq!(ratios(&device), after.into());

    // Another writer adds a member. The inverse leaves it.
    device.state().pools.get_mut(POOL).unwrap().members.insert(
        "/P/other:80".into(),
        bigip_transport_fixture::Member {
            ratio: 9,
            session: "user-enabled".into(),
            generation: 1,
            other: serde_json::Map::new(),
        },
    );
    let record = run(&device, &store, "undo", &inverse(&record));
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    let before = [
        ("/P/other:80".into(), 9),
        ("/P/web1:8443".into(), 2),
        ("/P/web2:8443".into(), 3),
    ];
    assert_eq!(ratios(&device), before.into());
}

/// LAB-86: the device reports `monitor-enabled`, and refuses it in a write.
#[test]
fn a_member_of_a_pool_with_a_monitor_can_change_and_come_back() {
    let (one, two) = ("/P/web1:8443", "/P/web2:8443");
    let device = Device::with_pool(POOL, &[(one, 2), (two, 3)]);
    device.state().pools.get_mut(POOL).unwrap().monitored = true;
    let store = MemoryStore::default();
    let set = |field: &str, value: Value| Edit::Set {
        key: ObjectRef::new("ltm/pool", POOL),
        path: FieldPath::new(["members", one, field]),
        value,
    };
    let session = || device.state().pools[POOL].members[one].session.clone();
    let commit = |request: &str, edits: &[Edit]| {
        let record = run(&device, &store, request, edits);
        assert_eq!(record.state, RunState::Committed, "{record:#?}");
        record
    };
    commit("ratio", &[set("ratio", 5.into())]);
    assert_eq!(ratios(&device), [(one.into(), 5), (two.into(), 3)].into());

    let enabled = set("session", "user-enabled".into());
    assert_eq!(preview(&device, std::slice::from_ref(&enabled)).units, []);
    let disabled = commit("disable", &[set("session", "user-disabled".into())]);
    assert_eq!(session(), "user-disabled");
    commit("undo", &inverse(&disabled));
    assert_eq!(session(), "user-enabled");

    commit("disable-again", &[set("session", "user-disabled".into())]);
    commit("enable", &[enabled]);
    assert_eq!(session(), "user-enabled");

    let removed = commit("remove", &[Edit::Delete { key: member(one) }]);
    commit("restore", &inverse(&removed));
    assert_eq!(ratios(&device), [(one.into(), 5), (two.into(), 3)].into());
}

#[test]
fn a_change_of_one_member_keeps_each_other_setting_of_the_pool() {
    let (one, two) = ("/P/web1:8443", "/P/web2:8443");
    let device = Device::with_pool(POOL, &[(one, 2), (two, 3)]);
    let members = || device.state().pools[POOL].members.clone();
    for (name, more) in [
        (one, json!({"description": "first", "priorityGroup": 5})),
        (
            two,
            json!({"description": "second", "priorityGroup": 4, "monitor": "/Common/http", "connectionLimit": 9}),
        ),
    ] {
        let mut state = device.state();
        let pool = state.pools.get_mut(POOL).unwrap();
        pool.members.get_mut(name).unwrap().other = more.as_object().unwrap().clone();
    }
    let before = members();
    let store = MemoryStore::default();
    let edits =
        [("ratio", 8.into()), ("description", "new".into())].map(|(field, value)| Edit::Set {
            key: ObjectRef::new("ltm/pool", POOL),
            path: FieldPath::new(["members", one, field]),
            value,
        });
    let planned = preview(&device, &edits);
    assert_eq!(
        planned.units_for_execution()[0].footprint,
        [format!("{POOL}.members.{one}")]
    );
    let changed = run(&device, &store, "change", &edits);
    assert_eq!(changed.state, RunState::Committed, "{changed:#?}");
    let after = members();
    assert_eq!(after[two], before[two]);
    assert_eq!(after[one].ratio, 8);
    assert_eq!(
        json!(after[one].other),
        json!({"description": "new", "priorityGroup": 5})
    );
    let undone = run(&device, &store, "undo", &inverse(&changed));
    assert_eq!(undone.state, RunState::Committed, "{undone:#?}");
    for (name, member) in members() {
        assert_eq!(
            (member.ratio, &member.other),
            (before[&name].ratio, &before[&name].other)
        );
    }
}

#[test]
fn a_stored_write_of_the_whole_member_list_is_not_sent() {
    let device = Device::with_pool(POOL, &[("/P/web1:8443", 2)]);
    let codec = RestCodec::new(device.clone());
    let edit = Edit::Set {
        key: ObjectRef::new("ltm/pool", POOL),
        path: FieldPath::new(["members", "/P/web1:8443", "ratio"]),
        value: 8.into(),
    };
    let mut unit = preview(&device, &[edit]).units_for_execution()[0].clone();
    unit.route = bigip_adaptor::codec::rest::ROUTE.into();
    let outcome = codec.submit(&Call::new(), &unit, "run", "run.1", &NoStore);
    assert!(
        matches!(
            &outcome,
            Outcome::NotCommitted {
                proof: Proof::NotSent,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(writes(&device), []);
}

#[test]
fn an_entry_that_exists_is_not_written_and_an_absent_one_is_not_removed() {
    let device = Device::with_pool(POOL, &[("/P/web1:8443", 2)]);
    let same = Edit::Converge {
        key: member("/P/web1:8443"),
        desired: [("ratio".into(), bigip_planner::Desired::Value(2.into()))].into(),
        managed: ["ratio".into()].into(),
    };
    let gone = Edit::Delete {
        key: member("/P/web9:8443"),
    };
    let planned = preview(&device, &[same, gone]);
    assert_eq!(planned.blockers, vec![]);
    assert_eq!(planned.units, vec![]);
    let again = preview(&device, &[add(member("/P/web1:8443"), &[])]);
    assert_eq!(again.blockers[0].code, "bigip.preview.exists");
    // An entry of an object that nothing makes has no place.
    let lost = ObjectRef::new("ltm/pool", "/P/none").part("ltm/pool/members", "/P/web1:80");
    let planned = preview(&device, &[add(lost, &[])]);
    assert_eq!(planned.blockers[0].code, "bigip.preview.absent");
    assert_eq!(writes(&device), []);
}

#[test]
fn a_new_pool_takes_its_members_and_its_inverse_removes_all() {
    let device = Device::with_pool("/P/shared", &[]);
    let store = MemoryStore::default();
    let edits = [
        add(ObjectRef::new("ltm/pool", POOL), &[]),
        add(member("/P/web1:8443"), &[("ratio", 2.into())]),
        add(member("/P/web2:8443"), &[]),
    ];
    let record = run(&device, &store, "create", &edits);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    let members = [("/P/web1:8443".into(), 2), ("/P/web2:8443".into(), 1)];
    assert_eq!(ratios(&device), members.into());
    let undo = inverse(&record);
    assert_eq!(preview(&device, &undo).irreversible, vec![]);

    // The delete also takes a member of another writer. The plan shows it, and
    // can give it back.
    let fields = json!({"name": "/P/other:80"});
    let mut state = device.state();
    let pool = state.pools.get_mut(POOL).unwrap();
    let kept = pool.members.clone();
    let mut other = kept["/P/web1:8443"].clone();
    other.ratio = 7;
    pool.members
        .insert(fields["name"].as_str().unwrap().into(), other);
    drop(state);
    let wider = preview(&device, &undo);
    assert_eq!(wider.irreversible, vec![]);
    let gone = |op: &Operation| op.target == member("/P/other:80") && op.change == Change::Delete;
    assert!(wider.units_for_execution()[0].operations.iter().any(gone));
    device.state().pools.get_mut(POOL).unwrap().members = kept;
    let record = run(&device, &store, "undo", &undo);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert!(!device.state().pools.contains_key(POOL));
}

#[test]
fn a_lost_reply_settles_by_the_fence_and_sends_nothing_again() {
    for (point, committed) in [(Point::AfterApply, true), (Point::BeforeSend, false)] {
        let device = Device::with_pool(POOL, &[("/P/web1:8443", 2)]);
        let store = MemoryStore::default();
        let edits = [add(member("/P/web2:8443"), &[("ratio", 5.into())])];
        device.fault_at("PATCH", "/mgmt/tm/transaction/", point);
        let first = run(&device, &store, "lost", &edits);
        let sent = |device: &Device| {
            let log = writes(device);
            log.iter().filter(|(_, p)| p.ends_with("/members")).count()
        };
        assert_eq!(sent(&device), 1);
        device.clear_faults();
        let appliance = appliance(&device);
        let executor = Executor::new(&store, &appliance);
        if committed {
            assert_eq!(first.state, RunState::InDoubt);
            let settled = executor
                .drive(&Call::new(), &bigip_call::RunRef(first.id))
                .unwrap();
            assert_eq!(settled.state, RunState::Committed, "{settled:#?}");
            assert_eq!(ratios(&device)["/P/web2:8443"], 5);
        } else {
            assert_ne!(first.state, RunState::Committed);
            assert!(!ratios(&device).contains_key("/P/web2:8443"));
        }
        assert_eq!(sent(&device), 1, "{point:?}");
    }
}

#[test]
fn a_second_writer_of_the_same_entry_stops_the_run() {
    let device = Device::with_pool(POOL, &[("/P/web1:8443", 2)]);
    let store = MemoryStore::default();
    let edits = [add(member("/P/web2:8443"), &[("ratio", 5.into())])];
    let appliance = appliance(&device);
    let call = Call::new();
    let fresh = appliance
        .refresh(&call, &preview(&device, &edits), &edits)
        .unwrap();
    let executor = Executor::new(&store, &appliance);
    let admitted = executor.admit("late", &fresh, &edits).unwrap();
    let other = [add(member("/P/web2:8443"), &[("ratio", 7.into())])];
    let record = run(&device, &MemoryStore::default(), "other", &other);
    assert_eq!(record.state, RunState::Committed);
    let record = executor.drive(&call, &admitted).unwrap();
    assert_eq!(record.state, RunState::NotCommitted, "{record:#?}");
    assert_eq!(ratios(&device)["/P/web2:8443"], 7);
}

fn dns() -> Device {
    let device = Device::with_pool("/P/shared", &[]);
    let entry = |name: &str, extra: Json| {
        let mut entry = json!({"name": name, "fullPath": name, "enabled": true});
        for (field, value) in extra.as_object().unwrap() {
            entry[field] = value.clone();
        }
        entry
    };
    let servers = json!({"virtualServersReference": {"items": [
        entry("/P/a", json!({"destination": "192.0.2.1:80"})),
        entry("/P/b", json!({"destination": "192.0.2.2:80"})),
    ]}});
    let members = json!({"membersReference": {"items": [
        entry("/P/edge:/P/a", json!({"memberOrder": 0, "ratio": 1, "monitor": "default"})),
        entry("/P/edge:/P/b", json!({"memberOrder": 1, "ratio": 3})),
    ]}});
    let mut state = device.state();
    for (kind, name, fields) in [
        ("gtm/server", "/P/edge", servers),
        ("gtm/pool/a", "/P/answers", members),
    ] {
        let object = gtm::object(kind, name, 100, &fields);
        state
            .gtm
            .entry(kind.into())
            .or_default()
            .insert(name.into(), object);
    }
    drop(state);
    device
}

fn dns_member(name: &str) -> ObjectRef {
    ObjectRef::new("gtm/pool/a", "/P/answers").part("gtm/pool/a/members", name)
}

fn orders(device: &Device) -> Vec<(String, i64)> {
    let state = device.state();
    let items = &state.gtm["gtm/pool/a"]["/P/answers"]["membersReference"]["items"];
    let mut out: Vec<_> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            let name = m["name"].as_str().unwrap().to_owned();
            (name, m["memberOrder"].as_i64().unwrap())
        })
        .collect();
    out.sort_by_key(|(_, order)| *order);
    out
}

#[test]
fn a_dns_entry_and_its_pool_member_keep_the_order_of_the_others() {
    let device = dns();
    let store = MemoryStore::default();
    let entry = ObjectRef::new("gtm/server", "/P/edge").part("gtm/server/virtual-servers", "/P/c");
    let listener = add(entry, &[("destination", "192.0.2.3:80".into())]);
    let edits = [listener.clone(), add(dns_member("/P/edge:/P/c"), &[])];
    let record = run(&device, &store, "add", &edits);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    let all = |names: &[(&str, i64)]| -> Vec<(String, i64)> {
        names
            .iter()
            .map(|(n, o)| (format!("/P/edge:/P/{n}"), *o))
            .collect()
    };
    assert_eq!(orders(&device), all(&[("a", 0), ("b", 1), ("c", 2)]));
    let undo = run(&device, &store, "undo", &inverse(&record));
    assert_eq!(undo.state, RunState::Committed, "{undo:#?}");
    assert_eq!(orders(&device), all(&[("a", 0), ("b", 1)]));

    // The first member goes, and its inverse gives its place back.
    let first = [Edit::Delete {
        key: dns_member("/P/edge:/P/a"),
    }];
    let record = run(&device, &store, "remove", &first);
    assert_eq!(orders(&device), all(&[("b", 1)]));
    run(&device, &store, "restore", &inverse(&record));
    assert_eq!(orders(&device), all(&[("a", 0), ("b", 1)]));

    // A new member gets the place of another one, which moves up.
    let place = |name: &str| add(dns_member(name), &[("member-order", 1.into())]);
    let record = run(
        &device,
        &store,
        "insert",
        &[listener, place("/P/edge:/P/c")],
    );
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert_eq!(orders(&device), all(&[("a", 0), ("c", 1), ("b", 2)]));

    // The device does not say which of two new members comes first.
    let both = [place("/P/edge:/P/d"), place("/P/edge:/P/e")];
    let planned = preview(&device, &both);
    assert_eq!(planned.blockers[0].code, "bigip.preview.exists");
    assert!(planned.blockers[0].message.contains("member-order 1"));
}

/// BIG-IP takes `none` for the monitor of a DNS pool and keeps `default`. A
/// member keeps `none`, which REST writes as `/Common/none`.
#[test]
fn only_the_members_of_a_dns_pool_can_have_no_monitor() {
    let device = dns();
    let store = MemoryStore::default();
    let pool = ObjectRef::new("gtm/pool/a", "/P/answers");
    let set = |key: &ObjectRef, value: &str| Edit::Set {
        key: key.clone(),
        path: FieldPath::new(["monitor"]),
        value: value.into(),
    };
    let new = ObjectRef::new("gtm/pool/a", "/P/new");
    for edit in [set(&pool, "none"), add(new, &[("monitor", "none".into())])] {
        let blocked = preview(&device, &[edit]).blockers;
        assert_eq!(blocked[0].code, "bigip.preview.path");
        assert!(
            blocked[0]
                .message
                .ends_with("monitor none needs the form default")
        );
    }

    let commit = |name: &str, edits: &[Edit]| {
        let record = run(&device, &store, name, edits);
        assert_eq!(record.state, RunState::Committed, "{record:#?}");
        record
    };
    commit("pool", &[set(&pool, "/Common/tcp")]);
    commit("default", &[set(&pool, "default")]);

    let shown = |name: &str| {
        let state = device.state();
        let pool = &state.gtm["gtm/pool/a"]["/P/answers"];
        let items = pool["membersReference"]["items"].as_array().unwrap();
        let item = items.iter().find(|item| item["name"] == name);
        item.map(|item| item["monitor"].clone())
    };
    let name = "/P/edge:/P/a";
    let member = dns_member(name);
    let first = shown(name);
    let changed = commit("none", &[set(&member, "none")]);
    assert_eq!(shown(name), Some(json!("/Common/none")));
    let again = preview(&device, &[set(&member, "none")]);
    assert_eq!(again.units_for_execution().len(), 0);
    let removed = commit("remove", &[Edit::Delete { key: member }]);
    assert_eq!(shown(name), None);
    commit("restore", &inverse(&removed));
    assert_eq!(shown(name), Some(json!("/Common/none")));
    commit("undo", &inverse(&changed));
    assert_eq!(shown(name), first);
}

/// LAB-81: the reply of a new pool has `membersReference`, and the reply of a
/// server has the addresses of its devices one more time.
#[test]
fn a_new_dns_server_and_its_pool_can_be_reverted() {
    const DEVICES: &str = "gtm/server/devices";
    let device = dns();
    let store = MemoryStore::default();
    let server = ObjectRef::new("gtm/server", "/Common/new");
    let pool = ObjectRef::new("gtm/pool/a", "/P/new");
    let edge = server.clone().part(DEVICES, "edge-1");
    let edits = [
        add(server.clone(), &[]),
        add(edge.clone(), &[("addresses", "192.0.2.9".into())]),
        add(
            server.clone().part("gtm/server/virtual-servers", "web"),
            &[("destination", "192.0.2.3:80".into())],
        ),
        add(pool.clone(), &[]),
        add(pool.part("gtm/pool/a/members", "/Common/new:web"), &[]),
    ];
    let record = run(&device, &store, "new", &edits);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    let undo = inverse(&record);
    assert_eq!(preview(&device, &undo).irreversible, []);
    let record = run(&device, &store, "undo", &undo);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    let gone = |kind: &str, name: &str| !device.state().gtm[kind].contains_key(name);
    assert!(gone("gtm/server", "/Common/new") && gone("gtm/pool/a", "/P/new"));

    run(&device, &store, "again", &edits);
    device
        .state()
        .gtm
        .get_mut("gtm/server")
        .unwrap()
        .get_mut("/Common/new")
        .unwrap()["devicesReference"]["items"][0]["addresses"][0]["translation"] =
        json!("198.51.100.9");
    let change = Edit::Set {
        key: edge,
        path: FieldPath::new(["addresses"]),
        value: "192.0.2.10".into(),
    };
    let blocked = preview(&device, &[change]).blockers;
    assert_eq!(blocked.len(), 1, "a write would lose the translation");
}

#[test]
fn the_pools_of_a_wide_ip_are_written_in_order() {
    let device = Device::with_pool("/P/shared", &[]);
    device.add_wide_ip("/P/www.example.net", &[("/P/one", true), ("/P/two", true)]);
    let store = MemoryStore::default();
    let name = ObjectRef::new("gtm/wideip/a", "/P/www.example.net");
    let pool = |pool: &str| name.clone().part("gtm/wideip/a/pools", pool);
    let edits = [
        Edit::Delete {
            key: pool("/P/one"),
        },
        add(pool("/P/zero"), &[("order", 0.into()), ("ratio", 2.into())]),
    ];
    let footprint = &preview(&device, &edits).units_for_execution()[0]
        .footprint
        .clone();
    for name in ["/P/one", "/P/two", "/P/zero"] {
        let entry = format!("/P/www.example.net.pools.{name}");
        assert!(footprint.contains(&entry), "{footprint:?}");
    }
    let record = run(&device, &store, "swap", &edits);
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert_eq!(
        device.state().gtm["gtm/wideip/a"]["/P/www.example.net"]["pools"],
        json!([
            {"name": "/P/zero", "order": 0, "ratio": 2},
            {"name": "/P/two", "order": 1, "ratio": 1},
        ])
    );
    let record = run(&device, &store, "undo", &inverse(&record));
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    let state = device.state();
    let pools = &state.gtm["gtm/wideip/a"]["/P/www.example.net"]["pools"];
    assert_eq!(pools[0]["name"], "/P/one");
    assert_eq!(pools[1]["name"], "/P/two");
}

/// A wide IP closes the gap of a removed pool, so another pool has its place
/// when the inverse gives it back.
#[test]
fn a_removed_pool_of_a_wide_ip_comes_back_to_each_place() {
    let all = ["/P/a", "/P/b", "/P/c", "/P/d"];
    for gone in [
        &all[..1],
        &all[1..2],
        &all[3..],
        &all[..2],
        &[all[0], all[2]],
    ] {
        for with_new in [false, true] {
            let device = Device::with_pool("/P/shared", &[]);
            device.add_wide_ip("/P/www.example.net", &all.map(|pool| (pool, true)));
            let names = || -> Vec<(String, i64)> {
                let state = device.state();
                let pools = &state.gtm["gtm/wideip/a"]["/P/www.example.net"]["pools"];
                let pools = pools.as_array().unwrap().iter();
                pools
                    .map(|pool| {
                        let name = pool["name"].as_str().unwrap();
                        let name = name.rsplit('/').next().unwrap().to_owned();
                        (name, pool["order"].as_i64().unwrap())
                    })
                    .collect()
            };
            let before = names();
            let name = ObjectRef::new("gtm/wideip/a", "/P/www.example.net");
            let pool = |pool: &str| name.clone().part("gtm/wideip/a/pools", pool);
            let mut edits: Vec<_> = gone.iter().map(|p| Edit::Delete { key: pool(p) }).collect();
            if with_new {
                edits.push(add(pool("/P/new"), &[]));
            }
            let store = MemoryStore::default();
            let record = run(&device, &store, "remove", &edits);
            assert_eq!(record.state, RunState::Committed, "{record:#?}");
            assert_eq!(names().len(), 4 - gone.len() + usize::from(with_new));
            assert_eq!(names().last().unwrap().0 == "new", with_new);
            let undo = run(&device, &store, "revert-remove", &inverse(&record));
            assert_eq!(undo.state, RunState::Committed, "{gone:?}: {undo:#?}");
            assert_eq!(names(), before, "{gone:?} {with_new}");
        }
    }
}

#[test]
fn a_property_that_a_list_write_would_lose_stops_it() {
    for more in [json!({"appService": "/P/web.app/web"}), json!({"later": 5})] {
        let device = Device::with_pool("/P/shared", &[]);
        device.add_wide_ip("/P/www.example.net", &[("/P/one", true), ("/P/two", true)]);
        let mut state = device.state();
        let wide_ips = state.gtm.get_mut("gtm/wideip/a").unwrap();
        let entry = &mut wide_ips.get_mut("/P/www.example.net").unwrap()["pools"][1];
        entry
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        drop(state);
        let first = ObjectRef::new("gtm/wideip/a", "/P/www.example.net")
            .part("gtm/wideip/a/pools", "/P/one");
        let edit = Edit::Set {
            key: first,
            path: FieldPath::new(["ratio"]),
            value: 5.into(),
        };
        let planned = preview(&device, &[edit]);
        assert_eq!(planned.blockers.len(), 1, "{planned:#?}");
        let said = &planned.blockers[0].message;
        assert!(said.contains("would be lost"), "{said}");
        assert_eq!(planned.units, []);
    }
}

#[test]
fn the_entries_of_a_dns_pool_are_qualified_for_one_build() {
    let device = Device::with_pool(POOL, &[("/P/web1:8443", 2)]);
    let edits = [add(member("/P/web2:8443"), &[])];
    appliance(&device)
        .qualify(&Call::new(), &preview(&device, &edits), &edits)
        .unwrap();

    let device = dns();
    let edits = [Edit::Delete {
        key: dns_member("/P/edge:/P/a"),
    }];
    appliance(&device)
        .qualify(&Call::new(), &preview(&device, &edits), &edits)
        .unwrap();
    // The lab proved these for one build.
    let device = dns();
    device.state().replies.insert(
        "/mgmt/tm/sys/version".into(),
        json!({"entries": {"0": {"nestedStats": {"entries": {
            "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.9"}
        }}}}}),
    );
    let planned = preview(&device, &edits);
    let refused = appliance(&device)
        .qualify(&Call::new(), &planned, &edits)
        .unwrap_err();
    assert_eq!(refused.code, "bigip.qualify.capability");
    assert!(refused.message.contains("remove-part of gtm/pool/a"));
    assert_eq!(writes(&device), []);
}

fn claim(key: &ObjectRef, owner: &str) -> Claim {
    Claim {
        authority: "east-a".into(),
        key: bigip_adaptor::port::key_json(key),
        owner: owner.into(),
        managed: vec![],
        revision: None,
        digest: String::new(),
        actor: owner.into(),
        approval: "test".into(),
        at: 0,
        creation: None,
    }
}

#[test]
fn a_claim_of_an_entry_stops_each_edit_that_reaches_it() {
    let store = MemoryStore::default();
    let pool = ObjectRef::new("ltm/pool", POOL);
    let ours = member("/P/web1:8443");
    store.put_claim(&claim(&ours, "payments"), None).unwrap();
    let ratio = |name: &str| Edit::Set {
        key: pool.clone(),
        path: FieldPath::new(["members", name, "ratio"]),
        value: 2.into(),
    };
    let mode = Edit::Set {
        key: pool.clone(),
        path: FieldPath::new(["load-balancing-mode"]),
        value: "ratio-member".into(),
    };
    let delete = |key: &ObjectRef| Edit::Delete { key: key.clone() };
    let against = |edit: Edit, owner: &str| {
        let found = claims_against(&store, "east-a", &[edit], Some(owner), None).unwrap();
        found.into_iter().map(|p| p.code).collect::<Vec<_>>()
    };
    let other = ["bigip.ownership.other"];
    for edit in [delete(&ours), delete(&pool), ratio("/P/web1:8443")] {
        assert_eq!(against(edit.clone(), "search"), other, "{edit:?}");
        assert_eq!(against(edit, "payments"), [""; 0]);
    }
    for edit in [delete(&member("/P/web2:8443")), ratio("/P/web2:8443"), mode] {
        assert_eq!(against(edit.clone(), "search"), [""; 0], "{edit:?}");
    }
    let required = Edit::RequirePresent { key: ours.clone() };
    assert_eq!(against(required, "search"), [""; 0]);

    // A claim on the pool includes each entry in it.
    store.put_claim(&claim(&pool, "search"), None).unwrap();
    assert_eq!(against(delete(&member("/P/web2:8443")), "payments"), other);
}

#[test]
fn a_claimed_tenant_keeps_each_other_change_out_of_its_partition() {
    let store = MemoryStore::default();
    let tenant = |name: &str| bigip_planner::as3::key(name).unwrap();
    let delete = |kind: &str, name: &str| Edit::Delete {
        key: ObjectRef::new(kind, name),
    };
    let request = |name: &str| {
        let request = bigip_planner::as3::Request {
            action: bigip_planner::as3::Action::Remove,
            review: None,
        };
        request.edit(tenant(name))
    };
    let against = |edit: Edit, owner: &str| {
        let found = claims_against(&store, "east-a", &[edit], Some(owner), None).unwrap();
        found.into_iter().map(|p| p.code).collect::<Vec<_>>()
    };
    let other = ["bigip.ownership.other"];
    let claims = [
        claim(&tenant("P"), "payments"),
        claim(&ObjectRef::new("ltm/pool", "/Q/web"), "payments"),
    ];
    for one in &claims {
        store.put_claim(one, None).unwrap();
    }
    for edit in [
        delete("ltm/pool", "/P/web"),
        delete("ltm/virtual", "/P/app/web"),
        delete("sys/folder", "/P/app"),
        delete("auth/partition", "P"),
    ] {
        assert_eq!(against(edit.clone(), "search"), other, "{edit:?}");
        assert_eq!(against(edit.clone(), "payments"), other, "{edit:?}");
    }
    for name in ["/PP/web", "/Common/P", "/R/web"] {
        assert_eq!(
            against(delete("ltm/pool", name), "search"),
            [""; 0],
            "{name}"
        );
    }
    assert_eq!(against(request("P"), "payments"), [""; 0]);
    assert_eq!(against(request("P"), "search"), other);
    assert_eq!(against(request("Q"), "payments"), other);
    assert_eq!(against(request("R"), "search"), [""; 0]);
}

#[test]
fn a_file_object_uses_its_physical_partition_for_as3_ownership() {
    use bigip_execution::{changed_partitions, claim_id};
    use bigip_planner::as3;
    use bigip_planner::baseline::file_objects::{Checksum, FileKind, FileObject, FileStep};
    use bigip_planner::baseline::step;

    let tenant = |name| as3::key(name).unwrap();
    let certificate = |name: &str| FileObject {
        kind: FileKind::SslCert,
        name: name.into(),
    };
    let remove = |object: &FileObject| {
        step::edit(&FileStep::Remove {
            object: object.clone(),
            checksum: Checksum {
                sha1: "a".repeat(40),
                size: 12,
            },
        })
        .unwrap()
    };
    let tenant_remove = |name| {
        as3::Request {
            action: as3::Action::Remove,
            review: None,
        }
        .edit(tenant(name))
    };
    let conflicts = |store: &MemoryStore, edit| {
        claims_against(store, "east-a", &[edit], Some("search"), None)
            .unwrap()
            .into_iter()
            .map(|problem| problem.code)
            .collect::<Vec<_>>()
    };
    let other = ["bigip.ownership.other"];
    let common = certificate("/Common/example.crt");
    let shop = certificate("/Shop/app/example.crt");
    let shop_key = shop.key();
    assert_eq!(
        shop_key.name.as_deref(),
        Some("/ssl-cert/Shop/app/example.crt")
    );
    assert!(changed_partitions(&[remove(&common)]).is_empty());
    assert_eq!(
        changed_partitions(&[remove(&shop)]).get(&tenant("Shop")),
        Some(&shop_key)
    );

    let tenant_claims = MemoryStore::default();
    for name in ["Shop", "ssl-cert"] {
        tenant_claims
            .put_claim(&claim(&tenant(name), "payments"), None)
            .unwrap();
    }
    assert_eq!(
        conflicts(&tenant_claims, remove(&common)),
        [] as [String; 0]
    );
    assert_eq!(conflicts(&tenant_claims, remove(&shop)), other);
    let kind_partition = certificate("/ssl-cert/example.crt");
    assert_eq!(conflicts(&tenant_claims, remove(&kind_partition)), other);

    let file_claims = MemoryStore::default();
    let stored = claim(&shop_key, "payments");
    let stored_id = claim_id("east-a", &shop_key);
    file_claims.put_claim(&stored, None).unwrap();
    file_claims
        .put_claim(&claim(&common.key(), "payments"), None)
        .unwrap();
    let mut elsewhere = claim(&certificate("/Other/example.crt").key(), "payments");
    elsewhere.authority = "west-a".into();
    file_claims.put_claim(&elsewhere, None).unwrap();
    assert_eq!(conflicts(&file_claims, tenant_remove("Shop")), other);
    assert_eq!(
        conflicts(&file_claims, tenant_remove("ssl-cert")),
        [] as [String; 0]
    );
    assert_eq!(
        conflicts(&file_claims, tenant_remove("Other")),
        [] as [String; 0]
    );
    assert_eq!(conflicts(&file_claims, remove(&common)), other);
    assert_eq!(file_claims.get_claim(&stored_id).unwrap(), Some(stored));
}

#[test]
fn a_malformed_file_key_keeps_its_existing_claim_check() {
    use bigip_planner::as3;
    use bigip_planner::baseline::file_objects::{Checksum, FileKind, FileObject, FileStep};
    use bigip_planner::baseline::step;

    let store = MemoryStore::default();
    let tenant = as3::key("ssl-cert").unwrap();
    store.put_claim(&claim(&tenant, "payments"), None).unwrap();
    let object = FileObject {
        kind: FileKind::SslCert,
        name: "/Shop".into(),
    };
    let key = object.key();
    assert!(FileObject::from_key(&key).is_none());
    assert_eq!(as3::partition_of(&key), Some(tenant));
    let conflicts = claims_against(&store, "east-a", &[Edit::Delete { key }], None, None).unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].code, "bigip.ownership.other");

    let edited = step::edit(&FileStep::Remove {
        object,
        checksum: Checksum {
            sha1: "a".repeat(40),
            size: 12,
        },
    });
    assert_eq!(edited.unwrap_err().code, "bigip.preview.path");
}

/// The delete names only the object, and its inverse gives back each part
/// (WB-086).
#[test]
fn a_deleted_object_comes_back_with_its_parts_in_order() {
    let device = dns();
    device.add_wide_ip("/P/www.example.net", &[("/P/two", true), ("/P/one", true)]);
    let records = [("a", "1"), ("b", ""), ("c d", "x y")];
    let records = records.map(|(name, data)| (name.to_owned(), data.to_owned()));
    let groups = [("/P/hosts".to_owned(), (records.into(), 5))];
    device.state().data_groups = groups.into();
    let stored = || {
        let state = device.state();
        let names = |kind: &str, name: &str, list: &str| {
            let object = &state.gtm[kind].get(name)?[list];
            let items = object.get("items").unwrap_or(object).as_array()?;
            let items = items.iter().map(|item| {
                let name = item["name"].as_str().unwrap().rsplit('/').next();
                let order = item.get("memberOrder").or(item.get("order"));
                (
                    name.unwrap().to_owned(),
                    order.cloned(),
                    item["ratio"].clone(),
                )
            });
            Some(items.collect::<Vec<_>>())
        };
        (
            names("gtm/pool/a", "/P/answers", "membersReference"),
            names("gtm/wideip/a", "/P/www.example.net", "pools"),
            state
                .data_groups
                .get("/P/hosts")
                .map(|(all, _)| all.clone()),
        )
    };
    let before = stored();
    for (kind, name) in [
        ("gtm/pool/a", "/P/answers"),
        ("gtm/wideip/a", "/P/www.example.net"),
        ("ltm/data-group/internal", "/P/hosts"),
    ] {
        let store = MemoryStore::default();
        let delete = [Edit::Delete {
            key: ObjectRef::new(kind, name),
        }];
        assert_eq!(preview(&device, &delete).irreversible, [], "{kind}");
        let record = run(&device, &store, "delete", &delete);
        assert_eq!(record.state, RunState::Committed, "{kind}: {record:#?}");
        assert_ne!(stored(), before, "{kind}");
        let record = run(&device, &store, "undo", &inverse(&record));
        assert_eq!(record.state, RunState::Committed, "{kind}: {record:#?}");
        assert_eq!(stored(), before, "{kind}");
    }
}

/// BIG-IP shows a cleared field as `none` or as an empty text. That is no change of
/// another writer, and nothing to clear again.
#[test]
fn a_clear_shows_as_cleared_and_goes_back() {
    let device = dns();
    let records = [("one", "1"), ("two", "none"), ("three", "")];
    let records = records.map(|(name, data)| (name.to_owned(), data.to_owned()));
    device.state().data_groups = [("/P/hosts".to_owned(), (records.into(), 5))].into();
    device.add_object(
        "ltm/profile/client-ssl",
        "/P/tls",
        &json!({"serverName": "www.example.net", "cipherGroup": "/Common/f5-default"}),
    );
    let hosts = ObjectRef::new("ltm/data-group/internal", "/P/hosts");
    let tls = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
    for (key, path, value) in [
        (&hosts, &["records", "one", "data"][..], "1"),
        (&tls, &["server-name"], "www.example.net"),
        (&tls, &["cipher-group"], "/Common/f5-default"),
    ] {
        let path = FieldPath::new(path.iter().copied());
        let stored = || {
            let state = device.state();
            let tls = &state.gtm["ltm/profile/client-ssl"]["/P/tls"];
            let words = ["serverName", "cipherGroup"].map(|word| tls[word].clone());
            (state.data_groups["/P/hosts"].0.clone(), words)
        };
        let before = stored();
        let clear = [Edit::Clear {
            key: key.clone(),
            path: path.clone(),
        }];
        let back = [Edit::Set {
            key: key.clone(),
            path: path.clone(),
            value: value.into(),
        }];
        let store = MemoryStore::default();
        let cleared = run(&device, &store, "clear", &clear);
        assert_eq!(cleared.state, RunState::Committed, "{cleared:#?}");
        assert_ne!(stored(), before, "{key} {path}");
        assert_eq!(preview(&device, &clear).units, [], "{key} {path}");
        let undone = run(&device, &store, &format!("revert-{}", cleared.id), &back);
        assert_eq!(undone.state, RunState::Committed, "{undone:#?}");
        assert_eq!(stored(), before, "{key} {path}");
    }
}

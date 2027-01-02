// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One switch of several objects: the units of the configuration database go
//! in one native transaction, each with its fence, through REST and tmsh
//! (layers.md "Virtual transactions").

use std::sync::Arc;

use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Receipt, Recorder, Transactions, Unit};
use bigip_adaptor::{Appliance, Bound, Source, Writes};
use bigip_call::{Call, Problem};
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::Value;
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::Device;

const FIRST: &str = "/P/checkout";
const SECOND: &str = "/P/second";
const WEB1: &str = "/P/web1:8443";

fn device() -> Device {
    let device = Device::with_pool(FIRST, &[(WEB1, 2)]);
    let other = device.state().pools[FIRST].clone();
    device.state().pools.insert(SECOND.into(), other);
    device
}

fn appliance<C>(codec: impl Fn() -> C) -> Appliance
where
    C: Source + Transactions + 'static,
{
    let writes = Writes {
        transactions: Arc::new(codec()),
        source: Arc::new(codec()),
    };
    Appliance::new("east-a", Bound::Codec(Arc::new(codec())), Some(writes))
}

fn edits() -> [Edit; 2] {
    [FIRST, SECOND].map(|name| Edit::Set {
        key: pool(name),
        path: FieldPath::new(["members", WEB1, "ratio"]),
        value: Value::Integer(if name == FIRST { 7 } else { 8 }),
    })
}

fn ratio(device: &Device, name: &str) -> i64 {
    device.state().pools[name].members[WEB1].ratio
}

/// Admits the two edits: one unit, with the second pool joined.
fn admitted(appliance: &Appliance, store: &MemoryStore) -> (Unit, bigip_call::RunRef) {
    let call = Call::new();
    let view = appliance.load(&call, &[pool(FIRST), pool(SECOND)]).unwrap();
    let edits = edits();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let executor = Executor::new(store, appliance);
    let run = executor.admit("req-1", &preview, &edits).unwrap();
    let record = executor.status(&run).unwrap();
    assert_eq!(record.units.len(), 1, "one switch: {record:#?}");
    let unit = Unit::from_json(&record.units[0]).unwrap();
    assert_eq!(unit.joined.len(), 1);
    (unit, run)
}

fn each_codec(check: impl Fn(&Device, &Appliance, &dyn Transactions)) {
    let device = self::device();
    let codec = RestCodec::new(device.clone());
    check(
        &device,
        &appliance(|| RestCodec::new(device.clone())),
        &codec,
    );
    let device = self::device();
    let codec = TmshCodec::new(device.clone());
    check(
        &device,
        &appliance(|| TmshCodec::new(device.clone())),
        &codec,
    );
}

struct NoStore;
impl Recorder for NoStore {
    fn receipt(&self, _: &str, _: &Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

#[test]
fn two_pools_change_in_one_native_transaction() {
    each_codec(|device, appliance, _| {
        let store = MemoryStore::default();
        let (_, run) = admitted(appliance, &store);
        let record = Executor::new(&store, appliance)
            .drive(&Call::new(), &run)
            .unwrap();
        assert_eq!(record.state, RunState::Committed, "{record:#?}");
        assert_eq!(record.switch, None, "no apply cycle, so nothing to prepare");
        assert_eq!(device.state().commits, 1, "one native transaction");
        assert_eq!((ratio(device, FIRST), ratio(device, SECOND)), (7, 8));
    });
}

#[test]
fn a_switch_that_fails_on_a_joined_fence_changes_nothing() {
    each_codec(|device, appliance, codec| {
        let store = MemoryStore::default();
        let (unit, _) = admitted(appliance, &store);
        let fence = format!("/P/{}", unit.joined[0].fence);
        let records = std::iter::once(("x".to_owned(), "y".to_owned())).collect();
        device.state().data_groups.insert(fence, (records, 1));
        let outcome = codec.submit(&Call::new(), &unit, "run", "run.1", &NoStore);
        assert!(!matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
        assert_eq!(device.state().commits, 0);
        assert_eq!((ratio(device, FIRST), ratio(device, SECOND)), (2, 2));
        let first = format!("/P/{}", unit.fence);
        assert!(
            !device.state().data_groups.contains_key(&first),
            "the first fence went back too"
        );
    });
}

#[test]
fn an_apply_cycle_prepares_before_a_switch_of_two_pools() {
    let device = self::device();
    device.add_access_profile("/P/portal", 4);
    device.add_access_policy(
        "/P/portal",
        "/P/portal_ap",
        &[("/P/portal_ent", "Start"), ("/P/portal_end", "Allow")],
    );
    let item = bigip_object::ObjectRef::new("apm/policy/policy-item", "/P/portal_ent");
    let appliance = appliance(|| RestCodec::new(device.clone()));
    let call = Call::new();
    let mut edits = edits().to_vec();
    edits.push(Edit::Set {
        key: item.clone(),
        path: FieldPath::new(["caption"]),
        value: Value::Text("Begin".into()),
    });
    let view = appliance
        .load(&call, &[pool(FIRST), pool(SECOND), item])
        .unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-1", &preview, &edits).unwrap();
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert_eq!(record.switch, Some(2), "a store, an apply, then one switch");
    assert_eq!(record.locks.len(), 4, "the item, the profile and two pools");
    assert_eq!((ratio(&device, FIRST), ratio(&device, SECOND)), (7, 8));
    let pools: Vec<usize> = device
        .state()
        .log
        .iter()
        .enumerate()
        .filter(|(_, (m, p))| m == "PATCH" && p.starts_with("/mgmt/tm/ltm/pool/"))
        .map(|(i, _)| i)
        .collect();
    let release = device
        .state()
        .log
        .iter()
        .position(|(m, p)| m == "DELETE" && p.contains("bigip_held_"))
        .unwrap();
    assert_eq!(pools.len(), 2);
    assert!(release < pools[0], "the switch gives up its locks first");
}

/// A unit of one REST step, with one need.
fn unit(kind: &str, name: &str, operation: &str, path: &str) -> Unit {
    let key = bigip_object::ObjectRef::new(kind, name);
    Unit {
        key: key.clone(),
        route: format!("route:{kind}:1"),
        driver: None,
        guarantee: bigip_adaptor::port::Guarantee::AtomicFenced,
        baseline: Some(100),
        baseline_digest: String::new(),
        additional_baseline: None,
        fence: bigip_adaptor::port::fence_name(&key, operation),
        guard: vec![],
        joined: vec![],
        steps: vec![bigip_adaptor::port::Step::Rest {
            method: "PATCH".into(),
            path: path.into(),
            body: serde_json::json!({}),
        }],
        footprint: vec![],
        expect: vec![],
        needs: vec![bigip_adaptor::port::Need {
            kind: kind.into(),
            operation: operation.into(),
            route: format!("route:{kind}:1"),
        }],
        operations: vec![],
    }
}

#[test]
fn the_draft_is_made_before_the_switch_and_published_in_it() {
    let draft = unit(
        "ltm/policy",
        "/P/lp",
        "create-draft",
        "/lp?options=create-draft",
    );
    let publish = unit("ltm/policy", "/P/lp", "publish", "/Drafts/lp");
    let profile = unit("apm/profile/access", "/P/portal", "apply", "/portal");
    let pool = unit("ltm/pool", "/P/checkout", "set-member-field", "/checkout");
    let (units, switch) = bigip_execution::arrange(&[
        draft.clone(),
        publish.clone(),
        profile.clone(),
        pool.clone(),
    ])
    .unwrap();
    assert_eq!(switch, Some(2), "{units:#?}");
    assert_eq!(units[0], draft, "the draft is a step of the prepare");
    assert_eq!(units[1], profile);
    assert_eq!(units[2].key, publish.key, "the publish is in the switch");
    assert_eq!(units[2].joined, vec![pool]);

    // Without an apply cycle, the change is one native transaction after
    // the draft, which is still made first.
    let (units, switch) = bigip_execution::arrange(&[
        publish,
        draft.clone(),
        unit("ltm/virtual", "/P/vs", "set-field", "/vs"),
    ])
    .unwrap();
    assert_eq!(switch, Some(1));
    assert_eq!(units[0], draft);
    assert_eq!(units[1].joined.len(), 1);
}

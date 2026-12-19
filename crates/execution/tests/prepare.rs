// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Virtual transactions on the fixture: an apply cycle prepares under the
//! locks of the run, and one native transaction switches the pool and gives
//! up the locks before its fence (layers.md "Virtual transactions").

use std::sync::Arc;

use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::lock::{LockOp, held_group, lock_group};
use bigip_adaptor::port::Transactions;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::{Call, RunRef};
use bigip_execution::{Executor, LockState, MemoryStore, RunState};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::Device;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const PROFILE: &str = "/P/portal";
const ENTRY: &str = "/P/portal_ent";

fn device() -> Device {
    let device = Device::with_pool(POOL, &[(WEB1, 2)]);
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(
        PROFILE,
        "/P/portal_ap",
        &[(ENTRY, "Start"), ("/P/portal_end", "Allow")],
    );
    device
}

fn appliance(device: &Device) -> Appliance {
    let codec = RestCodec::new(device.clone());
    let writes = Writes {
        transactions: Arc::new(codec.clone()),
        source: Arc::new(codec.clone()),
    };
    Appliance::new("east-a", Bound::Codec(Arc::new(codec)), Some(writes))
}

fn item() -> ObjectRef {
    ObjectRef::new("apm/policy/policy-item", ENTRY)
}

/// The pool edit comes first: execution puts the apply cycle before the
/// switch, whatever the order of the edits.
fn edits() -> [Edit; 2] {
    [
        Edit::Set {
            key: pool(POOL),
            path: FieldPath::new(["members", WEB1, "ratio"]),
            value: Value::Integer(7),
        },
        Edit::Set {
            key: item(),
            path: FieldPath::new(["caption"]),
            value: Value::Text("Begin".into()),
        },
    ]
}

fn ratio(device: &Device) -> i64 {
    device.state().pools[POOL].members[WEB1].ratio
}

fn locks(device: &Device) -> Vec<String> {
    device
        .state()
        .data_groups
        .keys()
        .filter(|n| n.contains("bigip_lock_") || n.contains("bigip_held_"))
        .cloned()
        .collect()
}

/// The index in the log of the first request that `matches`.
fn first(device: &Device, matches: impl Fn(&str, &str) -> bool) -> Option<usize> {
    device.state().log.iter().position(|(m, p)| matches(m, p))
}

fn admitted(device: &Device, store: &MemoryStore, hold: bool) -> (Appliance, RunRef) {
    let appliance = appliance(device);
    let call = Call::new();
    let view = appliance.load(&call, &[item(), pool(POOL)]).unwrap();
    let edits = edits();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let executor = Executor::new(store, &appliance);
    let run = if hold {
        executor.prepare(
            "req-1",
            &preview,
            &edits,
            std::time::Duration::from_secs(300),
        )
    } else {
        executor.admit("req-1", &preview, &edits)
    }
    .unwrap();
    (appliance, run)
}

#[test]
fn the_cycle_prepares_under_locks_and_the_switch_gives_them_up() {
    let device = device();
    let store = MemoryStore::default();
    let (appliance, run) = admitted(&device, &store, false);
    let record = Executor::new(&store, &appliance)
        .drive(&Call::new(), &run)
        .unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:#?}");
    assert_eq!(record.switch, Some(2), "a store, an apply, then the switch");
    assert_eq!(ratio(&device), 7);
    assert_eq!(locks(&device), Vec::<String>::new());
    assert_eq!(record.locks.len(), 3, "the item, the profile and the pool");
    assert!(record.locks.iter().all(|l| l.state == LockState::Released));

    let lock = first(&device, |m, p| m == "POST" && p.contains("data-group")).unwrap();
    let store_write = first(&device, |m, p| {
        m == "PATCH" && p.starts_with("/mgmt/tm/apm/policy/policy-item/")
    })
    .unwrap();
    let release = first(&device, |m, p| m == "DELETE" && p.contains("bigip_held_")).unwrap();
    let pool_write = first(&device, |m, p| m != "GET" && p.contains("ltm/pool")).unwrap();
    assert!(lock < store_write, "the locks come before the prepare");
    assert!(store_write < release, "the prepare comes before the switch");
    assert!(release < pool_write, "the switch gives up its locks first");
}

#[test]
fn a_prepared_run_holds_its_locks_until_the_program_goes_on() {
    let device = device();
    let store = MemoryStore::default();
    let (appliance, run) = admitted(&device, &store, true);
    let executor = Executor::new(&store, &appliance);
    let prepared = executor.drive(&Call::new(), &run).unwrap();
    assert_eq!(prepared.state, RunState::Prepared);
    assert_eq!(prepared.done, 2, "the store and the apply committed");
    assert_eq!(ratio(&device), 2, "the switch did not run");
    assert_eq!(
        locks(&device).len(),
        6,
        "three keys, a lock and a token each"
    );
    // A second drive keeps it prepared and sends nothing.
    let sent = device.state().log.len();
    assert_eq!(
        executor.drive(&Call::new(), &run).unwrap().state,
        RunState::Prepared
    );
    assert_eq!(device.state().log.len(), sent);

    let done = executor.proceed(&Call::new(), &run).unwrap();
    assert_eq!(done.state, RunState::Committed, "{done:#?}");
    assert_eq!(ratio(&device), 7);
    assert_eq!(locks(&device), Vec::<String>::new());
}

#[test]
fn a_stop_of_a_prepared_run_gives_up_its_locks_and_leaves_traffic_alone() {
    let device = device();
    let store = MemoryStore::default();
    let (appliance, run) = admitted(&device, &store, true);
    let executor = Executor::new(&store, &appliance);
    executor.drive(&Call::new(), &run).unwrap();
    let stopped = executor.stop(&run).unwrap();
    assert_eq!(stopped.state, RunState::Stopped);
    assert_eq!(ratio(&device), 2);
    assert_eq!(locks(&device), Vec::<String>::new());
    assert!(executor.proceed(&Call::new(), &run).is_err());
}

#[test]
fn a_switch_after_a_steal_fails_as_a_whole() {
    let device = device();
    let store = MemoryStore::default();
    let (appliance, run) = admitted(&device, &store, true);
    let executor = Executor::new(&store, &appliance);
    let prepared = executor.drive(&Call::new(), &run).unwrap();
    // Another writer steals the lock of the pool after its expiry.
    let key = pool(POOL);
    let ours = prepared
        .locks
        .iter()
        .find(|l| l.key == bigip_adaptor::port::key_json(&key))
        .unwrap();
    RestCodec::new(device.clone())
        .lock(
            &Call::new(),
            LockOp::Steal { old: &ours.token },
            &key,
            "other1",
            u64::MAX / 2,
        )
        .unwrap();
    let done = executor.proceed(&Call::new(), &run).unwrap();
    assert_ne!(done.state, RunState::Committed, "{done:#?}");
    assert_eq!(ratio(&device), 2, "nothing of the switch took effect");
    // The stealer keeps its lock; the run gave up its other locks.
    let pool_lock = format!("/P/{}", lock_group(&key));
    let held = format!("/P/{}", held_group(&key, "other1"));
    assert_eq!(locks(&device), [held, pool_lock]);
}

#[test]
fn a_change_of_one_unit_is_held_as_its_own_switch() {
    let device = device();
    let store = MemoryStore::default();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let edits = [edits()[0].clone()];
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let executor = Executor::new(&store, &appliance);
    let run = executor
        .prepare(
            "req-1",
            &preview,
            &edits,
            std::time::Duration::from_secs(300),
        )
        .unwrap();
    // The prepare takes only the locks: nothing comes before the switch.
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Prepared);
    assert_eq!((record.switch, record.done), (Some(0), 0));
    assert_eq!(locks(&device).len(), 2, "the lock and its held object");
    let record = executor.proceed(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed);
    assert_eq!(
        locks(&device),
        Vec::<String>::new(),
        "the switch gave up the locks"
    );
}

#[test]
fn a_lock_near_its_expiry_is_renewed_before_the_next_unit() {
    use bigip_execution::Store;
    let device = device();
    let store = MemoryStore::default();
    let (appliance, run) = admitted(&device, &store, true);
    let executor = Executor::new(&store, &appliance);
    executor.drive(&Call::new(), &run).unwrap();
    // The program held the switch until the locks were near their expiry.
    let mut record = store.get(&run.0).unwrap().unwrap();
    for lock in &mut record.locks {
        lock.expiry = 1;
    }
    store.put(&record).unwrap();
    let sent = device.state().log.len();
    let done = executor.proceed(&Call::new(), &run).unwrap();
    assert_eq!(done.state, RunState::Committed, "{done:#?}");
    let renewals = device.state().log[sent..]
        .iter()
        .filter(|(m, p)| m == "PATCH" && p.contains("bigip_lock_"))
        .count();
    assert_eq!(renewals, 3, "each lock once, before the switch");
}

#[test]
fn keep_renews_a_prepared_run_and_aborts_it_at_the_hold_limit() {
    use bigip_execution::Store;
    let device = device();
    let store = MemoryStore::default();
    let (appliance, run) = admitted(&device, &store, true);
    let executor = Executor::new(&store, &appliance);
    executor.drive(&Call::new(), &run).unwrap();
    let mut record = store.get(&run.0).unwrap().unwrap();
    for lock in &mut record.locks {
        lock.expiry = 1;
    }
    store.put(&record).unwrap();
    let kept = executor.keep(&Call::new(), &run).unwrap();
    assert_eq!(kept.state, RunState::Prepared);
    assert!(
        kept.locks.iter().all(|l| l.expiry > 1),
        "each lock was renewed"
    );

    let mut record = kept;
    record.held_until = Some(1);
    store.put(&record).unwrap();
    let aborted = executor.keep(&Call::new(), &run).unwrap();
    assert_eq!(aborted.state, RunState::NotCommitted);
    assert_eq!(
        aborted.cause.as_ref().map(|c| c.0.as_str()),
        Some("bigip.prepare.hold-limit")
    );
    assert_eq!(locks(&device), Vec::<String>::new());
    assert_eq!(ratio(&device), 2);
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One run of an apply cycle: the store of an access policy item, then one
//! apply of its profile. A resume never sends a committed unit again.

use std::sync::Arc;

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::Call;
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_fixture::Device;

const PROFILE: &str = "/P/portal";
const ENTRY: &str = "/P/portal_ent";

fn device() -> Device {
    let device = Device::default();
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

fn caption(text: &str) -> Edit {
    Edit::Set {
        key: item(),
        path: FieldPath::new(["caption"]),
        value: Value::Text(text.into()),
    }
}

fn item_writes(device: &Device) -> usize {
    device
        .state()
        .log
        .iter()
        .filter(|(m, p)| m == "PATCH" && p.starts_with("/mgmt/tm/apm/policy/policy-item/"))
        .count()
}

fn admitted(device: &Device, store: &MemoryStore, text: &str) -> (Appliance, bigip_call::RunRef) {
    let appliance = appliance(device);
    let call = Call::new();
    let view = appliance.load(&call, &[item()]).unwrap();
    let edits = [caption(text)];
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    assert_eq!(
        preview.units_for_execution().len(),
        2,
        "a store and an apply"
    );
    let run = Executor::new(store, &appliance)
        .admit("req-1", &preview, &edits)
        .unwrap();
    (appliance, run)
}

#[test]
fn a_store_and_its_apply_commit_in_order_in_one_run() {
    let device = device();
    let store = MemoryStore::default();
    let (appliance, run) = admitted(&device, &store, "Begin");
    let record = Executor::new(&store, &appliance)
        .drive(&Call::new(), &run)
        .unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:?}");
    assert_eq!(record.done, 1, "the second unit was the last");
    assert_eq!(record.attempts.len(), 2);
    let state = device.state();
    assert_eq!(state.access_objects.items[ENTRY], "Begin");
    assert_eq!(state.applies, 1);
    assert_eq!(state.access[PROFILE], 5);
    assert!(state.access_objects.unapplied.is_empty());
}

#[test]
fn a_resume_after_a_lost_store_reply_sends_only_the_apply() {
    let device = device();
    let store = MemoryStore::default();
    let (appliance, run) = admitted(&device, &store, "Begin");
    device.fault("PATCH", "/mgmt/tm/transaction/", true);
    let executor = Executor::new(&store, &appliance);
    let first = executor.drive(&Call::new(), &run).unwrap();
    assert_eq!(first.state, RunState::InDoubt, "{first:?}");
    assert_eq!(
        device.state().applies,
        0,
        "no apply before the store is known"
    );
    // The store committed: the resume proves it, then sends the apply once.
    let second = executor.drive(&Call::new(), &run).unwrap();
    assert_eq!(second.state, RunState::Committed, "{second:?}");
    assert_eq!(item_writes(&device), 1, "the store went once");
    assert_eq!(device.state().applies, 1);
    assert_eq!(second.attempts.len(), 2);
}

#[test]
fn a_change_of_another_writer_that_waits_for_an_apply_refuses_the_plan() {
    let device = device();
    device.operator_caption("/P/portal_end", "Other");
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[item()]).unwrap();
    let edits = [caption("Begin")];
    let refused = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap_err();
    assert_eq!(refused.code, "bigip.cycle.pending");
    assert_eq!(item_writes(&device), 0);
}

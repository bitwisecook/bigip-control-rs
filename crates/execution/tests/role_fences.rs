// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The fence of each role: a data group for a role that makes data groups, a
//! record in the data group of the provider for a role that only adds
//! records, and no fence for a role that does neither.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::access::{Access, AccountRef, LoginShell, Partition};
use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::port::{
    FENCE_GROUP, Fence, Guarantee, Outcome, Proof, Receipt, Recorder, Transactions,
};
use bigip_adaptor::{Appliance, Bound, Preview, Writes};
use bigip_call::{Call, Class, Problem};
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::Value;
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{HttpExchange, HttpRequest};
use bigip_transport_fixture::{Device, Point};

const POOL: &str = "/Payments/checkout";
const WEB1: &str = "/Payments/web1:8443";
const WEB2: &str = "/Payments/web2:8443";

struct NoStore;

impl Recorder for NoStore {
    fn receipt(&self, _attempt: &str, _receipt: &Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

fn appliance(device: &Device, role: &str) -> Appliance {
    let codec = RestCodec::new(device.clone());
    let writes = Writes {
        transactions: Arc::new(codec.clone()),
        source: Arc::new(codec.clone()),
    };
    Appliance::new("east-a", Bound::Codec(Arc::new(codec)), Some(writes)).with_access(Access::new(
        AccountRef {
            name: "tenant".into(),
            authority: "east-a".into(),
        },
        LoginShell::Tmsh,
        BTreeMap::from([(Partition::named("Payments"), role.into())]),
    ))
}

fn disable(member: &str) -> Edit {
    Edit::Set {
        key: pool(POOL),
        path: FieldPath::new(["members", member, "session"]),
        value: Value::Text("user-disabled".into()),
    }
}

/// The provider makes the data group of the fences in the partition.
fn provide_group(device: &Device) {
    let mut request = HttpRequest::new("POST", "/mgmt/tm/ltm/data-group/internal");
    request.body = serde_json::to_vec(&serde_json::json!({
        "name": FENCE_GROUP, "partition": "Payments", "type": "string"
    }))
    .unwrap();
    device.exchange(&Call::new(), &request).unwrap();
}

fn qualified(appliance: &Appliance, edits: &[Edit]) -> Result<Preview, Problem> {
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    appliance.qualify(&call, &appliance.preview(&view, edits), edits)
}

fn groups(device: &Device) -> Vec<String> {
    device.state().data_groups.keys().cloned().collect()
}

#[test]
fn a_manager_makes_a_data_group_for_each_fence() {
    let device = Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 1)]);
    let manager = appliance(&device, "manager");
    let preview = qualified(&manager, &[disable(WEB1)]).unwrap();
    let unit = &preview.units_for_execution()[0];
    assert_eq!(unit.guarantee, Guarantee::AtomicFenced);
    assert!(
        matches!(unit.fence_form(), Fence::Group(_)),
        "{}",
        unit.fence
    );
    assert_eq!(unit.route, bigip_adaptor::codec::rest::MEMBER_ROUTE);
}

#[test]
fn an_editor_needs_the_data_group_of_the_provider() {
    let device = Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 1)]);
    let editor = appliance(&device, "application-editor");
    let refused = qualified(&editor, &[disable(WEB1)]).unwrap_err();
    assert_eq!(refused.class, Class::NotFound);
    assert_eq!(refused.code, "bigip.fence.no-group");
    assert!(refused.message.contains(FENCE_GROUP), "{}", refused.message);
    assert!(device.state().log.iter().all(|(method, _)| method == "GET"));
}

#[test]
fn an_editor_fences_with_a_record_and_one_of_two_writers_commits() {
    let device = Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 1)]);
    provide_group(&device);
    let editor = appliance(&device, "application-editor");
    let a = qualified(&editor, &[disable(WEB1)]).unwrap();
    let b = qualified(&editor, &[disable(WEB2)]).unwrap();
    let (unit_a, unit_b) = (&a.units_for_execution()[0], &b.units_for_execution()[0]);
    assert_eq!(unit_a.guarantee, Guarantee::AtomicFenced);
    let Fence::Record { group, record } = unit_a.fence_form() else {
        panic!("{}", unit_a.fence)
    };
    assert_eq!(group, FENCE_GROUP);
    assert_eq!(unit_a.fence, unit_b.fence, "one baseline, one record");
    let call = Call::new();
    let codec = RestCodec::new(device.clone());
    assert!(matches!(
        codec.submit(&call, unit_a, "run-a", "run-a.1", &NoStore),
        Outcome::Committed { .. }
    ));
    match codec.submit(&call, unit_b, "run-b", "run-b.1", &NoStore) {
        Outcome::LostRace { winner } => assert_eq!(winner, "run-a.1"),
        other => panic!("{other:?}"),
    }
    let group_name = format!("/Payments/{FENCE_GROUP}");
    let records = device.state().data_groups[&group_name].0.clone();
    assert!(records.contains_key(record), "{records:?}");
    // The record holds no data group of its own.
    assert_eq!(groups(&device), std::slice::from_ref(&group_name));
    // A lost reply resolves by the record, with nothing sent again.
    codec.release(&call, unit_a).unwrap();
    assert!(device.state().data_groups[&group_name].0.is_empty());
    let c = qualified(&editor, &[disable(WEB2)]).unwrap();
    let unit_c = &c.units_for_execution()[0];
    assert_ne!(unit_c.fence, unit_a.fence, "a new baseline, a new record");
    device.fault("PATCH", "/mgmt/tm/transaction/", true);
    let Outcome::InDoubt { receipt, .. } =
        codec.submit(&call, unit_c, "run-c", "run-c.1", &NoStore)
    else {
        panic!()
    };
    let commits = device.state().commits;
    assert!(matches!(
        codec.resolve(&call, unit_c, "run-c", "run-c.1", receipt.as_ref()),
        Outcome::Committed { .. }
    ));
    assert_eq!(device.state().commits, commits);
}

#[test]
fn an_operator_has_no_fence_and_promises_only_each_step() {
    let device = Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 1)]);
    let operator = appliance(&device, "operator");
    let preview = qualified(&operator, &[disable(WEB1)]).unwrap();
    let unit = &preview.units_for_execution()[0];
    assert_eq!(unit.guarantee, Guarantee::PerStep);
    assert_eq!(unit.fence_form(), Fence::None);
    // An operator cannot write the ratio, and the unit writes only the session.
    assert_eq!(unit.route, bigip_adaptor::codec::rest::MEMBER_ROUTE);
    assert_eq!(unit.footprint, [format!("{POOL}.members.{WEB1}")]);
    let Some(bigip_adaptor::port::Step::Rest { path, body, .. }) = unit.steps.first() else {
        panic!("{:?}", unit.steps)
    };
    assert!(path.ends_with("/members/~Payments~web1:8443"), "{path}");
    assert_eq!(body, &serde_json::json!({"session": "user-disabled"}));
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &operator);
    let run = executor.admit("op-1", &preview, &[disable(WEB1)]).unwrap();
    let record = executor.drive(&Call::new(), &run).unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:?}");
    assert!(groups(&device).is_empty(), "{:?}", groups(&device));
    let session = device.state().pools[POOL].members[WEB1].session.clone();
    assert_eq!(session, "user-disabled");
}

/// Only a unit with a fence can show that an open transaction is its own.
#[test]
fn a_commit_that_never_arrived_settles_by_the_record_and_not_without_a_fence() {
    for (role, settles) in [("application-editor", true), ("operator", false)] {
        let device = Device::with_pool(POOL, &[(WEB1, 2)]);
        provide_group(&device);
        let preview = qualified(&appliance(&device, role), &[disable(WEB1)]).unwrap();
        let unit = &preview.units_for_execution()[0];
        let call = Call::new();
        let codec = RestCodec::new(device.clone());
        let commits = device.state().commits;
        device.fault_at("PATCH", "/mgmt/tm/transaction/", Point::AfterSend);
        let Outcome::InDoubt { receipt, .. } =
            codec.submit(&call, unit, "run-a", "run-a.1", &NoStore)
        else {
            panic!("{role}")
        };
        let outcome = codec.resolve(&call, unit, "run-a", "run-a.1", receipt.as_ref());
        let not_committed = matches!(
            outcome,
            Outcome::NotCommitted {
                proof: Proof::Revoked,
                ..
            }
        );
        assert_eq!(not_committed, settles, "{role}: {outcome:?}");
        let state = device.state();
        let deleted = state.log.iter().any(|(method, _)| method == "DELETE");
        assert_eq!(deleted, settles, "{role}");
        assert_eq!(state.commits, commits);
    }
}

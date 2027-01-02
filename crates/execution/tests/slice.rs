// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The vertical slice: a change of a pool member ratio, end to end, against a
//! simulated device.

use std::sync::Arc;
use std::time::Duration;

use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Receipt, Recorder, Transactions};
use bigip_adaptor::{Appliance, Bound, ObservationSource, Writes, codec::archive::ArchiveCodec};
use bigip_call::{Call, Class, Problem};
use bigip_execution::{Executor, MemoryStore, RunState};
use bigip_object::{FieldState, ObjectRef, Observation, Provenance, Value};
use bigip_planner::{Edit, FieldPath};
use bigip_transport_file::Bytes;
use bigip_transport_fixture::Device;

const POOL: &str = "/Payments/checkout";
const WEB1: &str = "/Payments/web1:8443";
const WEB2: &str = "/Payments/web2:8443";

fn device() -> Device {
    Device::with_pool(POOL, &[(WEB1, 2), (WEB2, 1)])
}

fn appliance(device: &Device) -> Appliance {
    let codec = RestCodec::new(device.clone());
    let writes = Writes {
        transactions: Arc::new(codec.clone()),
        source: Arc::new(codec.clone()),
    };
    Appliance::new("east-a", Bound::Codec(Arc::new(codec)), Some(writes))
}

fn ratio(value: i64) -> Edit {
    Edit::Set {
        key: pool(POOL),
        path: FieldPath::new(["members", WEB1, "ratio"]),
        value: Value::Integer(value),
    }
}

#[test]
fn archive_rest_and_tmsh_give_the_same_view() {
    let device = device();
    let call = Call::new();
    let keys = [pool(POOL)];
    let rest = appliance(&device).load(&call, &keys).unwrap();
    let tmsh = Appliance::new(
        "east-a",
        Bound::Codec(Arc::new(TmshCodec::new(device.clone()))),
        None,
    )
    .load(&call, &keys)
    .unwrap();
    let scf = device.saved_pool(POOL).unwrap().into_bytes();
    let archive = Appliance::new(
        "east-a",
        Bound::Codec(Arc::new(ArchiveCodec::new(Arc::new(Bytes::new(
            "east-a.scf",
            scf,
        ))))),
        None,
    )
    .load(&call, &keys)
    .unwrap();
    assert!(rest.same_facts(&tmsh), "{rest:#?}\n{tmsh:#?}");
    assert!(rest.same_facts(&archive));
    let observed = rest.observation(&pool(POOL)).unwrap();
    assert_eq!(observed.provenance.source.as_ref(), "rest");
    assert!(observed.provenance.revision.is_some());
    assert_eq!(
        archive
            .observation(&pool(POOL))
            .unwrap()
            .provenance
            .revision,
        None
    );
}

#[test]
fn the_preview_is_pure_and_shows_only_the_member_that_changes() {
    let device = device();
    let appliance = appliance(&device);
    let view = appliance.load(&Call::new(), &[pool(POOL)]).unwrap();
    let before = device.state().log.len();
    let preview = appliance.preview(&view, &[ratio(5)]);
    assert_eq!(device.state().log.len(), before, "the preview did I/O");
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    let difference = &preview.differences[0];
    assert_eq!(difference.before, FieldState::explicit(2));
    let unit = &preview.units[0];
    assert_eq!(unit.footprint, pool(POOL).to_string());
    assert_eq!(
        unit.writes.len(),
        1,
        "a write of the member list resets the other members"
    );
    assert_eq!(unit.guarantee, "atomic-fenced");
    assert!(unit.route.starts_with("route:"));
    assert_eq!(
        preview.digest(),
        appliance.preview(&view, &[ratio(5)]).digest()
    );
}

#[test]
fn a_qualified_edit_commits_once_and_keeps_the_other_members() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &[ratio(5)]), &[ratio(5)])
        .unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-1", &preview, &[ratio(5)]).unwrap();
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed, "{record:?}");
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
    assert_eq!(device.ratio(POOL, WEB2), Some(1));
    assert_eq!(device.state().commits, 1);
    // The same request ID finds the same run and sends nothing again.
    assert_eq!(executor.admit("req-1", &preview, &[ratio(5)]).unwrap(), run);
    assert_eq!(
        executor.drive(&call, &run).unwrap().state,
        RunState::Committed
    );
    assert_eq!(device.state().commits, 1);
    // A different preview with the same request ID is a conflict.
    let other = appliance.preview(&appliance.load(&call, &[pool(POOL)]).unwrap(), &[ratio(9)]);
    assert_eq!(
        executor
            .admit("req-1", &other, &[ratio(9)])
            .unwrap_err()
            .class,
        Class::Conflict
    );
}

struct Partial;

impl ObservationSource for Partial {
    fn name(&self) -> &'static str {
        "inventory"
    }
    fn observe(&self, _: &Call, keys: &[ObjectRef]) -> Result<Vec<Observation>, Problem> {
        let provenance = Provenance {
            source: "inventory".into(),
            revision: Some(4),
            complete: false,
        };
        Ok(keys
            .iter()
            .map(|k| Observation::present("east-a", k.clone(), provenance.clone()))
            .collect())
    }
}

#[test]
fn an_incomplete_baseline_is_refused_before_anything_is_sent() {
    let device = device();
    let codec = RestCodec::new(device.clone());
    let writes = Writes {
        transactions: Arc::new(codec.clone()),
        source: Arc::new(codec),
    };
    let appliance = Appliance::new(
        "east-a",
        Bound::Observations(Arc::new(Partial)),
        Some(writes),
    );
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance.preview(&view, &[ratio(5)]);
    assert_eq!(
        preview.blockers[0].code,
        "bigip.preview.incomplete-baseline"
    );
    let refused = appliance.qualify(&call, &preview, &[ratio(5)]).unwrap_err();
    assert_eq!(refused.class, Class::Stale);
    assert!(device.state().log.iter().all(|(method, _)| method == "GET"));
}

#[test]
fn an_edit_that_the_role_does_not_permit_is_refused_before_anything_is_sent() {
    use bigip_adaptor::access::{Access, AccountRef, LoginShell, Partition};
    use std::collections::BTreeMap;
    let device = device();
    let account = |role: &str| {
        Access::new(
            AccountRef {
                name: "tenant".into(),
                authority: "east-a".into(),
            },
            LoginShell::Tmsh,
            BTreeMap::from([(Partition::named("Payments"), role.into())]),
        )
    };
    let call = Call::new();
    // An operator enables and disables members; a ratio is not in its role.
    let operator = appliance(&device).with_access(account("operator"));
    let view = operator.load(&call, &[pool(POOL)]).unwrap();
    let preview = operator.preview(&view, &[ratio(5)]);
    let refused = operator.qualify(&call, &preview, &[ratio(5)]).unwrap_err();
    assert_eq!(refused.class, Class::Denied);
    assert_eq!(refused.code, "bigip.access.not-in-role");
    assert!(refused.message.contains("Payments"), "{}", refused.message);
    assert!(device.state().log.iter().all(|(method, _)| method == "GET"));
    // A manager of the partition can change it.
    let manager = appliance(&device).with_access(account("manager"));
    assert!(manager.qualify(&call, &preview, &[ratio(5)]).is_ok());
}

#[test]
fn an_overlapping_writer_before_qualification_gives_stale() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance.preview(&view, &[ratio(5)]);
    device.operator_edit(POOL, WEB2, Some(3), None);
    let refused = appliance.qualify(&call, &preview, &[ratio(5)]).unwrap_err();
    assert_eq!(refused.code, "bigip.preview.changed");
    assert_eq!(device.state().commits, 0);
}

#[test]
fn a_change_after_admission_of_a_managed_field_ends_the_run_with_nothing_sent() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &[ratio(5)]), &[ratio(5)])
        .unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-m", &preview, &[ratio(5)]).unwrap();
    device.operator_edit(POOL, WEB1, Some(3), None);
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::NotCommitted);
    assert_eq!(record.proof.as_deref(), Some("stale"));
    assert_eq!(
        bigip_execution::problem_of(&record).unwrap().class,
        Class::Stale
    );
    assert_eq!(device.ratio(POOL, WEB1), Some(3));
    // A document that is wrong does not get better with a new preview.
    let mut invalid = record;
    invalid.proof = Some("not-sent".into());
    invalid.cause = Some(("bigip.preview.path".into(), "no such variable".into()));
    invalid.cause_class = Some("invalid".into());
    let problem = bigip_execution::problem_of(&invalid).unwrap();
    assert_eq!(problem.class, Class::Invalid);
}

#[test]
fn an_operator_disable_after_admission_is_kept_by_a_new_attempt() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &[ratio(5)]), &[ratio(5)])
        .unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-d", &preview, &[ratio(5)]).unwrap();
    device.operator_edit(POOL, WEB2, None, Some("user-disabled"));
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed);
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
    assert_eq!(
        device.state().pools[POOL].members[WEB2].session,
        "user-disabled"
    );
}

#[test]
fn a_lost_reply_of_the_commit_resumes_and_is_never_sent_again() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &[ratio(5)]), &[ratio(5)])
        .unwrap();
    let directory = std::env::temp_dir().join(format!("bigip-slice-{}", std::process::id()));
    let store = bigip_execution::FileStore::open(&directory).unwrap();
    let run = {
        let executor = Executor::new(&store, &appliance);
        let run = executor.admit("req-lost", &preview, &[ratio(5)]).unwrap();
        device.fault("PATCH", "/mgmt/tm/transaction/", true);
        let record = executor.drive(&call, &run).unwrap();
        assert_eq!(record.state, RunState::InDoubt);
        assert!(
            record.next_check.is_some(),
            "the journal keeps the time of the next check"
        );
        assert!(
            record.attempts[0].receipt.is_some(),
            "the receipt is in the journal before the commit"
        );
        run
    };
    // A new process: a new executor over the same journal.
    let store = bigip_execution::FileStore::open(&directory).unwrap();
    let executor = Executor::new(&store, &appliance);
    let commits = device
        .state()
        .log
        .iter()
        .filter(|(m, p)| m == "PATCH" && p.starts_with("/mgmt/tm/transaction/"))
        .count();
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed);
    assert!(
        record.next_check.is_none(),
        "a settled run has no next check"
    );
    // The recovery audits the commit: three images of each field.
    let audit = record.audit.as_ref().expect("a recovery gives an audit");
    assert_eq!(audit["verdict"], "committed");
    assert_eq!(audit["fields"][0]["standing"], "after");
    assert_eq!(
        record.winner.as_deref(),
        Some(format!("{}.1", run.0).as_str())
    );
    let after = device
        .state()
        .log
        .iter()
        .filter(|(m, p)| m == "PATCH" && p.starts_with("/mgmt/tm/transaction/"))
        .count();
    assert_eq!(commits, after, "the commit was sent again");
    assert_eq!(device.state().commits, 1);
    // Recovery removes the fence once no late commit can use it.
    assert_eq!(device.state().data_groups.len(), 1);
    executor.recover(&call, Duration::ZERO).unwrap();
    assert!(device.state().data_groups.is_empty());
    std::fs::remove_dir_all(directory).ok();
}

#[test]
fn a_recovery_reports_a_later_write_as_drift() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &[ratio(5)]), &[ratio(5)])
        .unwrap();
    let store = MemoryStore::default();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("req-drift", &preview, &[ratio(5)]).unwrap();
    device.fault("PATCH", "/mgmt/tm/transaction/", true);
    assert_eq!(
        executor.drive(&call, &run).unwrap().state,
        RunState::InDoubt
    );
    // An operator changes the field after the commit: a higher generation
    // than the fence.
    device.operator_edit(POOL, WEB1, Some(3), None);
    let record = executor.drive(&call, &run).unwrap();
    assert_eq!(record.state, RunState::Committed);
    let audit = record.audit.as_ref().expect("a recovery gives an audit");
    assert_eq!(audit["verdict"], "drifted");
    assert_eq!(audit["fields"][0]["standing"], "other");
    assert_eq!(audit["fields"][0]["after"], "5");
    assert_eq!(audit["fields"][0]["current"], "3");
    assert!(
        bigip_execution::problem_of(&record).is_none(),
        "drift after a verified commit is not an error"
    );
}

struct NoStore;
impl Recorder for NoStore {
    fn receipt(&self, _: &str, _: &Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

#[test]
fn a_second_run_with_the_same_baseline_loses_the_race() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let a = appliance.preview(&view, &[ratio(5)]);
    let b = appliance.preview(&view, &[ratio(7)]);
    let codec = RestCodec::new(device.clone());
    let unit_a = &a.units_for_execution()[0];
    let unit_b = &b.units_for_execution()[0];
    assert_eq!(
        unit_a.fence, unit_b.fence,
        "two writers of one pool from one baseline share a fence"
    );
    assert!(matches!(
        codec.submit(&call, unit_a, "run-a", "run-a.1", &NoStore),
        Outcome::Committed { .. }
    ));
    match codec.submit(&call, unit_b, "run-b", "run-b.1", &NoStore) {
        Outcome::LostRace { winner } => assert_eq!(winner, "run-a.1"),
        other => panic!("{other:?}"),
    }
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
}

#[test]
fn a_restart_of_the_rest_service_resolves_by_the_fence() {
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance.preview(&view, &[ratio(5)]);
    let unit = &preview.units_for_execution()[0];
    let codec = RestCodec::new(device.clone());
    device.fault("PATCH", "/mgmt/tm/transaction/", true);
    let Outcome::InDoubt { receipt, .. } = codec.submit(&call, unit, "run-r", "run-r.1", &NoStore)
    else {
        panic!()
    };
    // The restart removes every transaction; "not found" is not proof.
    let Some(Receipt::Rest { transaction, .. }) = receipt else {
        panic!()
    };
    codec.driver().discard(&call, transaction).unwrap();
    assert!(matches!(
        codec.resolve(&call, unit, "run-r", "run-r.1", receipt.as_ref()),
        Outcome::Committed { .. }
    ));
}

#[test]
fn rest_and_tmsh_derive_the_same_fence_for_one_baseline() {
    let device = device();
    let call = Call::new();
    let rest = RestCodec::new(device.clone());
    let tmsh = TmshCodec::new(device.clone());
    let key = pool(POOL);
    let fence = |call: &Call| {
        let read = |source: Arc<dyn bigip_adaptor::Source>| {
            Appliance::new("east-a", Bound::Codec(source), None)
                .load(call, std::slice::from_ref(&key))
                .unwrap()
        };
        let by_rest = read(Arc::new(rest.clone()));
        let by_tmsh = read(Arc::new(TmshCodec::new(device.clone())));
        let epochs = (
            rest.fence_epoch(call, &key).unwrap().unwrap(),
            tmsh.fence_epoch(call, &key).unwrap().unwrap(),
        );
        assert_eq!(epochs.0, epochs.1, "both drivers read one epoch");
        let names = (
            bigip_adaptor::port::scope_fence(&key, by_rest.observation(&key), epochs.0),
            bigip_adaptor::port::scope_fence(&key, by_tmsh.observation(&key), epochs.1),
        );
        assert_eq!(names.0, names.1, "both drivers derive one fence");
        names.0
    };
    let before = fence(&call);
    // A fenced commit adds a fence, so the epoch and the name move for both.
    let appliance = appliance(&device);
    let view = appliance.load(&call, std::slice::from_ref(&key)).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &[ratio(5)]), &[ratio(5)])
        .unwrap();
    assert_eq!(
        preview.units_for_execution()[0].fence,
        before,
        "qualify names the fence from the scope and its epoch"
    );
    let outcome = rest.submit(
        &call,
        &preview.units_for_execution()[0],
        "run",
        "run.1",
        &NoStore,
    );
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    assert_ne!(fence(&call), before);
}

#[test]
fn an_unsettled_device_run_holds_its_footprint_after_reopening_the_journal() {
    use bigip_adaptor::Preview;
    use bigip_execution::{AttemptRecord, FileStore, Store};

    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let edits = [ratio(5)];
    let ordinary = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let memory = MemoryStore::default();
    let executor = Executor::new(&memory, &appliance);
    for route in [
        bigip_adaptor::codec::tmsh::PROVISION_ROUTE,
        "route:rest-onboarding:1",
        "route:rest-extension-package:1",
    ] {
        let mut unit = ordinary.units_for_execution()[0].clone();
        unit.route = route.into();
        let refused = executor
            .admit("device-wide", &Preview::from_units(vec![unit]), &edits)
            .unwrap_err();
        assert_eq!(refused.code, "bigip.qualify.capability", "{route}");
    }
    let mut device_unit = ordinary.units_for_execution()[0].clone();
    device_unit.route = bigip_adaptor::codec::tmsh::PROVISION_ROUTE.into();
    let device_wide = Preview::from_units(vec![device_unit]);
    let directory =
        std::env::temp_dir().join(format!("bigip-slice-device-gate-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();

    let (writer, competing) = {
        let journal = FileStore::open(&directory).unwrap();
        let executor = Executor::new(&journal, &appliance);
        let writer = executor.admit("device-wide", &device_wide, &edits).unwrap();
        let competing = executor.admit("ordinary", &ordinary, &edits).unwrap();

        // Simulate process death after the possible submission was recorded,
        // before the final disposition could be written.
        let mut record = executor.status(&writer).unwrap();
        record.attempts.push(AttemptRecord {
            id: format!("{}.1", record.id),
            unit: record.units[0].clone(),
            receipt: Some(
                Receipt::Single {
                    step: 1,
                    sent: true,
                }
                .to_json(),
            ),
            revoked: false,
            index: 0,
        });
        journal.put(&record).unwrap();
        (writer, competing)
    };

    let journal = FileStore::open(&directory).unwrap();
    let executor = Executor::new(&journal, &appliance);
    let before = device.state().log.len();
    let blocked = executor.drive(&call, &competing).unwrap_err();
    assert_eq!(blocked.code, "bigip.lock.held");
    assert!(blocked.message.contains(&writer.0));
    assert_eq!(device.state().log.len(), before);
    assert_eq!(executor.status(&competing).unwrap().attempts.len(), 0);

    // Re-admission with the same request must keep the original attempt.
    assert_eq!(
        executor
            .admit("device-wide", &device_wide, &edits)
            .unwrap()
            .0,
        writer.0
    );
    let mut settled = executor.status(&writer).unwrap();
    assert_eq!(settled.attempts.len(), 1);
    settled.state = RunState::Satisfied;
    journal.put(&settled).unwrap();

    assert_eq!(
        executor.drive(&call, &competing).unwrap().state,
        RunState::Committed
    );
    assert_eq!(device.ratio(POOL, WEB1), Some(5));

    // A distinct journal cannot see the durable reservation, even when both
    // executors use the same authority and the same request ID.
    settled.state = RunState::InDoubt;
    journal.put(&settled).unwrap();
    let foreign_journal = FileStore::open(&directory.join("independent")).unwrap();
    let foreign = Executor::new(&foreign_journal, &appliance);
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let edits = [ratio(6)];
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let competing = foreign.admit("device-wide", &preview, &edits).unwrap();
    assert_eq!(competing.0, writer.0);
    assert_eq!(
        foreign.drive(&call, &competing).unwrap().state,
        RunState::Committed
    );
    assert_eq!(device.ratio(POOL, WEB1), Some(6));
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn an_unsettled_group_push_blocks_ordinary_device_execution() {
    use bigip_adaptor::baseline::ha::{GroupAudit, GroupSync, Revision};
    use bigip_execution::{
        FileStore, Store,
        config_sync::{Record, State, id_for},
    };

    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let edits = [ratio(5)];
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let directory =
        std::env::temp_dir().join(format!("bigip-slice-config-sync-{}", std::process::id()));
    let store = FileStore::open(&directory).unwrap();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("ordinary", &preview, &edits).unwrap();
    let revision = |id| Revision {
        originator: "/Common/writer".into(),
        id,
        device_data_id: 1,
        timestamp: id,
    };
    let mut group = Record {
        id: id_for("push"),
        intent: GroupSync {
            writer: "writer".into(),
            previous: revision(1),
            target: GroupAudit {
                group: "/Common/pair".into(),
                peers: std::collections::BTreeMap::from([
                    ("writer".into(), "/Common/writer".into()),
                    (appliance.authority().into(), "/Common/receiver".into()),
                ]),
                expected: revision(2),
            },
        },
        delta: None,
        state: State::Attempted,
        acknowledged: false,
        evidence: None,
    };
    store.put_config_sync(&group).unwrap();
    let before = device.state().log.len();
    let error = executor.drive(&call, &run).unwrap_err();
    assert_eq!(error.code, "bigip.lock.held");
    assert_eq!(device.state().log.len(), before);

    group.state = State::NotSent;
    store.put_config_sync(&group).unwrap();
    assert_eq!(
        executor.drive(&call, &run).unwrap().state,
        RunState::Committed
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn concurrent_admissions_do_not_replace_a_run_with_another_preview() {
    use bigip_execution::FileStore;
    use std::sync::Barrier;

    let appliance = appliance(&device());
    let call = Call::new();
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let directory = std::env::temp_dir().join(format!("bigip-slice-admit-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let start = Barrier::new(2);
    std::thread::scope(|scope| {
        let admit = |value| {
            let journal = FileStore::open(&directory).unwrap();
            let executor = Executor::new(&journal, &appliance);
            let edits = [ratio(value)];
            let preview = appliance
                .qualify(&Call::new(), &appliance.preview(&view, &edits), &edits)
                .unwrap();
            start.wait();
            executor
                .admit("competing-request", &preview, &edits)
                .map(|run| (run, preview.digest()))
        };
        let left = scope.spawn(move || admit(5));
        let right = scope.spawn(move || admit(7));
        let (winner, refused) = match (left.join().unwrap(), right.join().unwrap()) {
            (Ok(winner), Err(refused)) | (Err(refused), Ok(winner)) => (winner, refused),
            (left, right) => panic!("expected one admission, got {left:?} and {right:?}"),
        };
        assert_eq!(refused.code, "bigip.request.reused");
        let (run, digest) = winner;
        let journal = FileStore::open(&directory).unwrap();
        assert_eq!(
            Executor::new(&journal, &appliance)
                .status(&run)
                .unwrap()
                .digest,
            digest
        );
    });
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
#[cfg_attr(
    fixture_deferred_switch,
    ignore = "needs an overlay without the deferred group switch"
)]
fn a_deferred_switch_without_its_capability_is_refused() {
    use bigip_execution::Store;

    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let store = MemoryStore::default();
    let edits = [ratio(5)];
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let error = Executor::new(&store, &appliance)
        .for_estate(Some("unqualified"))
        .admit_deferred_group_switch(&call, "unqualified/writer", &preview, &edits)
        .unwrap_err();
    assert_eq!(error.code, "bigip.qualify.capability");
    assert_eq!(store.all().unwrap().len(), 0);
}

#[test]
#[cfg_attr(
    not(fixture_deferred_switch),
    ignore = "needs the deferred group switch"
)]
fn a_deferred_fenced_switch_writes_nothing_until_its_estate_decides() {
    use bigip_execution::estate::{EstateRecord, EstateState, ReleasePolicy};
    use bigip_execution::{FileStore, Store};

    let directory =
        std::env::temp_dir().join(format!("bigip-deferred-switch-{}", std::process::id()));
    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let store = FileStore::open(&directory).unwrap();
    let edits = [ratio(5)];
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    for release in ["abort", "commit"] {
        let request = format!("{release}/writer");
        let mut record = EstateRecord::new(
            release,
            "edge",
            ReleasePolicy::Retry,
            &[("east-a".into(), request.clone())],
        );
        record.participants[0].sync = Some(deferred_switch_group());
        store.put_estate(&record).unwrap();
        let scoped = Executor::new(&store, &appliance).for_estate(Some(&record.id));
        let before = device.state().log.len();
        let run = scoped
            .admit_deferred_group_switch(&call, &request, &preview, &edits)
            .unwrap();
        record.participants[0].run = Some(run.0.clone());
        record.state = EstateState::Prepared;
        store.put_estate(&record).unwrap();
        let state = scoped.status(&run).unwrap();
        assert_eq!(state.state, RunState::Admitted);
        assert_eq!(state.locks.len(), 0);
        assert_eq!(
            scoped.drive(&call, &run).unwrap_err().code,
            "bigip.run.prepared"
        );
        assert!(
            device.state().log[before..]
                .iter()
                .all(|(method, _)| method == "GET")
        );

        if release == "abort" {
            assert_eq!(scoped.stop(&run).unwrap().state, RunState::Stopped);
            assert!(
                device.state().log[before..]
                    .iter()
                    .all(|(method, _)| method == "GET")
            );
            record.state = EstateState::Aborted;
            store.put_estate(&record).unwrap();
            continue;
        }

        record.state = EstateState::Decided;
        record.decision = Some(1);
        store.put_estate(&record).unwrap();
        let reopened = FileStore::open(&directory).unwrap();
        let executor = Executor::new(&reopened, &appliance);
        assert_eq!(
            executor.drive(&call, &run).unwrap_err().code,
            "bigip.run.prepared"
        );
        let committed = executor
            .for_estate(Some(&record.id))
            .drive(&call, &run)
            .unwrap();
        assert_eq!(committed.state, RunState::Committed);
        assert_eq!(committed.locks.len(), 0);
        assert_eq!(device.ratio(POOL, WEB1), Some(5));
        assert_eq!(device.state().commits, 1);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

fn deferred_switch_group() -> bigip_execution::estate::SyncParticipant {
    use bigip_adaptor::baseline::ha::{GroupAudit, Revision};
    use bigip_execution::estate::SyncParticipant;

    SyncParticipant {
        before: GroupAudit {
            group: "/Common/pair".into(),
            peers: [
                ("east-a".into(), "/Common/a".into()),
                ("east-b".into(), "/Common/b".into()),
            ]
            .into(),
            expected: Revision {
                originator: "/Common/a".into(),
                id: 1,
                device_data_id: 1,
                timestamp: 1,
            },
        },
        traffic_group: None,
        expected: None,
        evidence: None,
        serving: None,
    }
}

#[cfg(unix)]
#[test]
fn a_shared_authority_namespace_rejects_split_journals_before_writes() {
    use bigip_execution::FileStore;
    use std::{fs, os::unix::fs::symlink};

    let root = std::env::temp_dir().join(format!("bigip-journal-scope-{}", std::process::id()));
    let namespace = root.join("scope");
    let primary = root.join("journal");
    let second = root.join("split");
    let alias = root.join("journal-alias");
    fs::create_dir_all(&namespace).unwrap();
    let store = FileStore::open_scoped(&primary, &namespace).unwrap();
    symlink(&primary, &alias).unwrap();
    FileStore::open_scoped(&alias, &namespace).unwrap();

    let error = FileStore::open_scoped(&second, &namespace).unwrap_err();
    assert_eq!(error.code, "bigip.journal.estate");
    assert!(error.message.contains("another journal"));

    let device = device();
    let appliance = appliance(&device);
    let call = Call::new();
    let edits = [ratio(5)];
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance
        .qualify(&call, &appliance.preview(&view, &edits), &edits)
        .unwrap();
    let executor = Executor::new(&store, &appliance);
    let run = executor.admit("scoped-writer", &preview, &edits).unwrap();

    // Replace the namespace after admission. The open executor must fail
    // before native dispatch rather than silently bind the replacement.
    fs::rename(&namespace, root.join("original-scope")).unwrap();
    fs::create_dir(&namespace).unwrap();
    let before = device.state().log.len();
    let error = executor.drive(&call, &run).unwrap_err();
    assert_eq!(error.code, "bigip.journal.estate");
    assert_eq!(device.state().log.len(), before);
    assert_eq!(device.ratio(POOL, WEB1), Some(2));

    // An ordinary journal does not require the opt-in namespace.
    FileStore::open(&second).unwrap();
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn concurrent_scoped_openers_claim_only_one_journal() {
    use bigip_execution::FileStore;
    use std::{fs, sync::Barrier, thread};

    let root =
        std::env::temp_dir().join(format!("bigip-journal-scope-race-{}", std::process::id()));
    let namespace = root.join("scope");
    let journals = [root.join("first"), root.join("second")];
    fs::create_dir_all(&namespace).unwrap();
    let start = Barrier::new(journals.len());
    let opened = thread::scope(|scope| {
        journals
            .each_ref()
            .map(|journal| {
                let namespace = &namespace;
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    FileStore::open_scoped(journal, namespace)
                })
            })
            .map(|thread| thread.join().unwrap())
    });
    let mut winners = 0;
    for (journal, result) in journals.iter().zip(opened) {
        match result {
            Ok(_) => {
                winners += 1;
                FileStore::open_scoped(journal, &namespace).unwrap();
            }
            Err(error) => {
                assert_eq!(error.code, "bigip.journal.estate");
                assert!(FileStore::open_scoped(journal, &namespace).is_err());
            }
        }
    }
    assert_eq!(winners, 1);
    fs::remove_dir_all(&root).unwrap();
}

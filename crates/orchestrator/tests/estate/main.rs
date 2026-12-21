// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod application;
mod placed;
mod secrets;
mod support;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Delivery, Problem, Report};
use bigip_object::ObjectId;
use bigip_orchestrator::estate::lifecycle::{Change, CheckedChange, Observation, WriteResult};
use bigip_orchestrator::estate::{
    Backend, BackendError, DeployError, Journal, JournalStore, Manifest, Mode, ObservationSource,
    Plan, RetirementInventory, RetirementObject, StepState, SweepResult, VirtualTransaction,
};
use serde_json::{Value, json};

use support::{Fixture, absent, manifest, object};

#[derive(Default)]
struct Store {
    saved: Option<Vec<u8>>,
    fail_at_intent: bool,
    fail_at_complete: bool,
}

impl JournalStore for Store {
    fn checkpoint(&mut self, journal: &Journal) -> Result<(), BackendError> {
        if self.fail_at_complete && journal.mode() == Mode::Complete {
            return Err("cannot checkpoint completion".into());
        }
        if self.fail_at_intent
            && journal
                .states()
                .iter()
                .any(|state| matches!(state, StepState::Submitting { .. }))
        {
            return Err("storage unavailable".into());
        }
        self.saved = Some(serde_json::to_vec(journal).unwrap());
        Ok(())
    }
}

#[test]
fn estate_publishes_last_and_repeated_apply_is_read_only() {
    let manifest = manifest();
    let publication = manifest.publication.clone();
    let plan = Plan::build(manifest).unwrap();
    let mut journal = Journal::new(&plan);
    let mut backend = Fixture::default();
    let mut store = Store::default();
    let mut coordinator = VirtualTransaction::new(&plan, &mut backend, &mut store);
    coordinator.apply(&mut journal).unwrap();
    coordinator.apply(&mut journal).unwrap();
    assert_eq!(journal.mode(), Mode::Complete);
    assert_eq!(backend.writes.len(), plan.steps().len());
    assert_eq!(backend.writes.last(), Some(&(publication, false)));
}

#[test]
fn estate_blocks_bad_plan_and_never_writes_without_persisted_intent() {
    let mut invalid = manifest();
    invalid.sites.pop();
    assert!(Plan::build(invalid).is_err());
    let plan = Plan::build(manifest()).unwrap();
    let mut journal = Journal::new(&plan);
    let mut backend = Fixture::default();
    let mut store = Store {
        fail_at_intent: true,
        ..Store::default()
    };
    assert!(matches!(
        VirtualTransaction::new(&plan, &mut backend, &mut store).apply(&mut journal),
        Err(DeployError::Storage(_))
    ));
    assert_eq!(backend.writes.len(), 0);
}

#[test]
fn estate_reconciles_lost_response_and_protects_its_dependencies() {
    let manifest = manifest();
    let west = manifest.sites[0].listener.clone();
    let publication = manifest.publication.clone();
    let plan = Plan::build(manifest).unwrap();
    let mut journal = Journal::new(&plan);
    let mut backend = Fixture {
        fail: Some(west.clone()),
        fail_after_apply: true,
        ..Fixture::default()
    };
    let mut store = Store::default();
    let result = VirtualTransaction::new(&plan, &mut backend, &mut store).apply(&mut journal);
    assert!(
        matches!(result, Err(DeployError::ApplyFailed { pending, .. }) if pending.iter().any(|row| row.object == west))
    );
    assert!(
        !backend
            .writes
            .iter()
            .any(|(id, undo)| !undo && id == &publication)
    );
    assert!(
        !backend
            .writes
            .iter()
            .any(|(id, undo)| *undo && id.authority == "west")
    );
    let mut resumed = serde_json::from_slice(store.saved.as_ref().unwrap()).unwrap();
    backend.unavailable = None;
    assert_eq!(
        VirtualTransaction::new(&plan, &mut backend, &mut store)
            .rollback(&mut resumed)
            .unwrap()
            .len(),
        0
    );
    assert_eq!(resumed.mode(), Mode::RolledBack);
    assert_eq!(
        backend
            .writes
            .iter()
            .filter(|(id, undo)| id == &west && !undo)
            .count(),
        1
    );
}

#[test]
fn virtual_transaction_restores_ltm_after_a_rejected_wide_ip_change() {
    let manifest = manifest();
    let listener = manifest.sites[0].listener.clone();
    let publication = manifest.publication.clone();
    let plan = Plan::build(manifest).unwrap();
    let mut journal = Journal::new(&plan);
    let mut backend = Fixture {
        fail: Some(publication.clone()),
        ..Fixture::default()
    };
    let old_listener = json!({"value": "previous listener"});
    backend.values.insert(
        listener.clone(),
        Observation::Present {
            revision: "old".into(),
            owner: Some("checkout".into()),
            value: old_listener.clone(),
            restorable: true,
        },
    );
    let mut store = Store::default();
    let result = VirtualTransaction::new(&plan, &mut backend, &mut store).apply(&mut journal);

    assert!(matches!(result, Err(DeployError::ApplyFailed { pending, .. }) if pending.is_empty()));
    assert_eq!(journal.mode(), Mode::RolledBack);
    let attempted_publication = backend
        .writes
        .iter()
        .position(|(id, _)| id == &publication)
        .unwrap();
    assert!(backend.writes[..attempted_publication].contains(&(listener.clone(), false)));
    assert!(backend.writes[attempted_publication + 1..].contains(&(listener.clone(), true)));
    assert!(
        matches!(&backend.values[&listener], Observation::Present { value, .. } if *value == old_listener)
    );
    assert!(!backend.values.contains_key(&publication));
}

#[test]
fn estate_withdraws_publication_and_waits_for_drain_before_restoring_sites() {
    let manifest = manifest();
    let publication = manifest.publication.clone();
    let plan = Plan::build(manifest).unwrap();
    let mut journal = Journal::new(&plan);
    let mut backend = Fixture {
        fail_drain: true,
        ..Fixture::default()
    };
    let mut store = Store::default();
    let mut coordinator = VirtualTransaction::new(&plan, &mut backend, &mut store);
    coordinator.apply(&mut journal).unwrap();
    let pending = coordinator.rollback(&mut journal).unwrap();
    assert_eq!(pending.len(), plan.steps().len());
    assert_eq!(backend.writes.len(), plan.steps().len() + 1);
    assert_eq!(backend.writes.last(), Some(&(publication.clone(), true)));
    backend.fail_drain = false;
    assert_eq!(
        VirtualTransaction::new(&plan, &mut backend, &mut store)
            .rollback(&mut journal)
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        backend
            .writes
            .iter()
            .filter(|(id, undo)| id == &publication && *undo)
            .count(),
        1
    );
}

#[test]
fn retirement_rechecks_ownership_and_incoming_references_before_sweeping() {
    let manifest = manifest();
    let authority = &manifest.authorities["east"];
    let pool = object("east", "ltm/pool", "/Common/old", &[]).id;
    let virtual_id = object("east", "ltm/virtual", "/Common/old", &[]).id;
    let observed = Observation::Present {
        revision: "1".into(),
        owner: Some("checkout".into()),
        value: json!({}),
        restorable: true,
    };
    let old = RetirementObject {
        observation: observed.clone(),
        references: BTreeSet::new(),
        eligible_after: Some(5),
    };
    let listener = RetirementObject {
        references: BTreeSet::from([pool.clone()]),
        ..old.clone()
    };
    let mut inventory = RetirementInventory {
        complete: true,
        roots: BTreeSet::new(),
        objects: BTreeMap::from([(pool, old), (virtual_id.clone(), listener)]),
    };
    let candidates = inventory.candidates("checkout", 5);
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].object, virtual_id);
    let mut backend = Fixture {
        values: BTreeMap::from([(virtual_id.clone(), observed)]),
        ..Fixture::default()
    };
    inventory.roots.insert(virtual_id);
    assert_eq!(
        candidates[0]
            .sweep(&inventory, 5, authority, &mut backend, |_| panic!(
                "protected object"
            ))
            .unwrap(),
        SweepResult::Refused {
            reason: "the object is not a candidate in the new inventory".into()
        }
    );
    inventory.roots.clear();
    assert_eq!(
        candidates[0]
            .sweep(&inventory, 5, authority, &mut backend, |_| Ok(()))
            .unwrap(),
        SweepResult::Removed
    );
    assert_eq!(
        candidates[0]
            .sweep(&inventory, 5, authority, &mut backend, |_| panic!(
                "already absent"
            ))
            .unwrap(),
        SweepResult::AlreadyAbsent
    );
}

#[test]
fn estate_rechecks_site_health_at_publication_and_reverses_safe_work() {
    let manifest = manifest();
    let east = manifest.sites[1].listener.clone();
    let publication = manifest.publication.clone();
    let plan = Plan::build(manifest).unwrap();
    let mut journal = Journal::new(&plan);
    let mut backend = Fixture {
        fail_at_barrier: Some(east),
        ..Fixture::default()
    };
    let mut store = Store::default();
    let result = VirtualTransaction::new(&plan, &mut backend, &mut store).apply(&mut journal);
    assert!(matches!(result, Err(DeployError::ApplyFailed { pending, .. }) if pending.is_empty()));
    assert_eq!(journal.mode(), Mode::RolledBack);
    assert!(!backend.writes.iter().any(|(id, _)| id == &publication));
    assert!(backend.values.values().all(Observation::is_absent));
}

#[test]
fn an_unknown_site_blocks_publication_in_the_preview() {
    let manifest = manifest();
    let west = manifest.sites[0].listener.clone();
    let plan = Plan::build(manifest).unwrap();
    let mut observed = plan
        .steps()
        .iter()
        .map(|step| (step.object.id.clone(), absent("0")))
        .collect::<BTreeMap<_, _>>();
    observed.remove(&west);
    let steps = plan.preview(&observed);
    let publication = steps.last().unwrap();
    assert!(publication.activation);
    assert_eq!(
        serde_json::to_value(publication.action).unwrap(),
        json!({"action": "blocked", "reason": "a dependency is blocked"})
    );
}

/// Gives the same answer to every read, and records each requested writer.
struct Reader {
    answer: Result<Observation, Problem>,
    writers: RefCell<BTreeSet<String>>,
}

impl ObservationSource for Reader {
    fn observe(
        &self,
        writer: &str,
        _: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, Problem> {
        assert!(projection.is_object());
        self.writers.borrow_mut().insert(writer.into());
        self.answer.clone()
    }
}

#[test]
fn a_preview_names_each_failed_read_and_blocks_what_depends_on_it() {
    let reader = |answer| Reader {
        answer,
        writers: RefCell::default(),
    };
    let east = reader(Ok(absent("0")));
    let west = reader(Err(Problem::new(
        Class::Denied,
        "bigip.device.access-denied",
        "permission denied",
    )
    .delivered(Delivery::Answered)));
    let plan = Plan::build(manifest()).unwrap();
    let readers: BTreeMap<&str, &dyn ObservationSource> =
        BTreeMap::from([("east", &east as _), ("west", &west as _)]);
    let preview = plan.preview_readers(&readers).unwrap();

    assert_eq!(
        *east.writers.borrow(),
        BTreeSet::from(["east-writer".into()])
    );
    assert_eq!(
        *west.writers.borrow(),
        BTreeSet::from(["west-writer".into()])
    );
    for step in &preview.steps {
        let expected = match step.id.authority.as_str() {
            "east" => "create",
            _ => "blocked",
        };
        assert_eq!(step.action.as_str(), expected, "{}", step.id);
    }
    let failure = |authority: &str| {
        let row = preview
            .diagnostics
            .iter()
            .find(|row| row.id.authority == authority)
            .unwrap();
        (
            &row.problem.message[..],
            row.problem.class,
            row.problem.delivery,
        )
    };
    assert_eq!(
        failure("west"),
        ("permission denied", Class::Denied, Delivery::Answered,)
    );
    assert_eq!(
        failure("dns"),
        (
            "no driver for this authority",
            Class::Unsupported,
            Delivery::NotSent
        )
    );

    let readers: BTreeMap<&str, &dyn ObservationSource> = BTreeMap::from([("north", &east as _)]);
    let error = plan.preview_readers(&readers).unwrap_err();
    assert!(error.to_string().contains("unknown authority north"));
}

#[test]
fn same_baseline_contenders_share_one_fence_without_using_their_desired_state() {
    let source = manifest();
    let target = &source.objects[0].id;
    let authority = &source.authorities[&target.authority];
    let baseline = absent("epoch-12");
    let first = json!({"value": "a"});
    let second = json!({"value": "b"});
    let first_change = CheckedChange {
        object: target,
        expected: &baseline,
        owner: "checkout",
        change: Change::Ensure(&first),
    };
    let second_change = CheckedChange {
        object: target,
        expected: &baseline,
        owner: "other-plan",
        change: Change::Ensure(&second),
    };
    assert_eq!(
        bigip_orchestrator::estate::CooperativeFence::for_change(first_change)
            .unwrap()
            .name(),
        "tcl_lsp_fence_C7HVMSgqWwW0mdXAmcttIIfD73JnqVkJfWxzRHhAC0U"
    );
    assert_eq!(
        bigip_orchestrator::estate::CooperativeFence::for_change(first_change).unwrap(),
        bigip_orchestrator::estate::CooperativeFence::for_change(second_change).unwrap()
    );
    let mut backend = Fixture {
        values: BTreeMap::from([(target.clone(), baseline.clone())]),
        ..Fixture::default()
    };
    assert_eq!(backend.write(authority, first_change), WriteResult::Applied);
    assert_eq!(
        backend.write(authority, second_change),
        WriteResult::Refused("duplicate fence".into())
    );
    assert_eq!(backend.writes.len(), 1);
    let next = absent("epoch-13");
    assert_ne!(
        bigip_orchestrator::estate::CooperativeFence::for_change(first_change).unwrap(),
        bigip_orchestrator::estate::CooperativeFence::for_change(CheckedChange {
            expected: &next,
            ..first_change
        })
        .unwrap()
    );
}

#[test]
fn create_requires_an_authoritative_absence_epoch() {
    let plan = Plan::build(manifest()).unwrap();
    let target = plan.steps()[0].object.id.clone();
    let mut journal = Journal::new(&plan);
    let mut backend = Fixture {
        values: BTreeMap::from([(target, Observation::Absent)]),
        ..Fixture::default()
    };
    let mut store = Store::default();
    let result = VirtualTransaction::new(&plan, &mut backend, &mut store).apply(&mut journal);
    assert!(
        matches!(result, Err(DeployError::ApplyFailed { cause, .. }) if Report::new(&*cause).to_string().contains("absence epoch"))
    );
    assert_eq!(backend.writes.len(), 0);
}

fn bind_workers<'a>(
    manifest: &Manifest,
    workers: &'a mut BTreeMap<String, Fixture>,
) -> bigip_orchestrator::estate::Router<'a> {
    let mut router = bigip_orchestrator::estate::Router::default();
    for (id, worker) in workers {
        router
            .bind(id.clone(), manifest.authorities[id].clone(), worker)
            .unwrap();
    }
    router
}

#[test]
fn estate_router_blocks_a_denied_plan_then_compensates_a_failed_dns_commit() {
    let manifest = manifest();
    let dns_id = manifest.publication.authority.clone();
    let plan = Plan::build(manifest.clone()).unwrap();
    let mut workers: BTreeMap<_, _> = manifest
        .authorities
        .keys()
        .map(|id| (id.clone(), Fixture::default()))
        .collect();
    workers.get_mut(&dns_id).unwrap().denied = Some(manifest.publication.clone());
    let mut store = Store::default();
    {
        let mut router = bind_workers(&manifest, &mut workers);
        let errors = VirtualTransaction::new(&plan, &mut router, &mut store)
            .check()
            .unwrap_err();
        assert_eq!(errors.len(), 1);
        assert!(
            Report::new(&errors[0])
                .to_string()
                .contains("principal cannot perform")
        );
    }
    assert!(store.saved.is_none());
    assert!(workers.values().all(|worker| worker.writes.is_empty()));

    let dns = workers.get_mut(&dns_id).unwrap();
    dns.denied = None;
    dns.fail = Some(manifest.publication.clone());
    let mut journal = Journal::new(&plan);
    {
        let mut router = bind_workers(&manifest, &mut workers);
        let error = VirtualTransaction::new(&plan, &mut router, &mut store)
            .apply(&mut journal)
            .unwrap_err();
        assert!(matches!(error, DeployError::ApplyFailed { pending, .. } if pending.is_empty()));
    }
    assert_eq!(journal.mode(), Mode::RolledBack);
    for site in ["east", "west"] {
        let worker = &workers[site];
        let operations: Vec<_> = worker
            .writes
            .iter()
            .map(|(id, undo)| (id.kind().as_str(), *undo))
            .collect();
        assert_eq!(
            operations,
            [
                ("ltm pool", false),
                ("ltm virtual", false),
                ("ltm virtual", true),
                ("ltm pool", true),
            ]
        );
        assert!(worker.values.values().all(Observation::is_absent));
    }
}

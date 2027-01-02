// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use bigip_adaptor::baseline::ha::{GroupAudit, GroupKind, GroupStatus, GroupSync, Revision};
use bigip_call::{Call, Class, Delivery, Error, Problem};
use bigip_execution::{
    FileStore, Store,
    config_sync::{
        Backend, Delta, DeltaEntry, State, apply, apply_reviewed_delta, id_for,
        inspect_reviewed_delta,
    },
};

const WRITER: &str = "/Common/a";
const PEER: &str = "/Common/b";
const GROUP: &str = "/Common/pair";

fn revision(id: u64) -> Revision {
    Revision {
        originator: WRITER.into(),
        id,
        device_data_id: 1,
        timestamp: id,
    }
}

fn intent() -> GroupSync {
    GroupSync {
        writer: "a".into(),
        previous: revision(1),
        target: GroupAudit {
            group: GROUP.into(),
            peers: BTreeMap::from([("a".into(), WRITER.into()), ("b".into(), PEER.into())]),
            expected: revision(2),
        },
    }
}

struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("bigip-sync-{}-{name}", std::process::id())))
    }

    fn open(&self) -> FileStore {
        FileStore::open(&self.0).unwrap()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Lab<'a> {
    directory: &'a Directory,
    request: &'static str,
    writer_revision: u64,
    peer_revision: u64,
    revision_overrides: BTreeMap<u64, Revision>,
    sends: u32,
    qualified: bool,
    drift_on_qualification: bool,
    delta: Option<Delta>,
    delta_reads: u32,
}

impl Backend for Lab<'_> {
    fn observe(&mut self, _: &Call, authority: &str, group: &str) -> Result<GroupStatus, Error> {
        assert_eq!(group, GROUP);
        let local = if authority == "a" { WRITER } else { PEER };
        let observed = |id| {
            self.revision_overrides
                .get(&id)
                .cloned()
                .unwrap_or_else(|| revision(id))
        };
        Ok(GroupStatus {
            group: group.into(),
            local: local.into(),
            auto_sync: Some(false),
            full_load_on_sync: Some(false),
            kind: Some(GroupKind::SyncFailover),
            members: BTreeMap::from([
                (WRITER.into(), Some(observed(self.writer_revision))),
                (PEER.into(), Some(observed(self.peer_revision))),
            ]),
        })
    }

    fn qualify(&mut self, _: &Call, authority: &str) -> Result<(), Error> {
        assert_eq!(authority, "a");
        self.qualified = true;
        if self.drift_on_qualification {
            self.peer_revision = 3;
        }
        Ok(())
    }

    fn observe_delta(&mut self, _: &Call, intent: &GroupSync) -> Result<Delta, Error> {
        assert_eq!(intent.writer, "a");
        assert!(self.qualified);
        self.delta_reads += 1;
        Ok(self.delta.clone().unwrap())
    }

    fn push(&mut self, _: &Call, group: &str) -> Result<(), Problem> {
        assert!(self.qualified);
        assert_eq!(group, GROUP);
        let pending = self
            .directory
            .open()
            .get_config_sync(&id_for(self.request))
            .unwrap()
            .unwrap();
        assert_eq!(pending.state, State::Attempted);
        self.sends += 1;
        Err(Problem::new(
            Class::Unavailable,
            "bigip.commit.unknown",
            "fixture lost the reply",
        )
        .delivered(Delivery::MaybeDelivered))
    }
}

#[test]
fn possible_send_reserves_both_peers_and_is_never_replayed_after_reopen() {
    let directory = Directory::new("recover");
    let mut lab = Lab {
        directory: &directory,
        request: "push",
        writer_revision: 2,
        peer_revision: 1,
        revision_overrides: BTreeMap::new(),
        sends: 0,
        qualified: false,
        drift_on_qualification: false,
        delta: None,
        delta_reads: 0,
    };
    let call = Call::new();
    let intent = intent();
    let error = apply(&directory.open(), &mut lab, &call, "push", &intent, true).unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));

    let store = directory.open();
    let error = apply(&store, &mut lab, &call, "other", &intent, true).unwrap_err();
    assert_eq!(error.problem().class, Class::Conflict);
    let error = apply(&store, &mut lab, &call, "push", &intent, true).unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));

    lab.peer_revision = 2;
    lab.qualified = false;
    let record = apply(&directory.open(), &mut lab, &call, "push", &intent, false).unwrap();
    assert_eq!(record.state, State::Satisfied);
    assert!(!record.acknowledged);
    assert!(record.evidence.unwrap().converged);
    assert!(!lab.qualified);
    assert_eq!(lab.sends, 1);

    let mut changed = intent;
    changed.previous = revision(3);
    let error = apply(&store, &mut lab, &call, "push", &changed, false).unwrap_err();
    assert_eq!(error.problem().class, Class::Conflict);
}

#[test]
fn requires_receiving_save_acceptance_and_revalidates_after_qualification() {
    let directory = Directory::new("drift");
    let mut lab = Lab {
        directory: &directory,
        request: "push",
        writer_revision: 2,
        peer_revision: 1,
        revision_overrides: BTreeMap::new(),
        sends: 0,
        qualified: false,
        drift_on_qualification: true,
        delta: None,
        delta_reads: 0,
    };
    let store = directory.open();
    let call = Call::new();
    let intent = intent();
    let error = apply(&store, &mut lab, &call, "push", &intent, false).unwrap_err();
    assert_eq!(error.problem().code, "bigip.preview.irreversible");
    assert!(!lab.qualified);
    let error = apply(&store, &mut lab, &call, "push", &intent, true).unwrap_err();
    assert_eq!(error.problem().class, Class::Stale);
    assert!(lab.qualified);
    assert_eq!(lab.sends, 0);
    assert!(store.get_config_sync(&id_for("push")).unwrap().is_none());
}

#[test]
fn the_restored_configuration_uses_a_new_revision_and_separate_push_receipt() {
    let directory = Directory::new("restore");
    let mut lab = Lab {
        directory: &directory,
        request: "push",
        writer_revision: 2,
        peer_revision: 1,
        revision_overrides: BTreeMap::new(),
        sends: 0,
        qualified: false,
        drift_on_qualification: false,
        delta: None,
        delta_reads: 0,
    };
    let call = Call::new();
    let forward = intent();
    let error = apply(&directory.open(), &mut lab, &call, "push", &forward, true).unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));
    lab.peer_revision = 2;
    apply(&directory.open(), &mut lab, &call, "push", &forward, true).unwrap();

    // A checked inverse returns the old configuration at a new writer revision.
    // The push must use the converged forward revision as its receiver baseline.
    let mut restore = forward.clone();
    restore.previous = forward.target.expected.clone();
    restore.target.expected = revision(3);
    lab.writer_revision = 3;
    lab.request = "restore";
    let stale = apply(&directory.open(), &mut lab, &call, "push", &restore, true).unwrap_err();
    assert_eq!(stale.problem().class, Class::Conflict);
    let error = apply(
        &directory.open(),
        &mut lab,
        &call,
        "restore",
        &restore,
        true,
    )
    .unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));
    let reopened = directory.open();
    let error = apply(&reopened, &mut lab, &call, "restore", &restore, true).unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));
    assert_eq!(lab.sends, 2);

    lab.peer_revision = 3;
    let record = apply(&reopened, &mut lab, &call, "restore", &restore, true).unwrap();
    assert_eq!(record.state, State::Satisfied);
    assert_eq!(record.evidence.unwrap().expected, revision(3));
    assert_eq!(lab.sends, 2);
}

#[test]
fn the_group_reservation_admits_only_the_durably_recorded_next_inverse() {
    use bigip_execution::estate::{
        Compensation, EstateRecord, EstateState, Phase, ReleasePolicy, SyncParticipant,
        check_reserved, record_group_inverse,
    };
    use bigip_execution::{RunRecord, RunState, run_id};

    fn recorded_run(request: &str, state: RunState) -> RunRecord {
        serde_json::from_value(serde_json::json!({
            "id": run_id(request),
            "request_id": request,
            "authority": "a",
            "digest": "fixture",
            "edits": [],
            "units": [],
            "attempts": [],
            "state": state,
            "released": false
        }))
        .unwrap()
    }

    let directory = Directory::new("inverse-admission");
    let store = directory.open();
    let mut estate = EstateRecord::new(
        "release",
        "stage",
        ReleasePolicy::Revert,
        &[
            ("a".into(), "original".into()),
            ("dns".into(), "traffic".into()),
            ("next".into(), "after-traffic".into()),
        ],
    );
    let original = recorded_run("original", RunState::Committed);
    let mut inverse = recorded_run(&format!("revert-{}", original.id), RunState::Admitted);
    inverse.deferred_estate = Some(estate.id.clone());
    estate.participants[0].run = Some(original.id.clone());
    estate.participants[0].phase = Phase::Switched;
    let mut group = intent().target;
    group.expected = revision(3);
    let mut lab = Lab {
        directory: &directory,
        request: "unused",
        writer_revision: 3,
        peer_revision: 3,
        revision_overrides: BTreeMap::new(),
        sends: 0,
        qualified: false,
        drift_on_qualification: false,
        delta: None,
        delta_reads: 0,
    };
    let evidence = group
        .inspect(|authority, name| lab.observe(&Call::new(), authority, name))
        .unwrap();
    estate.participants[0].sync = Some(SyncParticipant {
        before: intent().target,
        traffic_group: None,
        expected: Some(revision(3)),
        evidence: Some(evidence),
        serving: None,
    });
    estate.participants[1].phase = Phase::Refused;
    estate.participants[2].phase = Phase::Prepared;
    estate.state = EstateState::Decided;
    estate.decision = Some(1);
    estate.compensation = Some(Compensation {
        refused_participant: 1,
    });
    store.put(&original).unwrap();
    store.put(&inverse).unwrap();
    store.put_estate(&estate).unwrap();

    let blocked = record_group_inverse(&store, &mut estate, 0, &inverse.id).unwrap_err();
    assert_eq!(blocked.code, "bigip.lock.held");
    estate.participants[2].phase = Phase::Aborted;
    store.put_estate(&estate).unwrap();
    assert!(check_reserved(&store, "a", Some((&estate.id, &inverse.id))).is_err());
    assert!(record_group_inverse(&store, &mut estate, 0, &run_id("unrelated")).is_err());
    record_group_inverse(&store, &mut estate, 0, &inverse.id).unwrap();

    let reopened = directory.open();
    let mut recovered = reopened.get_estate(&estate.id).unwrap().unwrap();
    assert_eq!(
        recovered.participants[0].revert.as_deref(),
        Some(inverse.id.as_str())
    );
    assert!(check_reserved(&reopened, "a", Some((&estate.id, &inverse.id))).is_ok());
    assert!(check_reserved(&reopened, "b", Some((&estate.id, &inverse.id))).is_err());
    assert!(check_reserved(&reopened, "a", Some(("other-estate", &inverse.id))).is_err());
    assert!(check_reserved(&reopened, "a", Some((&estate.id, &run_id("unrelated")))).is_err());

    let mut uncertain = inverse;
    uncertain.state = RunState::InDoubt;
    reopened.put(&uncertain).unwrap();
    record_group_inverse(&reopened, &mut recovered, 0, &uncertain.id).unwrap();
    assert_eq!(
        reopened.get(&uncertain.id).unwrap().unwrap().state,
        RunState::InDoubt
    );
}

#[test]
fn a_restarted_revision_counter_requires_the_exact_observed_delta() {
    let directory = Directory::new("restarted-counter");
    let store = directory.open();
    let mut intent = intent();
    intent.previous = revision(1265);
    intent.target.expected = Revision {
        timestamp: 1266,
        ..revision(7)
    };
    let approved = Delta {
        group: GROUP.into(),
        writer: intent.writer.clone(),
        previous: intent.previous.clone(),
        pending: intent.target.expected.clone(),
        complete: true,
        entries: [DeltaEntry::pool_description("/P/shop", "before", "after")].into(),
    };
    let mut lab = Lab {
        directory: &directory,
        request: "push",
        writer_revision: 7,
        peer_revision: 1265,
        revision_overrides: [(7, intent.target.expected.clone())].into(),
        sends: 0,
        qualified: false,
        drift_on_qualification: false,
        delta: Some(approved.clone()),
        delta_reads: 0,
    };
    let call = Call::new();
    let error = apply(&store, &mut lab, &call, "manual", &intent, true).unwrap_err();
    assert_eq!(error.problem().class, Class::Invalid);
    assert_eq!((lab.sends, lab.delta_reads), (0, 0));

    let mut backwards = intent.clone();
    backwards.target.expected.timestamp = 1250;
    let mut old = approved.clone();
    old.pending = backwards.target.expected.clone();
    let error =
        apply_reviewed_delta(&store, &mut lab, &call, "older", &backwards, &old).unwrap_err();
    assert_eq!(error.problem().class, Class::Invalid);

    let mut incomplete = approved.clone();
    incomplete.complete = false;
    lab.delta = Some(incomplete);
    let error =
        apply_reviewed_delta(&store, &mut lab, &call, "push", &intent, &approved).unwrap_err();
    assert_eq!(error.problem().class, Class::Stale);
    assert_eq!(lab.sends, 0);
    assert!(store.get_config_sync(&id_for("push")).unwrap().is_none());

    lab.delta = Some(approved.clone());
    let error =
        apply_reviewed_delta(&store, &mut lab, &call, "push", &intent, &approved).unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));
    lab.peer_revision = 7;
    let completed = inspect_reviewed_delta(&store, &mut lab, &call, "push", &intent, &approved)
        .unwrap()
        .unwrap();
    assert!(completed.evidence.unwrap().converged);
    assert_eq!(lab.sends, 1);
}

#[test]
fn exact_sync_requires_the_entire_owned_delta_and_reopens_the_same_attempt() {
    let directory = Directory::new("exact");
    let intent = intent();
    let approved = Delta {
        group: GROUP.into(),
        writer: intent.writer.clone(),
        previous: intent.previous.clone(),
        pending: intent.target.expected.clone(),
        complete: true,
        entries: BTreeSet::from([DeltaEntry {
            kind: "ltm/pool".into(),
            object: "/P/shop".into(),
            path: vec!["members".into(), "/P/192.0.2.21:8080".into()],
            before: None,
            after: Some([1; 32]),
        }]),
    };
    let mut extra = approved.clone();
    extra.entries.insert(DeltaEntry {
        kind: "asm/policy".into(),
        object: "/P/other-owner".into(),
        path: vec!["enforcement-mode".into()],
        before: Some([2; 32]),
        after: Some([3; 32]),
    });
    let mut partial = approved.clone();
    partial.complete = false;
    let mut lab = Lab {
        directory: &directory,
        request: "push",
        writer_revision: 2,
        peer_revision: 1,
        revision_overrides: BTreeMap::new(),
        sends: 0,
        qualified: false,
        drift_on_qualification: false,
        delta: None,
        delta_reads: 0,
    };
    let call = Call::new();
    let missing = inspect_reviewed_delta(
        &directory.open(),
        &mut lab,
        &call,
        "push",
        &intent,
        &approved,
    )
    .unwrap();
    assert!(missing.is_none());
    assert_eq!((lab.sends, lab.delta_reads), (0, 0));
    assert!(!lab.qualified);
    for observed in [extra, partial] {
        lab.delta = Some(observed);
        let store = directory.open();
        let error =
            apply_reviewed_delta(&store, &mut lab, &call, "push", &intent, &approved).unwrap_err();
        assert_eq!(error.problem().class, Class::Stale);
        assert!(store.get_config_sync(&id_for("push")).unwrap().is_none());
        assert_eq!(lab.sends, 0);
    }
    assert_eq!(lab.delta_reads, 2);
    lab.delta = Some(approved.clone());
    let error = apply_reviewed_delta(
        &directory.open(),
        &mut lab,
        &call,
        "push",
        &intent,
        &approved,
    )
    .unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));
    let store = directory.open();
    let attempted = store.get_config_sync(&id_for("push")).unwrap().unwrap();
    assert_eq!(attempted.delta.as_ref(), Some(&approved));
    assert_eq!(attempted.state, State::Attempted);
    let error = apply(&store, &mut lab, &call, "push", &intent, true).unwrap_err();
    assert_eq!(error.problem().class, Class::Conflict);
    lab.qualified = false;
    lab.delta = None;
    let error =
        inspect_reviewed_delta(&store, &mut lab, &call, "push", &intent, &approved).unwrap_err();
    assert!(matches!(error, Error::InDoubt(_)));
    lab.peer_revision = 2;
    let done = inspect_reviewed_delta(&store, &mut lab, &call, "push", &intent, &approved)
        .unwrap()
        .unwrap();
    assert!(done.evidence.unwrap().converged);
    assert_eq!(lab.sends, 1);
    assert_eq!(lab.delta_reads, 3);
}

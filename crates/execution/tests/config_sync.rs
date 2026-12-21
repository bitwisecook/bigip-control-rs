// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::BTreeMap, path::PathBuf};

use bigip_adaptor::baseline::ha::{GroupAudit, GroupKind, GroupStatus, GroupSync, Revision};
use bigip_call::{Call, Class, Delivery, Error, Problem};
use bigip_execution::{
    FileStore, Store,
    config_sync::{Backend, State, apply, id_for},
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
    sends: u32,
    qualified: bool,
    drift_on_qualification: bool,
}

impl Backend for Lab<'_> {
    fn observe(&mut self, _: &Call, authority: &str, group: &str) -> Result<GroupStatus, Error> {
        assert_eq!(group, GROUP);
        let local = if authority == "a" { WRITER } else { PEER };
        Ok(GroupStatus {
            group: group.into(),
            local: local.into(),
            auto_sync: Some(false),
            full_load_on_sync: Some(false),
            kind: Some(GroupKind::SyncFailover),
            members: BTreeMap::from([
                (WRITER.into(), Some(revision(self.writer_revision))),
                (PEER.into(), Some(revision(self.peer_revision))),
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
        sends: 0,
        qualified: false,
        drift_on_qualification: false,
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
        sends: 0,
        qualified: false,
        drift_on_qualification: true,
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
        sends: 0,
        qualified: false,
        drift_on_qualification: false,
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

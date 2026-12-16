// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![cfg(unix)]

#[path = "../../bigip-orchestrator/tests/estate/support.rs"]
mod support;

use std::{
    error::Error as _,
    fs,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use bigip_journal::{DurableJournal, JournalError};
use bigip_model::lifecycle::Observation;
use bigip_orchestrator::estate::{DeployError, Mode, Plan};

use support::{Fixture, manifest};

struct Directory(PathBuf);

impl Directory {
    fn private() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let number = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("tcl-lsp-estate-{}-{number}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn encrypted_checkpoint_survives_reopen_and_rejects_another_key() {
    let dir = Directory::private();
    let mut proposal = manifest();
    let secret = "sentinel-test-only-config-value";
    proposal.objects[2].desired["description"] = serde_json::json!(secret);
    let plan = Plan::build(proposal.clone()).unwrap();
    let mut backend = Fixture::default();
    let key = [4; 32];
    {
        let mut store = DurableJournal::open(&dir.0, &plan, &key).unwrap();
        let busy = DurableJournal::open(&dir.0, &plan, &key).unwrap_err();
        assert!(matches!(busy, JournalError::Database(_)) && busy.source().is_some());
        store.apply(&mut backend).unwrap();
        assert!(!format!("{store:?}").contains(secret));
        assert_eq!(store.journal().mode(), Mode::Complete);
    }
    let bytes = fs::read(dir.0.join("estate-journal.redb")).unwrap();
    assert!(
        !bytes
            .windows(secret.len())
            .any(|window| window == secret.as_bytes())
    );
    assert!(matches!(
        DurableJournal::open(&dir.0, &plan, &[5; 32]),
        Err(JournalError::Authentication)
    ));
    proposal.objects[2].desired["description"] = serde_json::json!("changed under same revision");
    let changed = Plan::build(proposal).unwrap();
    assert!(matches!(
        DurableJournal::open(&dir.0, &changed, &key),
        Err(JournalError::WrongPlan)
    ));
    let mut resumed = DurableJournal::open(&dir.0, &plan, &key).unwrap();
    assert_eq!(resumed.journal().mode(), Mode::Complete);
    resumed.apply(&mut backend).unwrap();
    assert_eq!(backend.writes.len(), plan.steps().len());
}

#[test]
fn unresolved_journal_keeps_claims_until_rollback_finishes() {
    let dir = Directory::private();
    let proposal = manifest();
    let west = proposal.sites[0].listener.clone();
    let plan = Plan::build(proposal.clone()).unwrap();
    let mut backend = Fixture {
        fail: Some(west),
        fail_after_apply: true,
        ..Fixture::default()
    };
    let key = [7; 32];
    {
        let mut store = DurableJournal::open(&dir.0, &plan, &key).unwrap();
        assert!(
            matches!(store.apply(&mut backend), Err(DeployError::ApplyFailed { pending, .. }) if !pending.is_empty())
        );
    }
    let mut competing = proposal;
    competing.revision = "r2".into();
    let competing = Plan::build(competing).unwrap();
    assert!(matches!(
        DurableJournal::open(&dir.0, &competing, &key),
        Err(JournalError::AuthorityClaimed(_))
    ));
    backend.unavailable = None;
    {
        let mut resumed = DurableJournal::open(&dir.0, &plan, &key).unwrap();
        assert_eq!(resumed.journal().mode(), Mode::Rollback);
        assert_eq!(resumed.rollback(&mut backend).unwrap().len(), 0);
        assert_eq!(resumed.journal().mode(), Mode::RolledBack);
        assert!(backend.values.values().all(Observation::is_absent));
    }
    assert!(DurableJournal::open(&dir.0, &competing, &key).is_ok());
}

#[test]
fn journal_refuses_shared_directories_and_symlinked_databases() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = Directory::private();
    let untrusted = dir.0.join("shared");
    fs::create_dir(&untrusted).unwrap();
    fs::set_permissions(&untrusted, fs::Permissions::from_mode(0o755)).unwrap();
    let plan = Plan::build(manifest()).unwrap();
    assert!(matches!(
        DurableJournal::open(&untrusted, &plan, &[8; 32]),
        Err(JournalError::InsecureStorage)
    ));
    let destination = dir.0.join("untouched");
    fs::write(&destination, b"sentinel").unwrap();
    symlink(&destination, dir.0.join("estate-journal.redb")).unwrap();
    assert!(DurableJournal::open(&dir.0, &plan, &[8; 32]).is_err());
    assert_eq!(fs::read(destination).unwrap(), b"sentinel");
}

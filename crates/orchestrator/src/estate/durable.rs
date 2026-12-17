// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A coordinator session with an encrypted local journal.

use std::fmt;
use std::path::Path;

use bigip_journal::{Checkpoint, JournalError, Store};

use super::{
    Backend, BackendError, DeployError, Journal, JournalStore, Mode, Pending, Plan,
    VirtualTransaction,
};

/// A coordinator session with an encrypted local database.
///
/// All processes must use the same private directory on a local file system.
/// After an interruption, the database keeps the claims of a plan until you
/// resume the plan or roll it back.
///
/// The database does not protect the appliance, so the backend must still
/// qualify each write.
pub struct DurableJournal<'a> {
    plan: &'a Plan,
    journal: Journal,
    store: Checkpoints,
}

/// Leaves out the key and the saved configuration, which can contain secrets.
impl fmt::Debug for DurableJournal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DurableJournal")
            .field("application", &self.plan.application())
            .field("revision", &self.plan.revision())
            .field("mode", &self.journal.mode())
            .finish_non_exhaustive()
    }
}

struct Checkpoints(Store);

fn terminal(journal: &Journal) -> bool {
    matches!(journal.mode(), Mode::Complete | Mode::RolledBack)
}

fn encode(journal: &Journal) -> Result<Vec<u8>, JournalError> {
    serde_json::to_vec(journal).map_err(|_| JournalError::InvalidCheckpoint)
}

impl Checkpoints {
    fn ensure_usable(&self) -> Result<(), DeployError> {
        if self.0.failed() {
            Err(DeployError::Storage(
                "reopen the journal after a failed checkpoint".into(),
            ))
        } else {
            Ok(())
        }
    }
}

impl JournalStore for Checkpoints {
    fn checkpoint(&mut self, journal: &Journal) -> Result<(), BackendError> {
        self.ensure_usable()?;
        let payload = encode(journal)?;
        Ok(self
            .0
            .commit(&payload, terminal(journal), Checkpoint::Update)?)
    }
}

impl<'a> DurableJournal<'a> {
    /// Opens or resumes a plan.
    ///
    /// Keep the key in a secret store, and use the same key after a restart.
    ///
    /// # Errors
    /// Returns an error if:
    ///
    /// - the storage is not private, or the key is wrong
    /// - the checkpoint is for a different plan
    /// - a different plan has a claim on an authority.
    pub fn open(directory: &Path, plan: &'a Plan, key: &[u8; 32]) -> Result<Self, JournalError> {
        let mut store = Store::open(
            directory,
            key,
            &["plan", plan.application(), plan.revision()],
            plan.steps()
                .iter()
                .map(|step| step.object.id.authority.as_str()),
        )?;
        let (journal, checkpoint) = match store.read()? {
            Some(bytes) => (
                serde_json::from_slice::<Journal>(&bytes)
                    .map_err(|_| JournalError::InvalidCheckpoint)?,
                Checkpoint::Resume,
            ),
            None => (Journal::new(plan), Checkpoint::OpenNew),
        };
        if !journal.matches_plan(plan) {
            return Err(JournalError::WrongPlan);
        }
        let payload = encode(&journal)?;
        store.commit(&payload, terminal(&journal), checkpoint)?;
        Ok(Self {
            plan,
            journal,
            store: Checkpoints(store),
        })
    }

    #[must_use]
    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    /// Applies or resumes the plan through the backend.
    ///
    /// # Errors
    /// Returns a coordinator or checkpoint error. After a storage error, open
    /// the journal again to get the last checkpoint on disk.
    pub fn apply(&mut self, backend: &mut impl Backend) -> Result<(), DeployError> {
        self.store.ensure_usable()?;
        VirtualTransaction::new(self.plan, backend, &mut self.store).apply(&mut self.journal)
    }

    /// Rolls back the plan, and returns the objects that are still pending. The
    /// caller must reconcile those.
    ///
    /// # Errors
    /// Returns a coordinator or checkpoint error.
    pub fn rollback(&mut self, backend: &mut impl Backend) -> Result<Vec<Pending>, DeployError> {
        self.store.ensure_usable()?;
        VirtualTransaction::new(self.plan, backend, &mut self.store).rollback(&mut self.journal)
    }
}

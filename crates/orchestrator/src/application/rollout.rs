// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::{Error, Release, ReleaseStrategy, Stage};
use crate::estate::{self, Backend, Journal, JournalStore, Mode, Pending, VirtualTransaction};

/// The decision of the caller for the current allocation, from its telemetry
/// and approvals.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GateDecision {
    Hold,
    Approve,
    Reject,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Progress {
    Held,
    Verified,
    RollbackPending { pending: Vec<Pending> },
    RolledBack,
}

/// Controls a rollout in this process, with one checked estate transaction for
/// each stage.
#[derive(Debug)]
pub struct Rollout {
    stages: Vec<Stage>,
    current: usize,
    journal: Journal,
}

impl Rollout {
    /// Returns a rollout at the first stage of the release.
    ///
    /// # Errors
    /// Returns an error if the topology or a stage of the release is not valid.
    pub fn new(release: Release) -> Result<Self, Error> {
        Self::of(release.plan()?)
    }

    /// Returns a rollout with a strategy in the place of the one in the
    /// release.
    ///
    /// # Errors
    /// As [`Rollout::new`], or a problem of the strategy.
    pub fn with_strategy(
        release: &Release,
        strategy: &(impl ReleaseStrategy + ?Sized),
    ) -> Result<Self, Error> {
        Self::of(release.plan_with(strategy)?)
    }

    fn of(stages: Vec<Stage>) -> Result<Self, Error> {
        let initial = stages
            .first()
            .ok_or(Error::Invalid("release has no stages"))?;
        let journal = Journal::new(&initial.estate);
        Ok(Self {
            stages,
            current: 0,
            journal,
        })
    }

    /// Continues from a checkpoint that the caller stored.
    ///
    /// # Errors
    /// Returns an error if the checkpoint does not match a stage of this
    /// release.
    pub fn resume(mut self, journal: Journal) -> Result<Self, estate::DeployError> {
        self.current = self
            .stages
            .iter()
            .position(|stage| journal.matches_plan(&stage.estate))
            .ok_or(estate::DeployError::InvalidJournal)?;
        self.journal = journal;
        Ok(self)
    }

    #[must_use]
    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    #[must_use]
    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    #[must_use]
    pub fn current_stage(&self) -> &Stage {
        &self.stages[self.current]
    }

    #[must_use]
    pub fn mode(&self) -> Mode {
        self.journal.mode()
    }

    /// Applies the current stage, or continues it after an interruption.
    ///
    /// If the stage is complete, `Approve` moves to the next stage. `Reject`
    /// restores the allocation from before the current stage. `Hold` changes
    /// nothing.
    ///
    /// # Errors
    /// Returns an estate error. After a failed write, the error contains the
    /// pending objects.
    pub fn advance(
        &mut self,
        backend: &mut impl Backend,
        store: &mut impl JournalStore,
        decision: GateDecision,
    ) -> Result<Progress, estate::DeployError> {
        match decision {
            GateDecision::Hold => return Ok(Progress::Held),
            GateDecision::Reject => {
                let pending = self.rollback(backend, store)?;
                return Ok(if pending.is_empty() {
                    Progress::RolledBack
                } else {
                    Progress::RollbackPending { pending }
                });
            }
            GateDecision::Approve => {}
        }
        if self.mode() == Mode::Complete && self.current + 1 < self.stages.len() {
            VirtualTransaction::new(&self.stages[self.current].estate, backend, store)
                .apply(&mut self.journal)?;
            let next = self.current + 1;
            self.journal = self.journal.roll_forward(&self.stages[next].estate)?;
            self.current = next;
        }
        VirtualTransaction::new(&self.stages[self.current].estate, backend, store)
            .apply(&mut self.journal)?;
        Ok(Progress::Verified)
    }

    /// Restores the allocation from before the current stage, and returns the
    /// pending objects. If there are some, call this again.
    ///
    /// # Errors
    /// Returns an error if a checkpoint fails or the journal is not valid.
    pub fn rollback(
        &mut self,
        backend: &mut impl Backend,
        store: &mut impl JournalStore,
    ) -> Result<Vec<Pending>, estate::DeployError> {
        VirtualTransaction::new(&self.stages[self.current].estate, backend, store)
            .rollback(&mut self.journal)
    }
}

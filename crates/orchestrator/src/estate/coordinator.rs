// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use bigip_call::Report;
use bigip_call::secret::{self, SecretToken};
use bigip_object::ObjectId;
use bigip_planner::lifecycle::{Change, CheckedChange, Observation, WriteResult};

use super::allocation::Baseline;
use super::{Authority, Manifest, Plan, PlanStep};

/// The reason that a backend or a store cannot do an operation.
pub type BackendError = Box<dyn std::error::Error + Send + Sync>;

/// The reads and writes of a [`VirtualTransaction`].
///
/// An implementation must use the designated writer, make sure that the
/// authority is healthy, and protect each change when it commits. A read and a
/// readiness test must include the peers of the authority.
pub trait Backend {
    /// Reads the managed fields of an object.
    ///
    /// A field for a secret must have a [token](bigip_call::secret), because the
    /// journal saves the observation. Give the token of the last write if the
    /// device still has that secret. If not, give the name of a value that this
    /// worker keeps and can write back. If there is no such value, the
    /// observation is not restorable.
    ///
    /// # Errors
    /// Returns an error if the authority or the observation is not available.
    fn observe(
        &mut self,
        authority: &Authority,
        object: &ObjectId,
    ) -> Result<Observation, BackendError>;

    /// Makes sure that the designated writer supports the change and its
    /// inverse.
    ///
    /// `change.operations()` gives the two operations. On this build, the fence
    /// and the protected change must commit atomically and in that order.
    ///
    /// # Errors
    /// Returns an error unless all of this is certain.
    fn qualify(
        &mut self,
        authority: &Authority,
        change: CheckedChange<'_>,
    ) -> Result<(), BackendError>;

    /// Makes sure that this worker can get a secret and can write it to this
    /// field. `field` is a JSON pointer in the desired fields, and
    /// `change.owner` is the application.
    ///
    /// The coordinator asks this for each token before the first write, and
    /// again before the write that uses the token. Refuse a source or a name
    /// that is not known, and a secret that this application must not use. The
    /// reason must not contain the value.
    ///
    /// A driver with a resolver makes this check itself, for example
    /// `Api::check_secret`.
    ///
    /// A worker that does not supply this function refuses all secrets. It thus
    /// never writes a token to a device as if the token were the value.
    ///
    /// # Errors
    /// Returns an error if the worker cannot supply the secret.
    fn check_secret(
        &mut self,
        _authority: &Authority,
        _change: CheckedChange<'_>,
        _field: &str,
        token: &SecretToken,
    ) -> Result<(), BackendError> {
        Err(format!("this worker has no source for the secret {token}").into())
    }

    /// Submits the change one time.
    ///
    /// Give each [token](bigip_call::secret) to the driver without a change.
    /// The resolver of the driver gets the value immediately before the driver
    /// sends it, so this worker does not need the value.
    ///
    /// Queue the fence before the change, in the same transaction. The write
    /// must fail if the object does not match the expected observation. Keep
    /// the fence after the commit.
    fn write(&mut self, authority: &Authority, change: CheckedChange<'_>) -> WriteResult;

    /// Makes sure that the object, its peers and the traffic path are ready.
    ///
    /// # Errors
    /// Returns an error until they are ready.
    fn verify(&mut self, authority: &Authority, step: &PlanStep) -> Result<(), BackendError>;

    /// Makes sure that the restored object is the same on all peers.
    ///
    /// # Errors
    /// Returns an error until the peers agree.
    fn verify_restored(
        &mut self,
        authority: &Authority,
        step: &PlanStep,
        expected: &Observation,
    ) -> Result<(), BackendError>;

    /// Makes sure that the restored publication is on all peers and that the
    /// traffic drain is complete.
    ///
    /// # Errors
    /// Returns an error until the two conditions are true.
    fn drained(&mut self, authority: &Authority, step: &PlanStep) -> Result<(), BackendError>;
}

/// Durable storage for a journal, with access control.
///
/// The store must hold exclusive rights to the plan and to all its authorities.
pub trait JournalStore {
    /// Saves the journal atomically. The coordinator starts the next write only
    /// after this succeeds.
    ///
    /// # Errors
    /// Returns an error if the storage fails or the exclusive rights are lost.
    fn checkpoint(&mut self, journal: &Journal) -> Result<(), BackendError>;
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Apply,
    Rollback,
    Complete,
    RolledBack,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Ready {
        before: Observation,
    },
    Satisfied,
    Submitting {
        before: Observation,
    },
    Applied {
        before: Observation,
        after: Observation,
    },
    Refused,
    Compensating {
        before: Observation,
        after: Observation,
    },
    Restoring {
        before: Observation,
    },
    Restored,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Journal {
    manifest: Manifest,
    mode: Mode,
    steps: Vec<StepState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    baselines: Vec<Baseline>,
}

impl Journal {
    #[must_use]
    pub fn new(plan: &Plan) -> Self {
        Self {
            manifest: plan.manifest.clone(),
            mode: Mode::Apply,
            steps: vec![StepState::Pending; plan.steps.len()],
            baselines: plan.baselines.clone(),
        }
    }

    /// Returns a journal for a corrected revision of the same application.
    ///
    /// # Errors
    /// Returns an error if this journal is not complete or rolled back, or if
    /// `next` has a different application or the same revision.
    pub fn roll_forward(&self, next: &Plan) -> Result<Self, DeployError> {
        if !matches!(self.mode, Mode::Complete | Mode::RolledBack)
            || self.manifest.application != next.manifest.application
            || self.manifest.revision == next.manifest.revision
        {
            return Err(DeployError::InvalidJournal);
        }
        Ok(Self::new(next))
    }

    /// Returns true if this journal is for exactly this plan.
    #[must_use]
    pub fn matches_plan(&self, plan: &Plan) -> bool {
        self.manifest == plan.manifest
            && self.steps.len() == plan.steps.len()
            && self.baselines == plan.baselines
    }

    #[must_use]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    #[must_use]
    pub fn states(&self) -> &[StepState] {
        &self.steps
    }

    /// Returns all the objects of the plan. Keep them while this journal is
    /// active, retained or not resolved.
    #[must_use]
    pub fn protected_objects(&self) -> BTreeSet<ObjectId> {
        self.manifest
            .objects
            .iter()
            .map(|object| object.id.clone())
            .collect()
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DeployError {
    #[error("journal is not for this exact plan or cannot perform the requested transition")]
    InvalidJournal,
    #[error("the checkpoint failed")]
    Storage(#[source] BackendError),
    #[error("{object} is blocked")]
    Blocked {
        object: Box<ObjectId>,
        #[source]
        reason: BackendError,
    },
    #[error("the deployment failed, and {} objects wait for rollback", pending.len())]
    ApplyFailed {
        #[source]
        cause: Box<Self>,
        pending: Vec<Pending>,
    },
}

/// An object that a rollback could not restore.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pending {
    pub object: ObjectId,
    /// The fault to repair before the next rollback.
    pub reason: String,
}

impl Pending {
    fn new(step: &PlanStep, reason: impl Into<String>) -> Self {
        Self {
            object: step.object.id.clone(),
            reason: reason.into(),
        }
    }
}

/// A transaction over an estate plan, with a journal.
///
/// It goes away: `Estate::transaction` in `bigip-control` replaces it, with a
/// prepare on each device, a durable decision and then the switches. It
/// stays only under the deprecated `FixtureRollout` of the bindings, for one
/// minor version.
///
/// Each backend controls the transaction on its own authority. After a failure,
/// this restores verified changes in reverse order of dependency. It keeps the
/// dependencies of a step that is not resolved.
#[derive(Debug)]
pub struct VirtualTransaction<'a, B, S> {
    plan: &'a Plan,
    backend: &'a mut B,
    store: &'a mut S,
}

impl<'a, B: Backend, S: JournalStore> VirtualTransaction<'a, B, S> {
    pub fn new(plan: &'a Plan, backend: &'a mut B, store: &'a mut S) -> Self {
        Self {
            plan,
            backend,
            store,
        }
    }

    /// Qualifies every change and its inverse. This writes nothing and saves no
    /// checkpoint.
    ///
    /// # Errors
    /// Returns all the failures, in order of dependency.
    pub fn check(&mut self) -> Result<(), Vec<DeployError>> {
        let errors: Vec<_> = self
            .plan
            .steps
            .iter()
            .filter_map(|step| self.prepare(step).err())
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Applies the plan. Steps that the journal shows as submitted are
    /// reconciled before other work starts.
    ///
    /// After a failure, this rolls back and keeps the dependencies of steps
    /// that are not resolved.
    ///
    /// # Errors
    /// Returns a plan, appliance or storage error. After a storage error, there
    /// are no more writes.
    pub fn apply(&mut self, journal: &mut Journal) -> Result<(), DeployError> {
        self.validate(journal)?;
        match journal.mode {
            Mode::Apply | Mode::Complete => {}
            _ => return Err(DeployError::InvalidJournal),
        }
        if journal.mode == Mode::Apply
            && let Err(cause) = self.preflight(journal)
        {
            return self.failed(journal, cause);
        }
        for index in 0..self.plan.steps.len() {
            if let Err(cause) = self.advance(journal, index) {
                return self.failed(journal, cause);
            }
        }
        self.set_mode(journal, Mode::Complete)
    }

    /// Restores the objects in reverse order of dependency, and returns those
    /// that are still pending.
    ///
    /// A pending object keeps all its dependencies. Independent paths can still
    /// be restored.
    ///
    /// # Errors
    /// Returns an error if the journal does not match the plan or a checkpoint
    /// fails. An appliance failure is not an error here, because the result
    /// contains its object and the reason.
    pub fn rollback(&mut self, journal: &mut Journal) -> Result<Vec<Pending>, DeployError> {
        self.validate(journal)?;
        if journal.mode == Mode::RolledBack {
            return Ok(Vec::new());
        }
        self.set_mode(journal, Mode::Rollback)?;
        let mut protected = BTreeSet::new();
        let mut pending = Vec::new();
        for index in (0..self.plan.steps.len()).rev() {
            let step = &self.plan.steps[index];
            let needs_restore = matches!(
                journal.steps[index],
                StepState::Submitting { .. }
                    | StepState::Applied { .. }
                    | StepState::Compensating { .. }
                    | StepState::Restoring { .. }
            );
            if protected.contains(&step.object.id) {
                if needs_restore {
                    let reason = "an object that depends on it is not restored";
                    pending.push(Pending::new(step, reason));
                }
                protected.extend(step.object.requires.iter().cloned());
            } else if needs_restore {
                match self.restore(journal, index) {
                    Ok(()) => {}
                    Err(error @ DeployError::Storage(_)) => return Err(error),
                    Err(DeployError::Blocked { reason, .. }) => {
                        pending.push(Pending::new(step, Report::new(&*reason).to_string()));
                        protected.extend(step.object.requires.iter().cloned());
                    }
                    Err(error) => {
                        pending.push(Pending::new(step, Report::new(&error).to_string()));
                        protected.extend(step.object.requires.iter().cloned());
                    }
                }
            }
        }
        if pending.is_empty() {
            self.set_mode(journal, Mode::RolledBack)?;
        }
        Ok(pending)
    }

    fn failed(&mut self, journal: &mut Journal, cause: DeployError) -> Result<(), DeployError> {
        if matches!(cause, DeployError::Storage(_)) || journal.mode == Mode::Complete {
            return Err(cause);
        }
        let pending = self.rollback(journal)?;
        Err(DeployError::ApplyFailed {
            cause: Box::new(cause),
            pending,
        })
    }

    fn validate(&self, journal: &Journal) -> Result<(), DeployError> {
        if !journal.matches_plan(self.plan) {
            return Err(DeployError::InvalidJournal);
        }
        Ok(())
    }

    fn preflight(&mut self, journal: &mut Journal) -> Result<(), DeployError> {
        for (index, step) in self.plan.steps.iter().enumerate() {
            if journal.steps[index] != StepState::Pending {
                continue;
            }
            let observed = self.prepare(step)?;
            self.record(journal, index, StepState::Ready { before: observed })?;
        }
        Ok(())
    }

    fn prepare(&mut self, step: &PlanStep) -> Result<Observation, DeployError> {
        let observed = self.observe(step)?;
        if !self.plan.allocation_matches(step, &observed) {
            return Err(blocked(
                step,
                "serving allocation differs from the stage baseline",
            ));
        }
        if !observed.is_usable() || !self.plan.matches(step, &observed) {
            self.qualify(step, &observed)?;
        }
        Ok(observed)
    }

    fn advance(&mut self, journal: &mut Journal, index: usize) -> Result<(), DeployError> {
        let step = &self.plan.steps[index];
        if step.activation {
            self.verify_barrier(journal, index)?;
        }
        let observed = self.read(step)?;
        match journal.steps[index].clone() {
            StepState::Ready { before } if journal.mode == Mode::Apply && observed == before => {
                if self.plan.matches(step, &observed) {
                    self.record(journal, index, StepState::Satisfied)?;
                } else {
                    return self.submit(journal, index, observed);
                }
            }
            StepState::Satisfied if self.plan.matches(step, &observed) => {}
            StepState::Applied { after, .. } if observed == after => {}
            StepState::Submitting { before } if self.owned_result(step, &observed) => {
                self.record(
                    journal,
                    index,
                    StepState::Applied {
                        before,
                        after: observed,
                    },
                )?;
            }
            _ => {
                return Err(blocked(
                    step,
                    "object changed or the prior submission remains uncertain",
                ));
            }
        }
        self.backend
            .verify(self.authority(step), step)
            .map_err(|reason| blocked(step, reason))
    }

    fn verify_barrier(&mut self, journal: &Journal, publication: usize) -> Result<(), DeployError> {
        for (index, step) in self.plan.steps[..publication].iter().enumerate() {
            let observed = self.read(step)?;
            let verified = match &journal.steps[index] {
                StepState::Satisfied => self.plan.matches(step, &observed),
                StepState::Applied { after, .. } => &observed == after,
                _ => false,
            };
            if !verified {
                return Err(blocked(
                    step,
                    "publication dependency changed after verification",
                ));
            }
            self.backend
                .verify(self.authority(step), step)
                .map_err(|reason| blocked(step, reason))?;
        }
        Ok(())
    }

    fn submit(
        &mut self,
        journal: &mut Journal,
        index: usize,
        before: Observation,
    ) -> Result<(), DeployError> {
        let step = &self.plan.steps[index];
        self.qualify(step, &before)?;
        self.record(
            journal,
            index,
            StepState::Submitting {
                before: before.clone(),
            },
        )?;
        let change = self.change(step, &before, Change::Ensure(&step.object.desired));
        if let WriteResult::Refused(reason) = self.backend.write(self.authority(step), change) {
            self.record(journal, index, StepState::Refused)?;
            return Err(blocked(step, reason));
        }
        let after = self.read(step)?;
        if !self.owned_result(step, &after) {
            return Err(blocked(
                step,
                "desired owned state could not be verified after submission",
            ));
        }
        self.record(journal, index, StepState::Applied { before, after })?;
        self.backend
            .verify(self.authority(step), step)
            .map_err(|reason| blocked(step, reason))
    }

    fn restore(&mut self, journal: &mut Journal, index: usize) -> Result<(), DeployError> {
        let step = &self.plan.steps[index];
        if let StepState::Restoring { before } = journal.steps[index].clone() {
            return self.finish_restore(journal, index, &before);
        }
        let observed = self.read(step)?;
        let (before, after) = match journal.steps[index].clone() {
            StepState::Submitting { before } if self.owned_result(step, &observed) => {
                (before, observed.clone())
            }
            StepState::Applied { before, after } if observed == after => (before, after),
            StepState::Compensating { before, .. } if observed.same_object(&before) => {
                return self.finish_restore(journal, index, &before);
            }
            _ => {
                return Err(blocked(
                    step,
                    "rollback baseline or write outcome remains uncertain",
                ));
            }
        };
        let operation = if before.is_absent() {
            Change::Delete
        } else {
            Change::Restore(&before)
        };
        let change = self.change(step, &after, operation);
        super::CooperativeFence::for_change(change).map_err(|error| blocked(step, error))?;
        self.backend
            .qualify(self.authority(step), change)
            .map_err(|reason| blocked(step, reason))?;
        self.record(
            journal,
            index,
            StepState::Compensating {
                before: before.clone(),
                after: after.clone(),
            },
        )?;
        if let WriteResult::Refused(reason) = self.backend.write(self.authority(step), change) {
            self.record(journal, index, StepState::Applied { before, after })?;
            return Err(blocked(step, reason));
        }
        if !self.read(step)?.same_object(&before) {
            return Err(blocked(step, "inverse write outcome remains uncertain"));
        }
        self.finish_restore(journal, index, &before)
    }

    fn finish_restore(
        &mut self,
        journal: &mut Journal,
        index: usize,
        before: &Observation,
    ) -> Result<(), DeployError> {
        let step = &self.plan.steps[index];
        if !self.read(step)?.same_object(before) {
            return Err(blocked(step, "restored object changed before verification"));
        }
        let authority = self.authority(step);
        if journal.steps[index]
            != (StepState::Restoring {
                before: before.clone(),
            })
        {
            self.record(
                journal,
                index,
                StepState::Restoring {
                    before: before.clone(),
                },
            )?;
        }
        self.backend
            .verify_restored(authority, step, before)
            .map_err(|reason| blocked(step, reason))?;
        if step.activation {
            self.backend
                .drained(authority, step)
                .map_err(|reason| blocked(step, reason))?;
        }
        self.record(journal, index, StepState::Restored)
    }

    fn qualify(&mut self, step: &PlanStep, before: &Observation) -> Result<(), DeployError> {
        if step.object.borrowed || !before.is_reversible_by(&self.plan.manifest.application) {
            return Err(blocked(
                step,
                "baseline is unknown, borrowed or cannot be restored",
            ));
        }
        let change = self.change(step, before, Change::Ensure(&step.object.desired));
        super::CooperativeFence::for_change(change).map_err(|error| blocked(step, error))?;
        let tokens = secret::tokens(&step.object.desired).map_err(|error| blocked(step, error))?;
        for (field, token) in &tokens {
            self.backend
                .check_secret(self.authority(step), change, field, token)
                .map_err(|reason| blocked(step, reason))?;
        }
        self.backend
            .qualify(self.authority(step), change)
            .map_err(|reason| blocked(step, reason))
    }

    /// The journal saves the result, so it cannot contain the value of a secret.
    fn observe(&mut self, step: &PlanStep) -> Result<Observation, DeployError> {
        let observed = self
            .backend
            .observe(self.authority(step), &step.object.id)
            .map_err(|reason| blocked(step, reason))?;
        if let Observation::Present { value, .. } = &observed {
            secret::tokens(value)
                .map_err(|error| blocked(step, format!("the observation is refused: {error}")))?;
        }
        Ok(observed)
    }

    fn read(&mut self, step: &PlanStep) -> Result<Observation, DeployError> {
        let observation = self.observe(step)?;
        if observation.is_usable() {
            Ok(observation)
        } else {
            Err(blocked(step, "object observation is incomplete"))
        }
    }

    fn owned_result(&self, step: &PlanStep, observed: &Observation) -> bool {
        !step.object.borrowed
            && self.plan.matches(step, observed)
            && observed.is_owned_by(&self.plan.manifest.application)
    }

    fn authority(&self, step: &PlanStep) -> &'a Authority {
        &self.plan.manifest.authorities[&step.object.id.authority]
    }

    fn change<'b>(
        &self,
        step: &'b PlanStep,
        before: &'b Observation,
        change: Change<'b>,
    ) -> CheckedChange<'b>
    where
        'a: 'b,
    {
        CheckedChange {
            object: &step.object.id,
            expected: before,
            owner: &self.plan.manifest.application,
            change,
        }
    }

    fn record(
        &mut self,
        journal: &mut Journal,
        index: usize,
        state: StepState,
    ) -> Result<(), DeployError> {
        let previous = std::mem::replace(&mut journal.steps[index], state);
        if let Err(error) = self.save(journal) {
            journal.steps[index] = previous;
            return Err(error);
        }
        Ok(())
    }

    fn set_mode(&mut self, journal: &mut Journal, mode: Mode) -> Result<(), DeployError> {
        let previous = std::mem::replace(&mut journal.mode, mode);
        if let Err(error) = self.save(journal) {
            journal.mode = previous;
            return Err(error);
        }
        Ok(())
    }

    fn save(&mut self, journal: &Journal) -> Result<(), DeployError> {
        self.store.checkpoint(journal).map_err(DeployError::Storage)
    }
}

fn blocked(step: &PlanStep, reason: impl Into<BackendError>) -> DeployError {
    DeployError::Blocked {
        object: Box::new(step.object.id.clone()),
        reason: reason.into(),
    }
}

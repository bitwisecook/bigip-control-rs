// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Fixtures in this process, to rehearse estate transactions.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use bigip_call::Report;
use bigip_call::secret::{SecretMap, SecretToken};
use bigip_object::ObjectId;
use bigip_planner::lifecycle::{Change, CheckedChange, Observation, WriteResult};

use super::{
    Authority, Backend, BackendError, DeployError, Journal, JournalStore, Manifest, Mode, Plan,
    PlanError, PlanStep, PreviewStep, VirtualTransaction,
};

#[derive(Clone, Debug, Serialize)]
pub struct FixtureWrite {
    pub object: ObjectId,
    pub restoring: bool,
    pub applied: bool,
}

#[derive(Debug, Default)]
pub struct FixtureBackend {
    values: BTreeMap<ObjectId, Observation>,
    fences: BTreeSet<String>,
    reject: Option<ObjectId>,
    fail_verification: Option<ObjectId>,
    block_drain: bool,
    agents: Option<BTreeMap<String, SecretMap>>,
    writes: Vec<FixtureWrite>,
}

impl FixtureBackend {
    #[must_use]
    pub fn new(values: BTreeMap<ObjectId, Observation>) -> Self {
        Self {
            values,
            ..Self::default()
        }
    }

    pub fn failures(&mut self, reject: Option<ObjectId>, fail_verification: Option<ObjectId>) {
        self.reject = reject;
        self.fail_verification = fail_verification;
    }

    /// Uses the secret map of the agent for each authority. The fixture then
    /// refuses a secret that its agent cannot find or does not permit. Without
    /// this, it accepts each secret.
    pub fn agents(&mut self, agents: BTreeMap<String, SecretMap>) {
        self.agents = Some(agents);
    }

    #[must_use]
    pub fn observation(&self, id: &ObjectId) -> Option<&Observation> {
        self.values.get(id)
    }

    #[must_use]
    pub fn writes(&self) -> &[FixtureWrite] {
        &self.writes
    }
}

impl Backend for FixtureBackend {
    fn observe(&mut self, _: &Authority, object: &ObjectId) -> Result<Observation, BackendError> {
        self.values
            .get(object)
            .cloned()
            .ok_or_else(|| "object is outside the fixture".into())
    }

    fn qualify(&mut self, _: &Authority, change: CheckedChange<'_>) -> Result<(), BackendError> {
        change
            .operations()
            .map(|_| ())
            .ok_or_else(|| "fixture change has no inverse".into())
    }

    /// A fixture writes to no device, so it uses the map and never gets a value.
    fn check_secret(
        &mut self,
        _: &Authority,
        change: CheckedChange<'_>,
        _: &str,
        token: &SecretToken,
    ) -> Result<(), BackendError> {
        let Some(agents) = &self.agents else {
            return Ok(());
        };
        let authority = &change.object.authority;
        let map = agents
            .get(authority)
            .ok_or_else(|| format!("{authority} has no secret map for {token}"))?;
        map.lookup(change.owner, token)?;
        Ok(())
    }

    fn write(&mut self, _: &Authority, change: CheckedChange<'_>) -> WriteResult {
        let Ok(fence) = super::CooperativeFence::for_change(change) else {
            return WriteResult::Refused("fixture baseline has no fence".into());
        };
        if self.values.get(change.object) != Some(change.expected)
            || self.fences.contains(fence.name())
        {
            return WriteResult::Refused("fixture baseline changed".into());
        }
        let restoring = !matches!(change.change, Change::Ensure(_));
        let applied = restoring || self.reject.as_ref() != Some(change.object);
        self.writes.push(FixtureWrite {
            object: change.object.clone(),
            restoring,
            applied,
        });
        if !applied {
            return WriteResult::Refused("fixture rejected the site promotion".into());
        }
        let revision = format!("write-{}", self.writes.len());
        let next = match change.change {
            Change::Ensure(value) => Observation::Present {
                revision,
                value: value.clone(),
                owner: Some(change.owner.into()),
                restorable: true,
            },
            Change::Restore(Observation::Present {
                value,
                owner,
                restorable,
                ..
            }) => Observation::Present {
                revision,
                value: value.clone(),
                owner: owner.clone(),
                restorable: *restorable,
            },
            Change::Restore(_) | Change::Delete => Observation::VersionedAbsent { revision },
        };
        self.fences.insert(fence.name().to_owned());
        self.values.insert(change.object.clone(), next);
        WriteResult::Applied
    }

    fn verify(&mut self, _: &Authority, step: &PlanStep) -> Result<(), BackendError> {
        if self.fail_verification.as_ref() == Some(&step.object.id) {
            return Err("fixture could not verify the site after promotion".into());
        }
        Ok(())
    }

    fn verify_restored(
        &mut self,
        _: &Authority,
        _: &PlanStep,
        _: &Observation,
    ) -> Result<(), BackendError> {
        Ok(())
    }

    fn drained(&mut self, _: &Authority, _: &PlanStep) -> Result<(), BackendError> {
        if self.block_drain {
            return Err("fixture publication has not drained".into());
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct FixtureCheckpoint(Option<serde_json::Value>);

impl JournalStore for FixtureCheckpoint {
    fn checkpoint(&mut self, journal: &Journal) -> Result<(), BackendError> {
        self.0 = Some(serde_json::to_value(journal)?);
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedObject {
    pub id: ObjectId,
    pub observation: Observation,
}

/// The inputs of a rehearsal. An object with no observation is `Unknown`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rehearsal {
    pub manifest: Manifest,
    #[serde(default)]
    pub observed: Vec<ObservedObject>,
    pub reject: Option<ObjectId>,
    pub fail_verification: Option<ObjectId>,
    #[serde(default)]
    pub rollback_after_apply: bool,
    #[serde(default)]
    pub block_drain: bool,
    /// The secret map of the agent for each authority. Without it, the fixture
    /// accepts each secret.
    #[serde(default)]
    pub agents: Option<BTreeMap<String, SecretMap>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RehearsalResult {
    pub mode: Mode,
    pub failure: Option<String>,
    pub pending: Vec<ObjectId>,
    pub writes: Vec<FixtureWrite>,
    pub observed: Vec<ObservedObject>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RehearsalError {
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error("duplicate baseline observation for {0}")]
    Duplicate(Box<ObjectId>),
    #[error("object is outside the plan: {0}")]
    OutsidePlan(Box<ObjectId>),
    #[error(transparent)]
    Transaction(#[from] DeployError),
}

/// Compares a desired estate with the supplied observations, and applies
/// nothing.
///
/// # Errors
/// Returns an error if the plan is not valid or an object has two observations.
pub fn preview_observed(
    manifest: Manifest,
    observations: Vec<ObservedObject>,
) -> Result<Vec<PreviewStep>, RehearsalError> {
    let plan = Plan::build(manifest)?;
    let mut observed = BTreeMap::new();
    for ObservedObject { id, observation } in observations {
        match observed.entry(id) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(observation);
            }
            std::collections::btree_map::Entry::Occupied(slot) => {
                return Err(RehearsalError::Duplicate(Box::new(slot.key().clone())));
            }
        }
    }
    Ok(plan.preview(&observed))
}

impl Rehearsal {
    fn prepare(self) -> Result<(Plan, FixtureBackend, bool), RehearsalError> {
        let plan = Plan::build(self.manifest)?;
        let mut values = BTreeMap::new();
        let objects: BTreeSet<_> = plan.steps().iter().map(|step| &step.object.id).collect();
        for object in self.reject.iter().chain(self.fail_verification.iter()) {
            if !objects.contains(object) {
                return Err(RehearsalError::OutsidePlan(Box::new(object.clone())));
            }
        }
        for ObservedObject { id, observation } in self.observed {
            if !objects.contains(&id) {
                return Err(RehearsalError::OutsidePlan(Box::new(id)));
            }
            if values.insert(id.clone(), observation).is_some() {
                return Err(RehearsalError::Duplicate(Box::new(id)));
            }
        }
        let mut backend = FixtureBackend::new(values);
        backend.failures(self.reject, self.fail_verification);
        backend.block_drain = self.block_drain;
        backend.agents = self.agents;
        Ok((plan, backend, self.rollback_after_apply))
    }

    /// Qualifies all changes and their inverses against the fixture, and
    /// returns the failures.
    ///
    /// # Errors
    /// Returns an error if the plan is not valid, an object has two
    /// observations, or an object is not in the plan.
    pub fn check(self) -> Result<Vec<DeployError>, RehearsalError> {
        let (plan, mut backend, _) = self.prepare()?;
        let mut store = FixtureCheckpoint::default();
        Ok(VirtualTransaction::new(&plan, &mut backend, &mut store)
            .check()
            .err()
            .unwrap_or_default())
    }

    /// Applies the plan to the fixture, and compensates after a failure.
    ///
    /// # Errors
    /// Returns an error if the plan is not valid, an object has two
    /// observations, or an object is not in the plan.
    pub fn run(self) -> Result<RehearsalResult, RehearsalError> {
        let (plan, mut backend, rollback_after_apply) = self.prepare()?;
        let mut store = FixtureCheckpoint::default();
        let mut journal = Journal::new(&plan);
        let mut transaction = VirtualTransaction::new(&plan, &mut backend, &mut store);
        let (failure, pending) = match transaction.apply(&mut journal) {
            Ok(()) if rollback_after_apply => (None, transaction.rollback(&mut journal)?),
            Ok(()) => (None, Vec::new()),
            Err(DeployError::ApplyFailed { cause, pending }) => {
                (Some(Report::new(&*cause).to_string()), pending)
            }
            Err(error) => return Err(error.into()),
        };
        Ok(RehearsalResult {
            mode: journal.mode(),
            failure,
            pending: pending.into_iter().map(|row| row.object).collect(),
            writes: backend.writes,
            observed: plan
                .steps()
                .iter()
                .map(|step| {
                    let id = step.object.id.clone();
                    let observation = backend.values.remove(&id).unwrap_or(Observation::Unknown);
                    ObservedObject { id, observation }
                })
                .collect(),
        })
    }
}

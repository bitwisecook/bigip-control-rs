// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use bigip_call::Report;
use bigip_object::ObjectId;
use bigip_planner::lifecycle::{Change, CheckedChange, Observation, WriteResult};

use super::{Authority, Backend, BackendError};

#[derive(Clone, Debug)]
pub struct RetirementObject {
    pub observation: Observation,
    pub references: BTreeSet<ObjectId>,
    /// The Unix time at which rollback retention ends and the traffic drain is
    /// complete. Without a time, the object is not eligible.
    pub eligible_after: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct RetirementInventory {
    pub complete: bool,
    pub roots: BTreeSet<ObjectId>,
    pub objects: BTreeMap<ObjectId, RetirementObject>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RetirementCandidate {
    pub object: ObjectId,
    pub owner: String,
    pub expected: Observation,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SweepResult {
    AlreadyAbsent,
    Removed,
    Refused { reason: String },
    Uncertain,
}

fn refused(reason: impl Into<String>) -> SweepResult {
    SweepResult::Refused {
        reason: reason.into(),
    }
}

impl RetirementInventory {
    /// Returns the eligible objects that nothing refers to.
    ///
    /// The result is empty if the inventory is not complete. A deletion can
    /// release the dependencies of the object, so read the inventory again
    /// after each one.
    #[must_use]
    pub fn candidates(&self, owner: &str, now: u64) -> Vec<RetirementCandidate> {
        let is_present = |id: &ObjectId| {
            self.objects
                .get(id)
                .is_some_and(|target| matches!(target.observation, Observation::Present { .. }))
        };
        if owner.is_empty()
            || !self.complete
            || self.objects.values().any(|object| {
                !object.observation.is_usable() || !object.references.iter().all(is_present)
            })
            || self.roots.iter().any(|id| !self.objects.contains_key(id))
        {
            return Vec::new();
        }
        let referenced: BTreeSet<_> = self
            .objects
            .values()
            .flat_map(|object| &object.references)
            .chain(&self.roots)
            .collect();
        self.objects
            .iter()
            .filter(|&(id, object)| {
                object.observation.is_owned_by(owner)
                    && object
                        .eligible_after
                        .is_some_and(|deadline| deadline <= now)
                    && !referenced.contains(id)
            })
            .map(|(id, object)| RetirementCandidate {
                object: id.clone(),
                owner: owner.to_owned(),
                expected: object.observation.clone(),
            })
            .collect()
    }
}

impl RetirementCandidate {
    /// Deletes this object, if a new inventory of the full authority still
    /// agrees with it.
    ///
    /// `persist_intent` must save the candidate before the deletion starts.
    /// This submits the deletion one time. To resolve an earlier intent, read
    /// the object separately and make sure that it is absent.
    ///
    /// # Errors
    /// Returns an error if the intent cannot be saved.
    pub fn sweep(
        &self,
        current: &RetirementInventory,
        now: u64,
        authority: &Authority,
        backend: &mut impl Backend,
        persist_intent: impl FnOnce(&Self) -> Result<(), BackendError>,
    ) -> Result<SweepResult, BackendError> {
        match backend.observe(authority, &self.object) {
            Ok(observed) if observed.is_absent() && observed.is_usable() => {
                return Ok(SweepResult::AlreadyAbsent);
            }
            Ok(observed) if observed == self.expected => {}
            Ok(_) => return Ok(refused("the object changed since the inventory")),
            Err(error) => return Ok(refused(Report::new(&*error).to_string())),
        }
        if !current.candidates(&self.owner, now).contains(self) {
            return Ok(refused(
                "the object is not a candidate in the new inventory",
            ));
        }
        let change = CheckedChange {
            object: &self.object,
            expected: &self.expected,
            owner: &self.owner,
            change: Change::Delete,
        };
        if let Err(error) = super::CooperativeFence::for_change(change) {
            return Ok(refused(Report::new(&error).to_string()));
        }
        if let Err(error) = backend.qualify(authority, change) {
            return Ok(refused(Report::new(&*error).to_string()));
        }
        persist_intent(self)?;
        if let WriteResult::Refused(reason) = backend.write(authority, change) {
            return Ok(refused(reason));
        }
        let removed = backend
            .observe(authority, &self.object)
            .is_ok_and(|observed| observed.is_absent() && observed.is_usable());
        Ok(if removed {
            SweepResult::Removed
        } else {
            SweepResult::Uncertain
        })
    }
}

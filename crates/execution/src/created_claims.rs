// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Name reservations and ownership for native workload creates.

use std::{collections::BTreeSet, sync::Mutex};

use bigip_adaptor::CreationClaims;
use bigip_adaptor::port::{EngineInstance, Evidence, Guarantee, Outcome, Unit, json_key, key_json};
use bigip_call::{Class, Problem};
use bigip_object::ObjectRef;
use bigip_planner::{Change, Edit};

use crate::claim::{Claim, Creation, claim_changed, claim_id, no_claims, owned_object};
use crate::{Executor, RunRecord, now, store_problem};

/// Include only explicit managed objects. Generated staging objects and
/// borrowed dependencies are outside the workload's ownership.
fn managed_keys(record: &RunRecord) -> BTreeSet<ObjectRef> {
    record
        .edits
        .iter()
        .filter(|edit| matches!(edit["op"].as_str(), Some("converge" | "add" | "ensure")))
        .filter_map(|edit| json_key(&edit["key"]))
        .collect()
}

/// The objects that a unit creates for the workload, each entry after the
/// object that has it.
fn creates<'a>(
    unit: &'a Unit,
    managed: &'a BTreeSet<ObjectRef>,
) -> impl Iterator<Item = (&'a ObjectRef, Guarantee)> {
    unit.each()
        .flat_map(|one| one.operations.iter().map(move |op| (op, one.guarantee)))
        .filter(move |(op, _)| {
            matches!(op.change, Change::Create(_)) && managed.contains(&op.target)
        })
        .map(|(op, guarantee)| (&op.target, guarantee))
}

fn needs_fence(key: &ObjectRef) -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.qualify.capability",
        format!(
            "a workload claims each object that it makes, and the route of {key} has no fence for a claim: use REST, or make the object before the workload and declare it as borrowed"
        ),
    )
    .target(key.to_string())
}

/// One problem for each object that the units make for a workload and that it
/// could not claim.
#[must_use]
pub fn unclaimable(units: &[Unit], edits: &[Edit]) -> Vec<Problem> {
    let managed = edits
        .iter()
        .filter(|edit| {
            matches!(
                edit,
                Edit::Converge { .. }
                    | Edit::Add { .. }
                    | Edit::Restore { .. }
                    | Edit::Ensure { .. }
            )
        })
        .map(|edit| edit.key().clone())
        .collect();
    units
        .iter()
        .flat_map(|unit| creates(unit, &managed))
        .filter(|(_, guarantee)| *guarantee != Guarantee::AtomicFenced)
        .map(|(key, _)| needs_fence(key))
        .collect()
}

impl Executor<'_> {
    pub(crate) fn reserve_created_claims(
        &self,
        shared: &Mutex<RunRecord>,
        unit: &Unit,
    ) -> Result<(), Problem> {
        let record = shared.lock().map_err(store_problem)?;
        if record.creation_claims != Some(CreationClaims::Create) {
            return Ok(());
        }
        let owner = record.owner.as_deref().ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "creation claims need an owner",
            )
        })?;
        for (key, guarantee) in creates(unit, &managed_keys(&record)) {
            if guarantee != Guarantee::AtomicFenced {
                return Err(needs_fence(key));
            }
            // A claim on the object includes each entry in it.
            if key.parent.is_some() {
                let object = owned_object(key);
                if let Some(claim) = self.store.get_claim(&claim_id(&record.authority, object))? {
                    claim.check(object, Some(owner), Some(&record.id))?;
                    continue;
                }
            }
            let id = claim_id(&record.authority, key);
            if let Some(claim) = self.store.get_claim(&id)? {
                claim.check(key, Some(owner), Some(&record.id))?;
                continue;
            }
            self.store.put_claim(
                &Claim {
                    authority: record.authority.clone(),
                    key: key_json(key),
                    owner: owner.to_owned(),
                    managed: Vec::new(),
                    revision: None,
                    digest: String::new(),
                    actor: owner.to_owned(),
                    approval: record.digest.clone(),
                    at: now(),
                    creation: Some(Creation {
                        run: record.id.clone(),
                        pending: true,
                    }),
                },
                None,
            )?;
        }
        Ok(())
    }

    pub(crate) fn settle_created_claims(
        &self,
        shared: &Mutex<RunRecord>,
        outcome: &Outcome,
    ) -> Result<(), Problem> {
        let (readback, is_committed) = match outcome {
            Outcome::Committed { readback, .. } => (readback, true),
            Outcome::Satisfied { readback } => (readback, false),
            _ => return Ok(()),
        };
        let record = shared.lock().map_err(store_problem)?;
        if record.attempts.is_empty() && record.creation_claims.is_none() {
            return Ok(());
        }
        let attempt = record.attempts.last().ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.run.units",
                "the committed run has no attempt",
            )
        })?;
        let unit = Unit::from_json(&attempt.unit)?;
        if !is_committed {
            // The tenant is there, so its partition has an owner. After a removal
            // without an answer the claim stays, because a late request can still
            // remove a new tenant.
            return match unit.engine_instance(readback) {
                Some(instance @ EngineInstance::Made(_))
                    if bigip_planner::as3::tenant(&unit.key).is_some() =>
                {
                    self.settle_engine_instance(&record, &instance, readback)
                }
                _ => Ok(()),
            };
        }
        self.settle_adopted(&record, &unit)?;
        if let Some(instance) = unit.engine_instance(readback) {
            return self.settle_engine_instance(&record, &instance, readback);
        }
        let Some(policy) = &record.creation_claims else {
            return Ok(());
        };
        match policy {
            CreationClaims::Create => {
                for (key, _) in creates(&unit, &managed_keys(&record)) {
                    let id = claim_id(&record.authority, key);
                    if let Some(prior) = self.store.get_claim(&id)?
                        && prior.pending_run() == Some(&record.id)
                    {
                        let mut claim = prior.clone();
                        if let Some(creation) = &mut claim.creation {
                            creation.pending = false;
                        }
                        // A joined readback reports the digest of its first object.
                        if *key == unit.key {
                            claim.revision = readback.revision;
                            claim.digest = readback.digest.clone().unwrap_or_default();
                        }
                        self.store.put_claim(&claim, Some(&prior))?;
                    }
                }
            }
            CreationClaims::Release { run } => {
                for op in unit.each().flat_map(|one| &one.operations) {
                    if matches!(op.change, Change::Delete) {
                        let id = claim_id(&record.authority, &op.target);
                        if let Some(claim) = self.store.get_claim(&id)?
                            && claim
                                .creation
                                .as_ref()
                                .is_some_and(|origin| !origin.pending && origin.run == *run)
                            && Some(claim.owner.as_str()) == record.owner.as_deref()
                        {
                            self.store.remove_claim(&claim)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Keeps the run that made an object again under an adoption with a list of
    /// fields, so that the revert of that run can delete the object. A delete
    /// drops the receipt, and the adoption stays.
    fn settle_adopted(&self, record: &RunRecord, unit: &Unit) -> Result<(), Problem> {
        for op in unit.each().flat_map(|one| &one.operations) {
            let creation = match op.change {
                Change::Create(_) => Some(Creation {
                    run: record.id.clone(),
                    pending: false,
                }),
                Change::Delete => None,
                _ => continue,
            };
            let old = self
                .store
                .get_claim(&claim_id(&record.authority, &op.target))?
                .filter(|claim| {
                    !claim.managed.is_empty()
                        && Some(claim.owner.as_str()) == record.owner.as_deref()
                });
            let Some(old) = old.filter(|claim| claim.creation != creation) else {
                continue;
            };
            let claim = Claim {
                creation,
                ..old.clone()
            };
            // The commit is a fact, so a claim that changed since the read
            // does not fail the run.
            match self.store.put_claim(&claim, Some(&old)) {
                Err(problem) if problem.code == claim_changed("").code => {}
                result => result?,
            }
        }
        Ok(())
    }

    /// Records the owner of an instance that an engine made, or drops the claim
    /// of one that it removed. An engine has no device fence, so nothing is
    /// claimed before the commit is attributed.
    fn settle_engine_instance(
        &self,
        record: &RunRecord,
        instance: &EngineInstance,
        readback: &Evidence,
    ) -> Result<(), Problem> {
        let Some(owner) = record.owner.as_deref() else {
            return Ok(());
        };
        let (EngineInstance::Made(key) | EngineInstance::Removed(key)) = instance;
        let old = self.store.get_claim(&claim_id(&record.authority, key))?;
        // An adoption with a list of fields stays as it is.
        if old.as_ref().is_some_and(|claim| !claim.managed.is_empty()) {
            return Ok(());
        }
        match instance {
            EngineInstance::Made(key) => {
                // The commit is a fact, so nothing here can fail the run: a
                // claim of another owner stays, and a store can keep none.
                if old.as_ref().is_some_and(|claim| claim.owner != owner) {
                    return Ok(());
                }
                let claim = Claim {
                    authority: record.authority.clone(),
                    key: key_json(key),
                    owner: owner.to_owned(),
                    managed: Vec::new(),
                    revision: readback.revision,
                    digest: readback.digest.clone().unwrap_or_default(),
                    actor: owner.to_owned(),
                    approval: record.digest.clone(),
                    at: now(),
                    creation: Some(Creation {
                        run: record.id.clone(),
                        pending: false,
                    }),
                };
                match self.store.put_claim(&claim, old.as_ref()) {
                    Err(problem) if problem.code == no_claims().code => Ok(()),
                    result => result,
                }
            }
            EngineInstance::Removed(_) => {
                match old.filter(|claim| claim.creation.is_some() && claim.owner == owner) {
                    Some(claim) => self.store.remove_claim(&claim),
                    None => Ok(()),
                }
            }
        }
    }

    pub(crate) fn release_created_reservations(&self, record: &RunRecord) -> Result<(), Problem> {
        if record.creation_claims != Some(CreationClaims::Create) {
            return Ok(());
        }
        let managed = managed_keys(record);
        for unit in &record.units {
            for (key, _) in creates(&Unit::from_json(unit)?, &managed) {
                let id = claim_id(&record.authority, key);
                if let Some(claim) = self.store.get_claim(&id)?
                    && claim.pending_run() == Some(&record.id)
                {
                    self.store.remove_claim(&claim)?;
                }
            }
        }
        Ok(())
    }
}

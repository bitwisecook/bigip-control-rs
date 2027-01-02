// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Connect correlated AS3 task results to estate completion.

use std::collections::{BTreeMap, BTreeSet};

use bigip_application::as3::deployment::{Outcome, Task, TaskState};
use bigip_orchestrator::estate::{
    definitions::Digest,
    engine::{As3, Completion, EngineError, TenantOutcome, TenantProof},
    inventory::Time,
};

/// The submitted operation and original native task in its scoped connection.
#[derive(Debug)]
pub struct As3Task<'a> {
    pub attempt: &'a str,
    pub task: &'a str,
    pub valid_until: Time,
}

/// Accept only the original selective, terminal AS3 task and exact realised
/// tenant evidence. A failed, missing or unsaved tenant prevents the estate
/// operation from succeeding, while the result retains confirmed tenants.
///
/// # Errors
/// Incorrect task, dry-run, unrequested tenant or stale readback.
pub fn verify_estate_task(
    approved: &As3,
    expected: &As3Task<'_>,
    task: &Task,
    realised: &BTreeMap<String, TenantProof>,
    now: Time,
) -> Result<Completion, EngineError> {
    let tenants = &approved.footprint().tenants;
    if expected.task.is_empty()
        || expected.attempt.is_empty()
        || expected.task != task.id
        || task.dry_run
        || realised.keys().any(|name| !tenants.contains(name))
        || task
            .attempt
            .as_deref()
            .is_some_and(|attempt| attempt != expected.attempt)
    {
        return Err(EngineError::Stale);
    }
    let identity = Digest::of("estate.as3-attempt", &(expected.attempt, expected.task))
        .map_err(|_| EngineError::Encoding)?;
    if task.state != TaskState::Finished {
        return approved.verify(
            identity,
            identity,
            expected.valid_until,
            now,
            &BTreeMap::new(),
        );
    }
    if task.attempt.as_deref() != Some(expected.attempt) {
        return Err(EngineError::Stale);
    }
    let mut observed = BTreeMap::new();
    for result in &task.results {
        let tenant = result
            .tenant
            .as_ref()
            .filter(|name| tenants.contains(*name))
            .ok_or(EngineError::Stale)?;
        let verified = realised.get(tenant);
        let proof = match result.outcome {
            Outcome::Failed(_) => TenantProof {
                outcome: TenantOutcome::Failed,
                effective: false,
                saved_members: BTreeSet::new(),
                evidence: identity,
            },
            Outcome::Success | Outcome::NoChange => {
                let Some(proof) = verified else {
                    continue;
                };
                proof.clone()
            }
        };
        if observed
            .insert(tenant.clone(), proof.clone())
            .is_some_and(|previous| previous != proof)
        {
            return Err(EngineError::Stale);
        }
    }
    approved.verify(identity, identity, expected.valid_until, now, &observed)
}

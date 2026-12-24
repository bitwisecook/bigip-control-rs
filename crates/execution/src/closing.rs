// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The end of a run in doubt that no later read can settle.

use bigip_adaptor::port::{Receipt, Unit, baseline_digest, key_json};
use bigip_call::{Call, Class, Problem, RunRef};
use bigip_object::ObjectRef;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{Executor, RunRecord, RunState, estate, now};

/// The decision of a person that a run in doubt does not go on.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunClosure {
    /// Who decided.
    pub actor: String,
    /// Why.
    pub reason: String,
    /// Seconds since 1970.
    pub at: u64,
    /// The digest of the review that the person decided on.
    pub digest: String,
}

/// An object that the request of a run in doubt can have made or changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InQuestion {
    /// The object.
    pub key: ObjectRef,
    /// Its generation, where the device reports one.
    pub generation: Option<u64>,
}

/// What the device shows for a run in doubt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReview {
    /// The run ID.
    pub run: String,
    /// The target of the change without a known result.
    pub target: ObjectRef,
    /// The objects on the device now: none when the target is absent. For a new
    /// iApps LX block, each block with its name and template. Another program
    /// can have made them.
    pub present: Vec<InQuestion>,
    /// Seconds since 1970 of the earliest close. Before it, the device can
    /// still work on the request.
    pub close_after: u64,
    /// The digest of the run and of the objects, for the close.
    pub digest: String,
}

impl Executor<'_> {
    /// Reads what the device shows for a run in doubt that no later read can
    /// settle. It sends no change.
    ///
    /// # Errors
    /// `conflict` for a run that can still settle, that ended or that belongs
    /// to a stage; the problem of the read or the store.
    pub fn review(&self, call: &Call, run: &RunRef) -> Result<RunReview, Problem> {
        let record = self.status(run)?;
        self.closable(&record)?;
        let _guard = self.execution_guard(call, &record)?;
        let mut record = self.status(run)?;
        let unit = self.closable(&record)?;
        // The program ended before it recorded the doubt, or an older version
        // did not record the time.
        if record.state != RunState::InDoubt || record.doubt_since.is_none() {
            record.state = RunState::InDoubt;
            record.doubt_since = Some(now());
            self.store.put(&record)?;
        }
        self.look(call, &mut record, &unit)
    }

    /// Records that a person ended a run in doubt, after a new read of the
    /// device that shows the same as the review. It sends no change.
    ///
    /// # Errors
    /// `stale` if the device shows something else; `conflict` before the
    /// earliest close; or as [`Self::review`].
    pub fn close(
        &self,
        call: &Call,
        run: &RunRef,
        digest: &str,
        (actor, reason): (&str, &str),
    ) -> Result<RunRecord, Problem> {
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.run.closure",
                "the end of a run in doubt needs an actor and a reason",
            ));
        }
        let record = self.status(run)?;
        self.closable(&record)?;
        let _guard = self.execution_guard(call, &record)?;
        let mut record = self.status(run)?;
        let unit = self.closable(&record)?;
        let review = self.look(call, &mut record, &unit)?;
        if review.digest != digest {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                format!("the device shows a change of {} after the review", unit.key),
            )
            .target(unit.key.to_string()));
        }
        let at = now();
        if at < review.close_after {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.lock.held",
                format!(
                    "the device can still work on the request of run {run} for {} s",
                    review.close_after - at
                ),
            )
            .operation("execution.close"));
        }
        record.closed = Some(RunClosure {
            actor: actor.into(),
            reason: reason.into(),
            at,
            digest: digest.into(),
        });
        self.release_created_reservations(&record)?;
        self.store.put(&record)?;
        Ok(record)
    }

    /// The unit without a known result of a run that a person can end.
    fn closable(&self, record: &RunRecord) -> Result<Unit, Problem> {
        let refused = |why: &str| {
            Problem::new(
                Class::Conflict,
                "bigip.run.not-closable",
                format!("run {} {why}", record.id),
            )
        };
        if record.closed.is_some() {
            return Err(refused("was closed already"));
        }
        if !record.is_open() {
            return Err(refused("ended already"));
        }
        let unit = record
            .in_question()?
            .ok_or_else(|| refused("has no change without a known result"))?;
        let receipt = record
            .attempts
            .last()
            .and_then(|attempt| attempt.receipt.as_ref());
        let known = receipt.map(Receipt::from_json);
        if known == Some(None) || !unit.cannot_settle(known.flatten().as_ref()) {
            return Err(refused("can still settle: call its outcome"));
        }
        if !record.locks.is_empty() || record.draft_left.is_some() {
            return Err(refused("still has locks or a draft on the device"));
        }
        if let Some(stage) = estate::stage_of(self.store, &record.id)? {
            return Err(refused(&format!("belongs to the stage {stage}")));
        }
        Ok(unit)
    }

    fn look(&self, call: &Call, record: &mut RunRecord, unit: &Unit) -> Result<RunReview, Problem> {
        // The request can have started under a higher limit than the device has now.
        let late = self.appliance.late_engine_request(call, unit)?.as_secs();
        if record.late_request.is_none_or(|before| before < late) {
            record.late_request = Some(late);
            self.store.put(record)?;
        }
        let seen = self.appliance.engine_objects(call, unit)?;
        let objects: Vec<_> = seen
            .iter()
            .map(|one| json!([key_json(&one.key), baseline_digest(one)]))
            .collect();
        let text = json!([record.id, unit.key.to_string(), objects]).to_string();
        Ok(RunReview {
            run: record.id.clone(),
            target: unit.key.clone(),
            present: seen
                .into_iter()
                .map(|one| InQuestion {
                    generation: one.provenance.revision,
                    key: one.key,
                })
                .collect(),
            close_after: record
                .doubt_since
                .unwrap_or_else(now)
                .saturating_add(record.late_request.unwrap_or(late)),
            digest: hex::encode(Sha256::digest(text)),
        })
    }
}

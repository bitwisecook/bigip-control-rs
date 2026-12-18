// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The coordinator of an estate transaction (layers.md "Two phases with a
//! durable decision"): each participant prepares in parallel, the journal
//! records the decision `commit`, then each participant switches in the
//! order of the release. A participant that refuses after the decision
//! goes to the release policy. A coordinator that restarts takes the run
//! with a higher epoch: without a decision it aborts every participant;
//! with one it resolves each switch and continues.

use std::sync::Arc;

use bigip_call::{Call, Class, Error, Problem, RunRef};
use bigip_execution::RunState;
use bigip_execution::estate::{EstateRecord, EstateState, Phase, ReleasePolicy};
use bigip_planner::Edit;

use super::{
    Adaptor, CommitOutcome, Estate, EstateTransaction, Irreversible, Prepared, outcome_of,
};

/// The status of an estate transaction, from the journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EstateStatus {
    /// The ID.
    pub id: String,
    /// The state.
    pub state: EstateState,
    /// The epoch of the coordinator.
    pub epoch: u64,
    /// True once the decision `commit` is recorded.
    pub decided: bool,
    /// Each participant, in the order of the release, with its phase: the
    /// authority of a device, or `traffic:<path>` for the traffic switch of
    /// a serving path, which is last.
    pub participants: Vec<(String, Phase)>,
    /// The first failure: the authority, the code and the message.
    pub first_failure: Option<(String, String, String)>,
}

impl From<&EstateRecord> for EstateStatus {
    fn from(record: &EstateRecord) -> Self {
        Self {
            id: record.id.clone(),
            state: record.state,
            epoch: record.epoch,
            decided: record.decision.is_some(),
            participants: record
                .participants
                .iter()
                .map(|p| (p.label(), p.phase))
                .collect(),
            first_failure: record.first_failure.clone(),
        }
    }
}

/// Prepares each transaction on a thread of its own.
fn prepare_each(
    transactions: &mut [super::Transaction],
    call: &Call,
) -> Vec<Result<Prepared, Error>> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = transactions
            .iter_mut()
            .map(|tx| scope.spawn(move || tx.prepare(call)))
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle.join().unwrap_or_else(|_| {
                    Err(Problem::new(
                        Class::Internal,
                        "bigip.estate.panic",
                        "the prepare of a participant panicked",
                    )
                    .into())
                })
            })
            .collect()
    })
}

/// The edits of one participant, for the policy `retry`.
#[derive(Clone, Debug)]
struct Edits {
    edits: Vec<Edit>,
    irreversible: Irreversible,
}

/// Every participant prepared and validated, with no decision yet. A drop
/// of the handle before `commit` leaves the run without a decision, and
/// the next recovery aborts it.
#[derive(Debug)]
pub struct PreparedEstate {
    adaptor: Adaptor,
    record: EstateRecord,
    prepared: Vec<Prepared>,
    edits: Vec<Edits>,
}

impl EstateTransaction {
    /// Sets the release policy: what the coordinator does when a
    /// participant refuses after the decision. The default is `revert`.
    pub fn policy(&mut self, policy: ReleasePolicy) -> &mut Self {
        self.policy = policy;
        self
    }

    /// The release policy.
    #[must_use]
    pub fn release_policy(&self) -> ReleasePolicy {
        self.policy
    }

    /// Prepares each participant in parallel: stage, apply the copies, take
    /// the locks and validate the switch. A failure aborts every
    /// participant, with no effect on traffic.
    ///
    /// # Errors
    /// The error of the first participant that failed, after the abort of
    /// the others; `invalid` for a rule of the estate; `conflict` for a
    /// release and stage that ran before.
    pub fn prepare(&mut self, call: &Call) -> Result<PreparedEstate, Error> {
        let previews = self.preview(call)?;
        // A step without an inverse on any device refuses the stage before
        // the first device prepares.
        for (tx, (_, preview)) in self.transactions.iter().zip(&previews) {
            preview.admit_ordered(tx.ordered)?;
            preview
                .admit_irreversible(tx.irreversible == Irreversible::Accept, &tx.call_for(call))?;
        }
        // The traffic switch of each serving path goes last.
        let paths = self.add_traffic(call, &previews)?;
        let adaptor = self.estate.adaptor.clone();
        let store = Arc::clone(&adaptor.0.store);
        let participants: Vec<(String, String)> = self
            .transactions
            .iter()
            .map(|tx| (tx.device.authority.clone(), tx.request_id.clone()))
            .collect();
        let mut record =
            EstateRecord::new(&self.release, &self.stage.name, self.policy, &participants);
        let devices = record.participants.len() - paths.len();
        for (participant, path) in record.participants[devices..].iter_mut().zip(paths) {
            participant.traffic = Some(path);
        }
        if let Some(earlier) = store.get_estate(&record.id)? {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.estate.exists",
                format!(
                    "{} of {} ran before as {}, which is {}",
                    self.stage.name,
                    self.release,
                    earlier.id,
                    earlier.state.as_str()
                ),
            )
            .into());
        }
        store.put_estate(&record)?;
        let edits: Vec<Edits> = self
            .transactions
            .iter()
            .map(|tx| Edits {
                edits: tx.edits.clone(),
                irreversible: tx.irreversible,
            })
            .collect();
        let results = prepare_each(&mut self.transactions, call);
        let mut prepared = Vec::new();
        let mut failure: Option<Error> = None;
        for ((participant, tx), result) in record
            .participants
            .iter_mut()
            .zip(&self.transactions)
            .zip(results)
        {
            participant.run = tx.run.as_ref().map(|run| run.id().to_owned());
            match result {
                Ok(handle) => {
                    participant.phase = Phase::Prepared;
                    prepared.push(handle);
                }
                Err(error) => {
                    participant.phase = Phase::Aborted;
                    if failure.is_none() {
                        let problem = error.problem();
                        record.first_failure = Some((
                            participant.label(),
                            problem.code.clone(),
                            problem.message.clone(),
                        ));
                        failure = Some(error);
                    }
                }
            }
        }
        if let Some(error) = failure {
            // An abort before the decision: each prepared participant
            // removes what it staged and gives up its locks.
            for handle in prepared {
                let _ = handle.stop();
            }
            for participant in &mut record.participants {
                participant.phase = Phase::Aborted;
            }
            record.state = EstateState::Aborted;
            store.put_estate(&record)?;
            return Err(error);
        }
        record.state = EstateState::Prepared;
        store.put_estate(&record)?;
        Ok(PreparedEstate {
            adaptor,
            record,
            prepared,
            edits,
        })
    }

    /// Prepares each participant, records the decision, and switches each
    /// participant in the order of the release.
    ///
    /// # Errors
    /// As [`Self::prepare`] and [`PreparedEstate::commit`].
    pub fn commit(&mut self, call: &Call) -> Result<Vec<(String, CommitOutcome)>, Error> {
        self.prepare(call)?.commit(call)
    }
}

impl PreparedEstate {
    /// The ID of the estate transaction in the journal.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.record.id
    }

    /// The status, from this handle.
    #[must_use]
    pub fn status(&self) -> EstateStatus {
        EstateStatus::from(&self.record)
    }

    /// Checks that each participant still holds its locks, records the
    /// decision `commit`, and switches each participant in the order of
    /// the release. After the decision, a participant that refuses goes to
    /// the release policy.
    ///
    /// # Errors
    /// `conflict` when a participant lost a lock before the decision, after
    /// the abort of every participant; `in-doubt` with the run of a switch
    /// that was possibly applied (a recovery resolves it); `partial` with
    /// the outcome of each participant when one refused after the decision.
    pub fn commit(mut self, call: &Call) -> Result<Vec<(String, CommitOutcome)>, Error> {
        let store = Arc::clone(&self.adaptor.0.store);
        // Before the decision, each lock must still be held, with its token.
        let mut lost = None;
        for handle in &self.prepared {
            let run = handle.run();
            let held = self.adaptor.with_executor(&run.authority, |e| {
                let record = e.keep(call, &run.id)?;
                Ok(record.state == RunState::Prepared
                    && record
                        .locks
                        .iter()
                        .all(|l| l.state == bigip_execution::LockState::Held))
            })?;
            if !held && lost.is_none() {
                lost = Some(run.authority.clone());
            }
        }
        if let Some(authority) = lost {
            let message = format!("{authority} lost a lock before the decision");
            self.record
                .failed(&authority, "bigip.estate.lock-lost", &message);
            for handle in self.prepared.drain(..) {
                let _ = handle.stop();
            }
            for participant in &mut self.record.participants {
                participant.phase = Phase::Aborted;
            }
            self.record.state = EstateState::Aborted;
            store.put_estate(&self.record)?;
            return Err(Problem::new(Class::Conflict, "bigip.estate.lock-lost", message).into());
        }
        // The commit point of the estate.
        self.record.decision = Some(super::now_seconds());
        self.record.state = EstateState::Decided;
        store.put_estate(&self.record)?;
        // The keepers stop: each switch gives up its locks in its own
        // transaction.
        for handle in &mut self.prepared {
            handle.stop_keeper();
        }
        switch_all(&self.adaptor, &mut self.record, call, &self.edits)
    }

    /// Aborts before the decision: each participant removes what it staged
    /// and gives up its locks.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn stop(mut self) -> Result<EstateStatus, Error> {
        for handle in self.prepared.drain(..) {
            handle.stop()?;
        }
        for participant in &mut self.record.participants {
            participant.phase = Phase::Aborted;
        }
        self.record.state = EstateState::Aborted;
        self.adaptor.0.store.put_estate(&self.record)?;
        Ok(EstateStatus::from(&self.record))
    }
}

impl Estate {
    /// Takes each estate transaction of the journal that has no final
    /// state, with a higher epoch. Without a decision it aborts every
    /// participant. With one it resolves each switch, switches the
    /// participants that did not switch yet, and applies the release
    /// policy to a refusal.
    ///
    /// # Errors
    /// The problem of the journal. The error of one estate transaction is
    /// in its status, not here.
    pub fn recover(&self, call: &Call) -> Result<Vec<EstateStatus>, Error> {
        let store = Arc::clone(&self.adaptor.0.store);
        let mut out = Vec::new();
        for mut record in store.estates()? {
            if record.state.is_final() {
                continue;
            }
            record.epoch += 1;
            store.put_estate(&record)?;
            if record.decision.is_none() {
                abort(&self.adaptor, &mut record, call)?;
            } else {
                // The edits of a retry are not in the journal: a recovery
                // reverts or holds.
                let _ = switch_all(&self.adaptor, &mut record, call, &[]);
            }
            out.push(EstateStatus::from(&record));
        }
        Ok(out)
    }

    /// The status of an estate transaction, from the journal.
    ///
    /// # Errors
    /// `not-found` for an ID that the journal does not have.
    pub fn status(&self, id: &str) -> Result<EstateStatus, Error> {
        let record = self.adaptor.0.store.get_estate(id)?.ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.estate.not-found",
                format!("no estate transaction {id}"),
            )
        })?;
        Ok(EstateStatus::from(&record))
    }
}

/// Aborts every participant of a run without a decision: a prepare that
/// a stopped coordinator left goes on to its hold, then stops.
fn abort(adaptor: &Adaptor, record: &mut EstateRecord, call: &Call) -> Result<(), Error> {
    for participant in &mut record.participants {
        if let Some(id) = &participant.run {
            let run = RunRef(id.clone());
            adaptor.with_executor(&participant.authority, |e| {
                let mut status = e.status(&run)?;
                if !status.state.is_final() && status.state != RunState::Prepared {
                    status = e.drive(call, &run)?;
                }
                if status.state == RunState::Prepared {
                    e.stop(&run)?;
                }
                Ok(())
            })?;
        }
        participant.phase = Phase::Aborted;
    }
    record.state = EstateState::Aborted;
    adaptor.0.store.put_estate(record)?;
    Ok(())
}

/// Switches each participant that has not switched, in the order of the
/// release. A switch in doubt stops the coordinator; a refusal goes to
/// the release policy.
fn switch_all(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    call: &Call,
    edits: &[Edits],
) -> Result<Vec<(String, CommitOutcome)>, Error> {
    let store = Arc::clone(&adaptor.0.store);
    let mut done: Vec<(String, CommitOutcome)> = Vec::new();
    for index in 0..record.participants.len() {
        let participant = record.participants[index].clone();
        let id = participant
            .retries
            .last()
            .or(participant.run.as_ref())
            .cloned()
            .ok_or_else(|| {
                Problem::new(
                    Class::Integrity,
                    "bigip.estate.run",
                    format!("{} has no run", participant.authority),
                )
            })?;
        let authority = participant.authority.clone();
        let label = participant.label();
        let switched = adaptor.with_executor(&authority, |e| {
            let run = RunRef(id.clone());
            let status = e.status(&run)?;
            Ok(match status.state {
                RunState::Prepared => e.proceed(call, &run)?,
                state if state.is_final() => status,
                _ => e.drive(call, &run)?,
            })
        });
        let outcome = switched.and_then(|status| outcome_of(adaptor, &authority, &status));
        match outcome {
            Ok(outcome) => {
                record.participants[index].phase = Phase::Switched;
                store.put_estate(record)?;
                done.push((label, outcome));
            }
            Err(error @ Error::InDoubt(_)) => {
                record.participants[index].phase = Phase::InDoubt;
                store.put_estate(record)?;
                return Err(error);
            }
            Err(error) => {
                record.participants[index].phase = Phase::Refused;
                let problem = error.problem();
                record.failed(&label, &problem.code, &problem.message);
                store.put_estate(record)?;
                if record.policy == ReleasePolicy::Retry
                    && participant.retries.is_empty()
                    && let Some(own) = edits.get(index)
                {
                    match retry(adaptor, &participant.request_id, &authority, own, call) {
                        Ok((run, outcome)) => {
                            record.participants[index].retries.push(run);
                            record.participants[index].phase = Phase::Switched;
                            store.put_estate(record)?;
                            done.push((label, outcome));
                            continue;
                        }
                        Err(again) => {
                            return refuse(adaptor, record, call, index, &done, &again, false);
                        }
                    }
                }
                let revert = record.policy == ReleasePolicy::Revert;
                return refuse(adaptor, record, call, index, &done, &error, revert);
            }
        }
    }
    record.state = EstateState::Committed;
    store.put_estate(record)?;
    Ok(done)
}

/// Prepares a refused participant again, with its edits, and switches it.
fn retry(
    adaptor: &Adaptor,
    request_id: &str,
    authority: &str,
    own: &Edits,
    call: &Call,
) -> Result<(String, CommitOutcome), Error> {
    let device = adaptor.device(authority)?;
    let mut tx = device.transaction(Some(&format!("{request_id}/retry")));
    tx.irreversible = own.irreversible;
    for edit in &own.edits {
        tx.push(edit.clone());
    }
    let prepared = tx.prepare(call)?;
    let run = prepared.run().id().to_owned();
    Ok((run, prepared.commit(call)?))
}

/// After a refusal at `index`: switches back each switched participant for
/// `revert`, aborts each participant that has not switched, and gives the
/// outcome of each.
fn refuse(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    call: &Call,
    index: usize,
    done: &[(String, CommitOutcome)],
    error: &Error,
    revert: bool,
) -> Result<Vec<(String, CommitOutcome)>, Error> {
    let store = Arc::clone(&adaptor.0.store);
    let mut outcomes: Vec<(String, Option<Error>)> = Vec::new();
    for (authority, outcome) in done {
        let position = record
            .participants
            .iter()
            .position(|p| p.label() == *authority);
        if revert {
            let reverted = outcome.revert(call);
            if let Some(position) = position {
                match &reverted {
                    Ok(back) => {
                        record.participants[position].phase = Phase::Reverted;
                        record.participants[position].revert = Some(back.run().id().to_owned());
                    }
                    Err(problem) => {
                        let problem = problem.problem();
                        record.failed(authority, &problem.code, &problem.message);
                    }
                }
            }
            outcomes.push((authority.clone(), reverted.err()));
        } else {
            outcomes.push((authority.clone(), None));
        }
    }
    outcomes.push((record.participants[index].label(), Some(error.clone())));
    // The participants after the refusal never switch.
    for position in index + 1..record.participants.len() {
        let participant = record.participants[position].clone();
        if let Some(id) = participant.retries.last().or(participant.run.as_ref()) {
            let _ = adaptor.with_executor(&participant.authority, |e| {
                let run = RunRef(id.clone());
                if e.status(&run)?.state == RunState::Prepared {
                    e.stop(&run)?;
                }
                Ok(())
            });
        }
        record.participants[position].phase = Phase::Aborted;
        outcomes.push((
            participant.label(),
            Some(
                Problem::new(
                    Class::Cancelled,
                    "bigip.estate.not-switched",
                    "an earlier participant refused, so this one did not switch",
                )
                .into(),
            ),
        ));
    }
    record.state = EstateState::Partial;
    store.put_estate(record)?;
    let problem = error.problem();
    Err(Error::Partial(Box::new(bigip_call::Partial {
        problem: Problem::new(
            problem.class,
            "bigip.estate.partial",
            format!(
                "{} refused after the decision; policy {}",
                record.participants[index].label(),
                record.policy.as_str()
            ),
        ),
        outcomes,
    })))
}

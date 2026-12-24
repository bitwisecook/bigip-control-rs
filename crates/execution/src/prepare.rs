// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Virtual transactions on one device: prepare, switch, finish
//! (layers.md "Virtual transactions").
//!
//! The units of an apply cycle, such as a WAF policy or an access profile,
//! run first, under the locks of every key of the run. The changes of the
//! configuration database go last, in one native transaction: the switch.
//! The switch gives up the locks before its fence, so a switch whose lock was
//! stolen fails as a whole. A run that the program holds stops before the
//! switch, in the state `prepared`, and keeps its locks.

use std::sync::Mutex;

use bigip_adaptor::lock::LockOp;
use bigip_adaptor::port::{Outcome, Proof, Transactions, Unit};
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::ObjectRef;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use crate::{Executor, RunRecord, now, store_problem};

/// The life of a lock, in seconds. Execution renews a lock when less than
/// half of it is left.
pub const LOCK_SECONDS: u64 = 60;

/// The state of one lock of a run.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum LockState {
    /// Recorded before the native change; [`Transactions::holds`] tells.
    Acquiring,
    /// This run holds it.
    Held,
    /// The switch or an abort gave it up.
    Released,
    /// Another writer took it, or it is gone.
    Lost,
}

/// One lock of a run, as the store keeps it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LockRecord {
    /// The key, in its stored form.
    pub key: Json,
    /// The token of this acquisition.
    pub token: String,
    /// Seconds since 1970 when the lock expires.
    pub expiry: u64,
    /// Its state.
    pub state: LockState,
}

impl LockRecord {
    fn key(&self) -> Result<ObjectRef, Problem> {
        bigip_adaptor::port::json_key(&self.key).ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.run.lock",
                "the record of a lock does not parse",
            )
        })
    }
}

/// The units of a change in the order of a virtual transaction, and the
/// index of the switch: the units of apply cycles first, then one unit that
/// joins every unit of the configuration database and each publish of a
/// draft. A change of one unit, or of one apply cycle, has no switch and no
/// locks; nor has a change of the configuration database alone, which is
/// one native transaction.
///
/// # Errors
/// `unsupported` for units that one native transaction cannot carry
/// together, or for apply cycles of more than one owner and no other unit.
pub fn arrange(units: &[Unit]) -> Result<(Vec<Unit>, Option<usize>), Problem> {
    if units.len() <= 1 || crate::one_cycle(units) {
        return Ok((units.to_vec(), None));
    }
    // A unit of an apply cycle goes before the switch, except the publish of
    // a draft, which the switch carries.
    let (rest, cycles): (Vec<&Unit>, Vec<&Unit>) = units
        .iter()
        .partition(|u| bigip_adaptor::port::in_switch(u));
    if rest.is_empty() {
        return Err(Problem::new(
            Class::Unsupported,
            "bigip.transaction.switch",
            "the apply cycles of more than one owner need a switch: add the change that attaches them",
        )
        .operation("execution.admit"));
    }
    // The units of the configuration database commit together: one native
    // transaction, which is the switch. An ordered plan, which the program
    // accepted, has a group for each driver: each earlier group commits in
    // its own native transaction, with its readback, and the last group is
    // the switch.
    let mut groups = Unit::groups(rest.into_iter().cloned().collect())
        .into_iter()
        .map(Unit::join)
        .collect::<Result<Vec<Unit>, Problem>>()?;
    if cycles.is_empty() && groups.len() == 1 {
        return Ok((groups, None));
    }
    let mut out: Vec<Unit> = cycles.into_iter().cloned().collect();
    out.append(&mut groups);
    let at = out.len() - 1;
    Ok((out, Some(at)))
}

/// The token of the `n`th acquisition of a run: letters and digits only.
#[must_use]
pub fn token(run: &str, n: usize) -> String {
    format!("{}{n}", &hex::encode(Sha256::digest(run))[..16])
}

/// The keys to lock: each key of the run, in one order, so two runs never
/// wait on each other in a circle.
fn keys(record: &RunRecord) -> Result<Vec<ObjectRef>, Problem> {
    let mut keys: Vec<ObjectRef> = record
        .units
        .iter()
        .map(|u| {
            Unit::from_json(u).map(|u| u.each().map(|one| one.key.clone()).collect::<Vec<_>>())
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect();
    keys.sort_by_key(ToString::to_string);
    keys.dedup();
    Ok(keys)
}

fn not_committed(cause: Problem) -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    }
}

impl Executor<'_> {
    /// Takes each lock of a virtual transaction before its first unit. Gives
    /// the outcome that ends the run when a lock is not free.
    pub(crate) fn take_locks(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
    ) -> Result<Option<Outcome>, Problem> {
        let keys = {
            let record = shared.lock().map_err(store_problem)?;
            match record.switch {
                Some(switch) if record.done <= switch && record.locks.is_empty() => keys(&record)?,
                _ => return Ok(None),
            }
        };
        for key in keys {
            let (token, expiry) = {
                let mut record = shared.lock().map_err(store_problem)?;
                let token = token(&record.id, record.locks.len() + 1);
                let expiry = now() + LOCK_SECONDS;
                record.locks.push(LockRecord {
                    key: bigip_adaptor::port::key_json(&key),
                    token: token.clone(),
                    expiry,
                    state: LockState::Acquiring,
                });
                self.store.put(&record)?;
                (token, expiry)
            };
            let acquired = match tx.lock(call, LockOp::Acquire, &key, &token, expiry) {
                Ok(()) => Ok(()),
                // The reply was lost: the held group tells.
                Err(cause) if cause.delivery == Delivery::MaybeDelivered => {
                    match tx.holds(call, &key, &token) {
                        Ok(true) => Ok(()),
                        _ => Err(cause),
                    }
                }
                Err(cause) => Err(cause),
            };
            let mut record = shared.lock().map_err(store_problem)?;
            let last = record.locks.len() - 1;
            match acquired {
                Ok(()) => {
                    record.locks[last].state = LockState::Held;
                    self.store.put(&record)?;
                }
                Err(cause) => {
                    record.locks[last].state = LockState::Released;
                    self.store.put(&record)?;
                    drop(record);
                    self.release_locks(call, shared, tx)?;
                    return Ok(Some(not_committed(cause.operation("execution.lock"))));
                }
            }
        }
        Ok(None)
    }

    /// Renews each held lock that has less than half of its life left.
    /// Gives the outcome that ends the run when a lock was lost.
    pub(crate) fn renew_locks(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
    ) -> Result<Option<Outcome>, Problem> {
        let due: Vec<(usize, LockRecord)> = {
            let record = shared.lock().map_err(store_problem)?;
            record
                .locks
                .iter()
                .enumerate()
                .filter(|(_, l)| l.state == LockState::Held && l.expiry < now() + LOCK_SECONDS / 2)
                .map(|(i, l)| (i, l.clone()))
                .collect()
        };
        for (index, lock) in due {
            let expiry = now() + LOCK_SECONDS;
            match tx.renew(call, &lock.key()?, &lock.token, expiry) {
                Ok(()) => {
                    let mut record = shared.lock().map_err(store_problem)?;
                    record.locks[index].expiry = expiry;
                    self.store.put(&record)?;
                }
                Err(cause) => {
                    if cause.code == "bigip.lock.lost" {
                        let mut record = shared.lock().map_err(store_problem)?;
                        record.locks[index].state = LockState::Lost;
                        self.store.put(&record)?;
                    }
                    self.release_locks(call, shared, tx)?;
                    return Ok(Some(not_committed(cause.operation("execution.lock"))));
                }
            }
        }
        Ok(None)
    }

    /// Gives up each held lock: an abort. A lock that is gone is lost.
    /// Before the switch, the abort first removes what the prepare staged,
    /// under the locks.
    pub(crate) fn release_locks(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
    ) -> Result<(), Problem> {
        Self::unstage(call, shared, tx)?;
        let held: Vec<(usize, LockRecord)> = {
            let record = shared.lock().map_err(store_problem)?;
            record
                .locks
                .iter()
                .enumerate()
                .filter(|(_, l)| matches!(l.state, LockState::Held | LockState::Acquiring))
                .map(|(i, l)| (i, l.clone()))
                .collect()
        };
        for (index, lock) in held {
            let state = match tx.unlock(call, &lock.key()?, &lock.token) {
                Ok(()) => LockState::Released,
                Err(cause) if cause.code == "bigip.lock.lost" => LockState::Lost,
                // The lock stays until its expiry; the next recovery tries
                // again.
                Err(_) => continue,
            };
            let mut record = shared.lock().map_err(store_problem)?;
            record.locks[index].state = state;
            self.store.put(&record)?;
        }
        Ok(())
    }

    /// Removes what each committed unit of the prepare staged, the last
    /// first, when the switch has not committed. A run of one apply cycle has no
    /// switch, and only its drafts go. A removal that fails leaves a copy that no
    /// traffic uses: the abort goes on, and the run records a draft that stays, so
    /// that a recovery removes it.
    fn unstage(
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
    ) -> Result<(), Problem> {
        let units: Vec<Unit> = {
            let record = shared.lock().map_err(store_problem)?;
            if record.switch.is_some_and(|switch| record.done > switch) {
                return Ok(());
            }
            let mut units = record.units[..record.done]
                .iter()
                .map(Unit::from_json)
                .collect::<Result<Vec<_>, Problem>>()?;
            if record.switch.is_none() {
                units.retain(|unit| bigip_adaptor::copy::made_draft(unit).is_some());
            }
            units
        };
        for unit in units.iter().rev() {
            for one in unit.each() {
                if tx.unstage(call, one).is_err() && bigip_adaptor::copy::made_draft(one).is_some()
                {
                    shared.lock().map_err(store_problem)?.draft_left = true;
                }
            }
        }
        Ok(())
    }

    /// Each committed unit that made a draft, with the unit that publishes it, which
    /// can be a part of the switch.
    fn draft_units(record: &RunRecord) -> Result<Vec<(Unit, Unit)>, Problem> {
        let units: Vec<Unit> = record
            .units
            .iter()
            .map(Unit::from_json)
            .collect::<Result<_, _>>()?;
        let (done, later) = units.split_at(record.done.min(units.len()));
        let publishes = |unit: &Unit| unit.needs.iter().any(|need| need.operation == "publish");
        let made = done.iter().flat_map(Unit::each);
        Ok(made
            .filter(|unit| bigip_adaptor::copy::made_draft(unit).is_some())
            .filter_map(|made| {
                let mut later = later.iter().flat_map(Unit::each);
                let publish = later.find(|unit| unit.key == made.key && publishes(unit))?;
                Some((made.clone(), publish.clone()))
            })
            .collect())
    }

    /// Removes the draft that a stopped run could not remove. A draft that another
    /// writer changed stays, and the record says so.
    pub(crate) fn remove_left_draft(
        &self,
        call: &Call,
        run: &bigip_call::RunRef,
    ) -> Result<Option<RunRecord>, Problem> {
        let record = self.status(run)?;
        let guard = self.execution_guard(call, &record)?;
        let mut record = self.status(run)?;
        if !record.draft_left {
            return Ok(None);
        }
        self.check_unsettled(call, &record, &guard)?;
        let Some(writes) = self.appliance.writes() else {
            return Ok(None);
        };
        let source = writes.source.as_ref();
        let mut end = "a recovery removed the draft of this run";
        for (made, publish) in Self::draft_units(&record)? {
            match bigip_adaptor::copy::own_draft(source, call, &made, &publish)? {
                Some(true) => writes.transactions.unstage(call, &made)?,
                Some(false) => end = "another writer changed the draft of this run, so it stays",
                None => {}
            }
        }
        record.draft_left = false;
        if let Some((_, message)) = &mut record.cause {
            let said = message.rsplit_once("; the draft of this run");
            *message = format!("{}; {end}", said.map_or(&**message, |(said, _)| said));
        }
        self.store.put(&record)?;
        Ok(Some(record))
    }

    /// Rechecks cleanup for a stopped preparation that never applied a unit.
    ///
    /// An unlock may have failed while stopping. Compensation can retry just
    /// that cleanup without restarting the run or dispatching a switch.
    ///
    /// # Errors
    /// The problem of the journal, gate, or cleanup.
    pub fn settle_stopped_preparation(
        &self,
        call: &Call,
        run: &bigip_call::RunRef,
    ) -> Result<bool, Problem> {
        fn safe_to_clean(record: &RunRecord) -> bool {
            record.state == crate::RunState::Stopped
                && record.done == 0
                && record.attempts.is_empty()
        }
        fn settled(record: &RunRecord) -> bool {
            record
                .locks
                .iter()
                .all(|lock| matches!(lock.state, LockState::Released | LockState::Lost))
        }

        let record = self.status(run)?;
        if !safe_to_clean(&record) || settled(&record) {
            return Ok(safe_to_clean(&record));
        }
        let guard = self.execution_guard(call, &record)?;
        let record = self.status(run)?;
        if !safe_to_clean(&record) {
            return Ok(false);
        }
        self.check_unsettled(call, &record, &guard)?;
        let Some(writes) = self.appliance.writes() else {
            return Ok(false);
        };
        let shared = Mutex::new(record);
        self.release_locks(call, &shared, writes.transactions.as_ref())?;
        let record = shared.into_inner().map_err(store_problem)?;
        Ok(settled(&record))
    }

    /// The switch unit, with the steps that give up each held lock as its
    /// guard, before the fence.
    pub(crate) fn switch_unit(
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
        mut unit: Unit,
    ) -> Result<Unit, Problem> {
        let held: Vec<(ObjectRef, String)> = {
            let record = shared.lock().map_err(store_problem)?;
            record
                .locks
                .iter()
                .filter(|l| l.state == LockState::Held)
                .map(|l| Ok((l.key()?, l.token.clone())))
                .collect::<Result<_, Problem>>()?
        };
        unit.guard = tx.release_steps_for(&unit, &held)?;
        Ok(unit)
    }

    /// After the switch committed: the switch gave up each held lock.
    pub(crate) fn switched(&self, shared: &Mutex<RunRecord>) -> Result<(), Problem> {
        let mut record = shared.lock().map_err(store_problem)?;
        for lock in &mut record.locks {
            if lock.state == LockState::Held {
                lock.state = LockState::Released;
            }
        }
        self.store.put(&record)
    }

    /// True when the run waits for the program before its switch: it is
    /// held, and every unit before the switch committed.
    pub(crate) fn at_hold(shared: &Mutex<RunRecord>) -> Result<bool, Problem> {
        let record = shared.lock().map_err(store_problem)?;
        Ok(record.hold.is_some() && record.switch == Some(record.done))
    }

    /// Keeps a prepared run: renews each lock that is near its expiry, and
    /// aborts the run at its hold limit or when a lock was lost. Gives the
    /// record; a run that is not prepared does not change.
    ///
    /// # Errors
    /// The problem of the store.
    pub fn keep(&self, call: &Call, run: &bigip_call::RunRef) -> Result<RunRecord, Problem> {
        let record = self.status(run)?;
        if record.state != crate::RunState::Prepared {
            return Ok(record);
        }
        let guard = self.execution_guard(call, &record)?;
        let record = self.status(run)?;
        if record.state != crate::RunState::Prepared {
            return Ok(record);
        }
        self.check_unsettled(call, &record, &guard)?;
        let Some(writes) = self.appliance.writes() else {
            return Ok(record);
        };
        let tx = writes.transactions.as_ref();
        let late = record.held_until.is_some_and(|until| now() >= until);
        let shared = Mutex::new(record);
        let outcome = if late {
            Some(not_committed(
                Problem::new(
                    Class::Cancelled,
                    "bigip.prepare.hold-limit",
                    "the program did not go on before the hold limit of the prepared run",
                )
                .operation("execution.keep"),
            ))
        } else {
            self.renew_locks(call, &shared, tx)?
        };
        match outcome {
            Some(outcome) => {
                self.release_locks(call, &shared, tx)?;
                let mut record = self.finish(&shared, &outcome)?;
                record.hold = None;
                self.store.put(&record)?;
                Ok(record)
            }
            None => Ok(shared.into_inner().map_err(store_problem)?),
        }
    }

    /// True when the current unit is the switch.
    pub(crate) fn at_switch(shared: &Mutex<RunRecord>) -> Result<bool, Problem> {
        let record = shared.lock().map_err(store_problem)?;
        Ok(record.switch == Some(record.done))
    }
}

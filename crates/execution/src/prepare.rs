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

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::Mutex;
use std::time::Duration;

use bigip_adaptor::lock::LockOp;
use bigip_adaptor::port::{Outcome, Proof, Transactions, Unit};
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::ObjectRef;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use crate::{Executor, RunRecord, now, store_problem};

/// The life of a lock, in seconds. Execution renews a lock when less than
/// half of it is left. Another run takes the lock over when [`LATE_COMMIT`] has
/// passed after its end: the holder cannot renew it while the device works on
/// one of its steps, and the clocks of two programs can differ.
///
/// [`LATE_COMMIT`]: crate::LATE_COMMIT
pub const LOCK_SECONDS: u64 = 60;

/// Why the draft of a run stays on the device.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum DraftLeft {
    /// It does not show what the run left there, so it can be of another writer.
    Changed,
    /// The read or the removal failed. A recovery tries again.
    NotRemoved,
}

impl DraftLeft {
    pub(crate) const fn explained(self) -> &'static str {
        match self {
            Self::Changed => {
                "the draft of this run stays, because it no longer shows what the run wrote"
            }
            Self::NotRemoved => "the draft of this run stays until a recovery removes it",
        }
    }
}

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

    /// Whether the lock is on the device, or can still arrive there.
    fn is_open(&self) -> bool {
        matches!(self.state, LockState::Held | LockState::Acquiring)
    }

    /// When the request for the lock went out, for a lock without a renewal.
    fn sent_at(&self) -> u64 {
        self.expiry.saturating_sub(LOCK_SECONDS)
    }
}

impl RunRecord {
    /// Whether the run has a lock on the device, or one that can still arrive.
    pub(crate) fn has_open_locks(&self) -> bool {
        self.locks.iter().any(LockRecord::is_open)
    }

    /// Whether the run lost no lock, and holds the lock of each key that it
    /// asked for.
    #[must_use]
    pub fn holds_each_lock(&self) -> bool {
        self.locks.iter().all(|lock| {
            lock.state != LockState::Lost
                && self
                    .locks
                    .iter()
                    .any(|other| other.key == lock.key && other.state == LockState::Held)
        })
    }

    fn keys_without_lock(&self) -> Result<Vec<ObjectRef>, Problem> {
        let held = self.locks.iter().filter(|l| l.state == LockState::Held);
        let held: Vec<ObjectRef> = held.map(LockRecord::key).collect::<Result<_, _>>()?;
        let mut keys = keys(self)?;
        keys.retain(|key| !held.contains(key));
        Ok(keys)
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
    // A WAF task cannot check the locks of a switch.
    if let Some(unit) = groups
        .last()
        .filter(|unit| unit.route == bigip_adaptor::codec::asm::ROUTE)
    {
        return Err(Problem::new(
            Class::Unsupported,
            "bigip.transaction.switch",
            format!(
                "{} cannot commit with another change: give it a transaction of its own",
                unit.key
            ),
        )
        .operation("execution.admit"));
    }
    let mut out: Vec<Unit> = cycles.into_iter().cloned().collect();
    out.append(&mut groups);
    let at = out.len() - 1;
    Ok((out, Some(at)))
}

/// [`arrange`] for a request. The undo of a stage can have apply cycles of more
/// than one owner alone, because the change that attaches them never ran. Traffic
/// already uses each owner, so its cycles run one after the other.
pub(crate) fn arrange_request(
    request: &str,
    units: &[Unit],
) -> Result<(Vec<Unit>, Option<usize>), Problem> {
    let is_undo = crate::reverted_run(request).is_some();
    if is_undo && !units.iter().any(bigip_adaptor::port::in_switch) {
        return Ok((units.to_vec(), None));
    }
    arrange(units)
}

/// The token of the `n`th acquisition of a run: letters and digits only. Two
/// programs can have a run with the same ID, so a part of it is random.
fn token(run: &str, n: usize) -> String {
    let random = RandomState::new().hash_one(n);
    let run = &hex::encode(Sha256::digest(run))[..8];
    format!("{run}{random:016x}{n}")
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
    /// Takes each lock of a virtual transaction before its first unit, and each
    /// one that a stopped process did not get. Gives the outcome that ends the
    /// run when a lock is not free.
    pub(crate) fn take_locks(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
    ) -> Result<Option<Outcome>, Problem> {
        let keys = {
            let record = shared.lock().map_err(store_problem)?;
            match record.switch {
                Some(switch) if record.done <= switch => record.keys_without_lock()?,
                _ => return Ok(None),
            }
        };
        for key in keys {
            if let Err(cause) = self.take_lock(call, shared, tx, &key)? {
                self.release_locks(call, shared, tx)?;
                return Ok(Some(not_committed(cause.operation("execution.lock"))));
            }
        }
        Ok(None)
    }

    fn take_lock(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
        key: &ObjectRef,
    ) -> Result<Result<(), Problem>, Problem> {
        let mark = |index: usize, state: LockState| {
            let mut record = shared.lock().map_err(store_problem)?;
            record.locks[index].state = state;
            self.store.put(&record)
        };
        let json = bigip_adaptor::port::key_json(key);
        // A process that stopped after the send does not know the result.
        let earlier = {
            let record = shared.lock().map_err(store_problem)?;
            let unknown = |l: &LockRecord| l.key == json && l.state == LockState::Acquiring;
            record
                .locks
                .iter()
                .rposition(unknown)
                .map(|i| (i, record.locks[i].token.clone()))
        };
        if let Some((index, token)) = earlier
            && matches!(tx.holds(call, key, &token), Ok(true))
        {
            mark(index, LockState::Held)?;
            return Ok(Ok(()));
        }
        let (run, index, token, expiry) = {
            let mut record = shared.lock().map_err(store_problem)?;
            let index = record.locks.len();
            let token = token(&record.id, index + 1);
            let expiry = now() + LOCK_SECONDS;
            record.locks.push(LockRecord {
                key: json,
                token: token.clone(),
                expiry,
                state: LockState::Acquiring,
            });
            self.store.put(&record)?;
            (record.id.clone(), index, token, expiry)
        };
        let mut locked = tx.lock(call, LockOp::Acquire, key, &token, expiry);
        if let Err(held) = &mut locked
            && held.code == "bigip.lock.held"
            && let Ok(Some(holder)) = tx.holder(call, key)
        {
            let free_at = holder.expiry.saturating_add(crate::LATE_COMMIT.as_secs());
            if now() >= free_at || self.is_over(&run, &holder.token)? {
                match tx.steal(call, key, &holder.token, &token, expiry) {
                    // Another writer was first, so it holds the lock now.
                    Err(cause) if cause.code == "bigip.lock.lost" => {}
                    result => locked = result,
                }
            } else {
                let wait = free_at - now();
                held.message = format!(
                    "{}; if it does not renew the lock, another run can take it in {wait} s",
                    held.message
                );
            }
        }
        match locked {
            Ok(()) => mark(index, LockState::Held)?,
            // The reply was lost: the held group tells. While it is missing, the
            // request can still take effect, so the lock stays unsettled.
            Err(cause) if cause.delivery == Delivery::MaybeDelivered => {
                if !matches!(tx.holds(call, key, &token), Ok(true)) {
                    return Ok(Err(cause));
                }
                mark(index, LockState::Held)?;
            }
            Err(cause) => {
                mark(index, LockState::Released)?;
                return Ok(Err(cause));
            }
        }
        Ok(Ok(()))
    }

    /// Whether the token is of an ended run of this journal, or of an earlier
    /// try of this run. Then no one uses the lock.
    fn is_over(&self, run: &str, token: &str) -> Result<bool, Problem> {
        Ok(self.store.all()?.iter().any(|other| {
            (other.id == run || other.state.is_final())
                && other.locks.iter().any(|lock| lock.token == token)
        }))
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
        self.unstage(call, shared, tx)?;
        self.unlock_all(call, shared, tx, crate::LATE_COMMIT)
    }

    /// Gives up each lock that the run holds, or can still get: a request for a
    /// lock can take effect until `late_commit` after its send.
    fn unlock_all(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
        late_commit: Duration,
    ) -> Result<(), Problem> {
        let held: Vec<(usize, LockRecord)> = {
            let record = shared.lock().map_err(store_problem)?;
            record
                .locks
                .iter()
                .enumerate()
                .filter(|(_, l)| l.is_open())
                .map(|(i, l)| (i, l.clone()))
                .collect()
        };
        for (index, lock) in held {
            let state = match tx.unlock(call, &lock.key()?, &lock.token) {
                Ok(()) => LockState::Released,
                Err(cause) if cause.code != "bigip.lock.lost" => continue,
                Err(_) if lock.state == LockState::Held => LockState::Lost,
                Err(_) if now() >= lock.sent_at() + late_commit.as_secs() => LockState::Released,
                // The next recovery tries again.
                Err(_) => continue,
            };
            let mut record = shared.lock().map_err(store_problem)?;
            record.locks[index].state = state;
            self.store.put(&record)?;
        }
        Ok(())
    }

    /// Gives up the locks that an ended run still has on the device, or that can
    /// still arrive there.
    pub(crate) fn release_left_locks(
        &self,
        call: &Call,
        run: &bigip_call::RunRef,
        late_commit: Duration,
    ) -> Result<Option<RunRecord>, Problem> {
        let record = self.status(run)?;
        let guard = self.execution_guard(call, &record)?;
        let record = self.status(run)?;
        let Some(writes) = self.appliance.writes() else {
            return Ok(None);
        };
        self.check_unsettled(call, &record, &guard)?;
        let before = record.locks.clone();
        let shared = Mutex::new(record);
        self.unlock_all(call, &shared, writes.transactions.as_ref(), late_commit)?;
        let record = shared.into_inner().map_err(store_problem)?;
        Ok((record.locks != before).then_some(record))
    }

    /// Removes what each committed unit of the prepare staged, the last
    /// first, when the switch has not committed. A run of one apply cycle has no
    /// switch, and only its drafts go. A removal that fails leaves a copy that no
    /// traffic uses: the abort goes on, and the run records a draft that stays, so
    /// that a recovery removes it.
    fn unstage(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
    ) -> Result<(), Problem> {
        let record = shared.lock().map_err(store_problem)?.clone();
        if record.switch.is_some_and(|switch| record.done > switch) {
            return Ok(());
        }
        let left = self.remove_drafts(call, &record, tx)?;
        if left.is_some() {
            shared.lock().map_err(store_problem)?.draft_left = left;
        }
        if record.switch.is_some() {
            let staged = Self::done_units(&record)?;
            for one in staged.iter().rev().flat_map(Unit::each) {
                if bigip_adaptor::copy::made_draft(one).is_none() {
                    let _ = tx.unstage(call, one);
                }
            }
        }
        Ok(())
    }

    fn done_units(record: &RunRecord) -> Result<Vec<Unit>, Problem> {
        let done = record.units[..record.done].iter();
        done.map(Unit::from_json).collect()
    }

    /// Removes each draft of the run, and gives why one stays.
    fn remove_drafts(
        &self,
        call: &Call,
        record: &RunRecord,
        tx: &dyn Transactions,
    ) -> Result<Option<DraftLeft>, Problem> {
        let done = Self::done_units(record)?;
        let drafts = done.iter().flat_map(Unit::each);
        Ok(drafts
            .filter(|one| bigip_adaptor::copy::made_draft(one).is_some())
            .filter_map(|made| self.remove_draft(call, record, made, tx))
            .max())
    }

    /// Removes the draft that a stopped run could not remove.
    pub(crate) fn remove_left_draft(
        &self,
        call: &Call,
        run: &bigip_call::RunRef,
    ) -> Result<Option<RunRecord>, Problem> {
        let record = self.status(run)?;
        let guard = self.execution_guard(call, &record)?;
        let mut record = self.status(run)?;
        let (Some(DraftLeft::NotRemoved), Some(writes)) =
            (record.draft_left, self.appliance.writes())
        else {
            return Ok(None);
        };
        self.check_unsettled(call, &record, &guard)?;
        let left = self.remove_drafts(call, &record, writes.transactions.as_ref())?;
        if left == record.draft_left {
            return Ok(None);
        }
        let end = left.map_or("a recovery removed the draft of this run", |left| {
            left.explained()
        });
        if let Some((_, message)) = &mut record.cause {
            let before = message.strip_suffix(DraftLeft::NotRemoved.explained());
            let before = before.unwrap_or(message).trim_end_matches("; ");
            *message = format!("{before}; {end}");
        }
        record.draft_left = left;
        self.store.put(&record)?;
        Ok(Some(record))
    }

    /// Removes the draft that `made` put on the device, and gives why it stays if it
    /// does. A recovery can come long after the run, so the draft must still show what
    /// the run left there.
    fn remove_draft(
        &self,
        call: &Call,
        record: &RunRecord,
        made: &Unit,
        tx: &dyn Transactions,
    ) -> Option<DraftLeft> {
        let later = record.units.get(record.done..).unwrap_or_default();
        let later: Vec<Unit> = later
            .iter()
            .filter_map(|unit| Unit::from_json(unit).ok())
            .collect();
        let publish = later.iter().flat_map(Unit::each).find(|unit| {
            unit.key == made.key && unit.needs.iter().any(|need| need.operation == "publish")
        });
        let (Some(publish), Some(writes)) = (publish, self.appliance.writes()) else {
            return Some(DraftLeft::Changed);
        };
        let own = bigip_adaptor::copy::own_draft(writes.source.as_ref(), call, made, publish);
        match own {
            Ok(None) => None,
            Ok(Some(true)) if tx.unstage(call, made).is_ok() => None,
            Ok(Some(false)) => Some(DraftLeft::Changed),
            _ => Some(DraftLeft::NotRemoved),
        }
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
            !record.has_open_locks()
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

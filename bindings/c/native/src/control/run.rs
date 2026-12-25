// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Runs, their statuses and their outcomes.

use std::ffi::{CString, c_char};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bigip_control::Call;
use bigip_control::Error as CoreError;
use bigip_control::blocking::{self};
use bigip_control_protocol::run_review;

use crate::ffi::Out;

use super::call::{CallHandle, wait};
use super::error::{ErrorHandle, ErrorOut, borrowed, invalid, json_out, status, text};
use super::value::text_in;

/// The statuses of the runs that a recovery continued.
pub struct RunStatuses(pub(super) Vec<RunStatusHandle>);

/// The number of statuses.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_statuses_count(statuses: Option<&RunStatuses>) -> usize {
    statuses.map_or(0, |s| s.0.len())
}

/// A status, lent until the list is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_statuses_at(
    statuses: Option<&RunStatuses>,
    index: usize,
) -> Option<&RunStatusHandle> {
    statuses.and_then(|s| s.0.get(index))
}

/// Frees a list of statuses. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_statuses_free(_: Option<Box<RunStatuses>>) {}

/// A durable run.
pub struct RunHandle {
    pub(super) run: blocking::Run,
    id: CString,
}

impl RunHandle {
    pub(super) fn new(run: blocking::Run) -> Self {
        Self {
            id: text(run.id()),
            run,
        }
    }
}

/// The status of a run, from the journal.
pub struct RunStatusHandle {
    id: CString,
    state: CString,
    attempts: u32,
    cause: Option<ErrorHandle>,
    closed: Option<CString>,
}

impl RunStatusHandle {
    pub(super) fn new(status: &blocking::RunStatus) -> Self {
        Self {
            id: text(&status.id),
            state: text(&status.state),
            attempts: u32::try_from(status.attempts).unwrap_or(u32::MAX),
            cause: status
                .cause
                .as_ref()
                .map(|p| ErrorHandle::from(&CoreError::from(p.clone()))),
            closed: status
                .closed
                .as_ref()
                .map(|closed| text(&run_review::closure(closed).to_string())),
        }
    }
}

/// Frees a run. The run continues. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_free(_: Option<Box<RunHandle>>) {}

/// The run ID. `bigip_adaptor_run()` finds it from another process.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_id(run: Option<&RunHandle>) -> *const c_char {
    borrowed(run.map(|r| &r.id))
}

/// The status. It reads only the journal.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_of(
    run: Option<&RunHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatusHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        let status = wait(call, || None, move |_| run.status())?;
        Ok(RunStatusHandle::new(&status))
    })
}

/// Continues the run until it has an outcome or is in doubt. The limit ends
/// the wait, never the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_outcome(
    run: Option<&RunHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        let id = run.id().to_owned();
        wait(call, move || Some(id), move |_| run.outcome(&Call::new())).map(OutcomeHandle::new)
    })
}

/// Asks the core to stop the run at the next safe point.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_stop(
    run: Option<&RunHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatusHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        let status = wait(call, || None, move |_| run.stop())?;
        Ok(RunStatusHandle::new(&status))
    })
}

/// Reads what the device shows for a run in doubt that no later read can
/// settle, as JSON. It changes nothing on the device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_review(
    run: Option<&RunHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        wait(call, || None, move |call| run.review(call)).map(|seen| run_review::report(&seen))
    })
}

/// Ends a run in doubt that a person reviewed. It changes nothing on the
/// device.
///
/// # Safety
/// `digest`, `actor` and `reason` are readable strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_run_close(
    run: Option<&RunHandle>,
    digest: *const c_char,
    actor: *const c_char,
    reason: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatusHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        // SAFETY: the caller promises readable strings.
        let digest = unsafe { text_in(digest, "digest") }?.to_owned();
        // SAFETY: as above.
        let actor = unsafe { text_in(actor, "actor") }?.to_owned();
        // SAFETY: as above.
        let reason = unsafe { text_in(reason, "reason") }?.to_owned();
        let status = wait(
            call,
            || None,
            move |call| run.close(call, &digest, &actor, &reason),
        )?;
        Ok(RunStatusHandle::new(&status))
    })
}

/// The run ID of a status.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_id(status: Option<&RunStatusHandle>) -> *const c_char {
    borrowed(status.map(|s| &s.id))
}

/// The state, such as `admitted`, `committed` or `in-doubt`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_state(status: Option<&RunStatusHandle>) -> *const c_char {
    borrowed(status.map(|s| &s.state))
}

/// The number of attempts.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_attempts(status: Option<&RunStatusHandle>) -> u32 {
    status.map_or(0, |s| s.attempts)
}

/// Why the run did not commit or is in doubt, or what a revert did not find.
/// It is lent until the status is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_cause(status: Option<&RunStatusHandle>) -> Option<&ErrorHandle> {
    status.and_then(|s| s.cause.as_ref())
}

/// Who ended this run in doubt, why and when, as JSON lent until the status is
/// freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_closed(status: Option<&RunStatusHandle>) -> *const c_char {
    borrowed(status.and_then(|s| s.closed.as_ref()))
}

/// Frees a status. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_free(_: Option<Box<RunStatusHandle>>) {}

/// The outcome of a run.
pub struct OutcomeHandle {
    outcome: Mutex<blocking::CommitOutcome>,
    attempt: Option<CString>,
    audit: Option<CString>,
}

impl OutcomeHandle {
    pub(super) fn new(outcome: blocking::CommitOutcome) -> Self {
        Self {
            attempt: outcome.attempt().map(text),
            audit: outcome.audit().map(|a| text(&a.to_string())),
            outcome: Mutex::new(outcome),
        }
    }

    pub(super) fn outcome(&self) -> MutexGuard<'_, blocking::CommitOutcome> {
        self.outcome.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Frees an outcome. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_free(_: Option<Box<OutcomeHandle>>) {}

/// The audit of the commit as JSON, or null when the run has none. The
/// outcome owns the text.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_audit(outcome: Option<&OutcomeHandle>) -> *const c_char {
    borrowed(outcome.and_then(|o| o.audit.as_ref()))
}

/// True when the run committed. False when the device already had the
/// values, so the run owns nothing.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_committed(outcome: Option<&OutcomeHandle>) -> bool {
    outcome.is_some_and(|o| o.outcome().is_committed())
}

/// The attempt that committed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_attempt(outcome: Option<&OutcomeHandle>) -> *const c_char {
    borrowed(outcome.and_then(|o| o.attempt.as_ref()))
}

/// The run of the outcome.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_run(
    outcome: Option<&OutcomeHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
) -> bool {
    let run = outcome.map(|o| RunHandle::new(o.outcome().run().clone()));
    let found = run.is_some();
    if let Some(out) = out {
        out.write(run.map(Box::new));
    }
    found
}

/// Accepts the steps of the revert that have no inverse. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_accept_irreversible(outcome: Option<&OutcomeHandle>) {
    if let Some(outcome) = outcome {
        outcome.outcome().accept_irreversible();
    }
}

/// Accepts a revert that runs as ordered groups. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_accept_ordered(outcome: Option<&OutcomeHandle>) {
    if let Some(outcome) = outcome {
        outcome.outcome().accept_ordered();
    }
}

/// Refuses every step of the revert that has no inverse, also after an
/// accept. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_forbid_irreversible(outcome: Option<&OutcomeHandle>) {
    if let Some(outcome) = outcome {
        outcome.outcome().forbid_irreversible();
    }
}

/// A new transaction that restores the values before the run, and its
/// outcome.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_revert(
    outcome: Option<&OutcomeHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let outcome = outcome
            .ok_or_else(|| invalid("missing outcome"))?
            .outcome()
            .clone();
        wait(call, || None, move |_| outcome.revert(&Call::new())).map(OutcomeHandle::new)
    })
}

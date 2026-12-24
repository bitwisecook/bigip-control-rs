// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Calls: the limit and the cancellation of a wait.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use bigip_control::record::{WAIT_CANCELLED, WAIT_TIMEOUT};
use bigip_control::{Call, Class, Delivery, Error as CoreError, Problem};
use bigip_control_protocol::adaptor::raw::Gate;

use super::error::Outcome;
/// A call: the limit and the cancellation of the waits that use it.
#[derive(Clone)]
pub struct CallHandle(Arc<CallShared>);

struct CallShared {
    /// The number of the call in this process, from 1. No other call gets it.
    id: u64,
    /// The limit and the cancellation, which a raw change also checks itself.
    budget: Call,
    cancelled: Mutex<bool>,
    wake: Condvar,
}

impl CallShared {
    pub(super) fn cancelled(&self) -> MutexGuard<'_, bool> {
        self.cancelled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

thread_local! {
    /// The number of the call whose work runs on this thread, or 0.
    static CURRENT: Cell<u64> = const { Cell::new(0) };
}

/// The work of a call on this thread, until it is dropped.
struct Current(u64);

impl Current {
    fn enter(call: &CallShared) -> Self {
        Self(CURRENT.replace(call.id))
    }
}

impl Drop for Current {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}

/// A new call. Its limit counts from now, for every wait that uses it, and 0
/// has no limit.
#[unsafe(no_mangle)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "the C caller owns the handle"
)]
pub extern "C" fn bigip_call_new(timeout_ms: u32) -> Box<CallHandle> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Box::new(CallHandle(Arc::new(CallShared {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        budget: if timeout_ms == 0 {
            Call::new()
        } else {
            Call::within(Duration::from_millis(u64::from(timeout_ms)))
        },
        cancelled: Mutex::new(false),
        wake: Condvar::new(),
    })))
}

/// Ends each wait that uses the call, now and later. Any thread can call it,
/// also while a wait is in progress. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_call_cancel(call: Option<&CallHandle>) {
    if let Some(call) = call {
        call.0.budget.cancel();
        *call.0.cancelled() = true;
        call.0.wake.notify_all();
    }
}

/// True after `bigip_call_cancel()`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_call_cancelled(call: Option<&CallHandle>) -> bool {
    call.is_some_and(|call| *call.0.cancelled())
}

/// The number of a call in this process, or 0 for NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_call_id(call: Option<&CallHandle>) -> u64 {
    call.map_or(0, |call| call.0.id)
}

/// The number of the call whose work runs on this thread, or 0.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_call_current() -> u64 {
    CURRENT.get()
}

/// Frees a call. Free it only after each wait that uses it has returned.
/// NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_call_free(_: Option<Box<CallHandle>>) {}

/// Runs work with the shared C call budget and checks it before admission.
pub(super) fn with_call_budget<T>(
    call: Option<&CallHandle>,
    id: &str,
    work: impl FnOnce(&Call) -> Outcome<T>,
) -> Outcome<T> {
    let Some(call) = call else {
        return work(&Call::new());
    };
    let _current = Current::enter(&call.0);
    let budget = &call.0.budget;
    budget
        .check()
        .map_err(Into::into)
        .and_then(|()| work(budget))
        .map_err(|error| {
            let (code, message) = match error.problem().code.as_str() {
                "bigip.call.cancelled" => (WAIT_CANCELLED, "the call was cancelled"),
                "bigip.call.deadline" => (WAIT_TIMEOUT, "the call reached its limit"),
                _ => return error,
            };
            Problem::new(Class::Cancelled, code, message)
                .target(id)
                .into()
        })
}

fn fault() -> CoreError {
    Problem::new(Class::Internal, "bigip.c.panic", "a fault in the library").into()
}

/// Runs a wait. Without a call, the work runs on the thread of the caller.
/// With a call, it runs on a thread of the library, and the wait ends when the
/// work ends, the call is cancelled, or its limit passes. Then work before an
/// admission stops at its next check, and a run continues on its own call.
pub(super) fn wait<T: Send + 'static>(
    call: Option<&CallHandle>,
    run: impl FnOnce() -> Option<String>,
    work: impl FnOnce(&Call) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    let Some(handle) = call else {
        return work(&Call::new());
    };
    let shared = Arc::clone(&handle.0);
    let ended = |code: &str, message: &str| {
        let mut problem = Problem::new(Class::Cancelled, code, message);
        if let Some(run) = run() {
            problem = problem.target(run);
        }
        Err(problem.into())
    };
    if *shared.cancelled() {
        return ended(
            WAIT_CANCELLED,
            "the call was cancelled before the work started",
        );
    }
    let core = Call::new();
    let worker = core.clone();
    let slot: Arc<Mutex<Option<Outcome<T>>>> = Arc::new(Mutex::new(None));
    let (put, notify) = (Arc::clone(&slot), Arc::clone(&shared));
    thread::Builder::new()
        .name("bigip-call".into())
        .spawn(move || {
            let _current = Current::enter(&notify);
            let result =
                catch_unwind(AssertUnwindSafe(|| work(&worker))).unwrap_or_else(|_| Err(fault()));
            // The result goes in under the lock of the call, so the wait
            // never misses the wake.
            let _held = notify.cancelled();
            *put.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
            notify.wake.notify_all();
        })
        .map_err(|e| Problem::new(Class::Internal, "bigip.c.thread", e.to_string()))?;
    let mut cancelled = shared.cancelled();
    loop {
        if let Some(result) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() {
            return result;
        }
        if *cancelled {
            drop(cancelled);
            core.cancel();
            return ended(
                WAIT_CANCELLED,
                "the wait was cancelled; a run that was admitted continues",
            );
        }
        match shared.budget.remaining() {
            Some(Duration::ZERO) => {
                drop(cancelled);
                core.cancel();
                return ended(
                    WAIT_TIMEOUT,
                    "the wait ended at its limit; a run that was admitted continues",
                );
            }
            Some(left) => {
                cancelled = shared
                    .wake
                    .wait_timeout(cancelled, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            None => {
                cancelled = shared
                    .wake
                    .wait(cancelled)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

/// As [`wait`], for a request without a run. When the wait ends early and the request
/// possibly went to the device, the error says so. After a cancel or at the limit, no change
/// goes to the device, also before this thread wakes.
pub(super) fn wait_for_request<T: Send + 'static>(
    call: Option<&CallHandle>,
    work: impl FnOnce(&Gate) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    let caller = call.map_or_else(Call::new, |call| call.0.budget.clone());
    let state = Arc::new(OnceLock::<Gate>::new());
    let seen = Arc::clone(&state);
    let result = wait(
        call,
        || None,
        move |call| {
            let gate = state.get_or_init(|| Gate::new(call.clone(), caller));
            // Here, and not in the caller, because a fault after a change is in doubt.
            catch_unwind(AssertUnwindSafe(|| work(gate))).unwrap_or_else(|_| Err(fault()))
        },
    );
    let gate = seen.get();
    // The work can see the end of the call before this thread does.
    let result = match gate.and_then(Gate::refusal) {
        Some(ended) => {
            let (code, message) = if ended.class == Class::Cancelled {
                (WAIT_CANCELLED, "the wait was cancelled")
            } else {
                (WAIT_TIMEOUT, "the wait ended at its limit")
            };
            Err(Problem::new(Class::Cancelled, code, message).into())
        }
        None => result,
    };
    result.map_err(|error| {
        let message = match &error {
            CoreError::Cancelled(_) => "the wait ended",
            CoreError::Internal(problem) => &problem.message,
            _ => return error,
        };
        if !gate.is_some_and(Gate::sent) {
            return error;
        }
        Problem {
            message: format!("{message}, and the device possibly got the request"),
            ..error.problem().clone()
        }
        .delivered(Delivery::MaybeDelivered)
        .into()
    })
}

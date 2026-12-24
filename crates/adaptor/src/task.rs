// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The wait for a task that the device runs after it accepted a request.

use std::time::Duration;

use bigip_call::{Call, Problem};

/// The longest wait of a call that has no deadline.
pub(crate) const LIMIT: Duration = Duration::from_mins(10);
const FIRST_PAUSE: Duration = Duration::from_millis(200);
const LONGEST_PAUSE: Duration = Duration::from_secs(2);

/// Reads a task until it ends, and gives the last reading. The wait stops at
/// the deadline or the cancellation of the call, and at `limit`. A task can
/// restart the service that reports it, so a transient problem does not end
/// the wait. The wait only reads, so the caller can do it again later.
///
/// # Errors
/// The problem of the last reading.
pub(crate) fn wait<T>(
    call: &Call,
    limit: Duration,
    running: impl Fn(&T) -> bool,
    mut read: impl FnMut() -> Result<T, Problem>,
) -> Result<T, Problem> {
    let mut left = limit;
    let mut pause = FIRST_PAUSE;
    loop {
        let found = read();
        let again = match &found {
            Ok(task) => running(task),
            Err(problem) => problem.class.is_transient(),
        };
        // A browser has no thread that can sleep.
        if !again || left.is_zero() || cfg!(target_family = "wasm") {
            return found;
        }
        pause = pause.min(left);
        call.sleep(pause);
        if call.check().is_err() {
            return found;
        }
        left -= pause;
        pause = (pause * 2).min(LONGEST_PAUSE);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use bigip_call::Class;

    use super::*;

    fn problem(class: Class) -> Problem {
        Problem::new(class, "fixture.read", "the read failed")
    }

    #[test]
    fn a_wait_ends_with_the_task_and_passes_a_short_loss_of_contact() {
        let reads = Cell::new(0);
        let found = wait(
            &Call::new(),
            LIMIT,
            |state| *state == "running",
            || {
                reads.set(reads.get() + 1);
                match reads.get() {
                    1 => Ok("running"),
                    2 => Err(problem(Class::Unavailable)),
                    _ => Ok("done"),
                }
            },
        );
        assert_eq!((found, reads.get()), (Ok("done"), 3));
    }

    #[test]
    fn a_wait_ends_at_each_limit_with_the_last_reading() {
        let short = Duration::from_millis(50);
        let cancelled = Call::new();
        cancelled.cancel();
        for (call, limit) in [
            (Call::new(), short),
            (Call::within(short), LIMIT),
            (cancelled, LIMIT),
        ] {
            assert_eq!(
                wait(&call, limit, |_| true, || Ok("running")),
                Ok("running")
            );
        }
    }

    #[test]
    fn a_permanent_problem_ends_the_wait_at_once() {
        let reads = Cell::new(0);
        let found = wait::<()>(
            &Call::new(),
            LIMIT,
            |()| true,
            || {
                reads.set(reads.get() + 1);
                Err(problem(Class::Denied))
            },
        );
        assert_eq!(found.unwrap_err().class, Class::Denied);
        assert_eq!(reads.get(), 1);
    }
}

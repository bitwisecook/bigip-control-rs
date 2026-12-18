// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Writes in parallel on one appliance.
//!
//! Units with separate conflict keys run at the same time, up to a limit for
//! each appliance. A unit whose key another unit holds waits until that unit
//! ends, then qualifies again against a fresh read. The gate is in one
//! process: the lock on the device, for other processes, is a part of the
//! virtual transaction.

use std::collections::BTreeSet;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use bigip_call::{Call, Class, Problem};

/// The limit of units in parallel on one appliance, as a host such as
/// Terraform applies ten resources at a time.
pub const PARALLEL: usize = 10;

/// The longest wait between two checks of the call.
const TICK: Duration = Duration::from_millis(100);

#[derive(Debug, Default)]
struct Held {
    running: usize,
    keys: BTreeSet<String>,
}

/// The gate of one appliance.
#[derive(Debug)]
pub struct Gate {
    limit: usize,
    held: Mutex<Held>,
    freed: Condvar,
}

impl Default for Gate {
    fn default() -> Self {
        Self::new(PARALLEL)
    }
}

impl Gate {
    /// A gate that lets `limit` units run at the same time. A limit of 0 is 1.
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            held: Mutex::new(Held::default()),
            freed: Condvar::new(),
        }
    }

    /// Waits until the key is free and a place is free, then holds both
    /// until the pass is dropped.
    ///
    /// # Errors
    /// `cancelled` or `deadline` from the call, with nothing held.
    pub fn enter(&self, call: &Call, key: &str) -> Result<Pass<'_>, Problem> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            call.check().map_err(|p| p.operation("execution.gate"))?;
            if held.running < self.limit && !held.keys.contains(key) {
                held.running += 1;
                held.keys.insert(key.to_owned());
                return Ok(Pass {
                    gate: self,
                    key: key.to_owned(),
                });
            }
            let wait = call.remaining().map_or(TICK, |left| left.min(TICK));
            held = self
                .freed
                .wait_timeout(held, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// The number of units that run now.
    #[must_use]
    pub fn running(&self) -> usize {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .running
    }
}

/// A unit that holds its key and its place in the gate.
#[derive(Debug)]
pub struct Pass<'a> {
    gate: &'a Gate,
    key: String,
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        let mut held = self
            .gate
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.running = held.running.saturating_sub(1);
        held.keys.remove(&self.key);
        self.gate.freed.notify_all();
    }
}

/// The problem of a change set that needs more than one unit.
#[must_use]
pub fn more_than_one_unit(units: usize) -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.transaction.units",
        format!(
            "the change needs {units} units: more than one unit needs a virtual transaction, which is not built yet; give each object its own transaction"
        ),
    )
    .operation("execution.admit")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;

    #[test]
    fn units_with_separate_keys_run_together_and_the_same_key_waits() {
        let gate = Arc::new(Gate::new(4));
        let inside = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let mut threads = vec![];
        for n in 0..8 {
            let (gate, inside, most) = (gate.clone(), inside.clone(), most.clone());
            threads.push(thread::spawn(move || {
                // Two threads for each key.
                let key = format!("/P/pool{}", n % 4);
                let _pass = gate.enter(&Call::new(), &key).unwrap();
                let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(30));
                inside.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for t in threads {
            t.join().unwrap();
        }
        assert!(most.load(Ordering::SeqCst) <= 4, "the limit holds");
        assert!(
            most.load(Ordering::SeqCst) >= 2,
            "separate keys run together"
        );
        assert_eq!(gate.running(), 0);
    }

    #[test]
    fn a_held_key_waits_until_the_deadline_of_the_call() {
        let gate = Gate::new(2);
        let _first = gate.enter(&Call::new(), "/P/web").unwrap();
        let problem = gate
            .enter(&Call::within(Duration::from_millis(50)), "/P/web")
            .unwrap_err();
        assert_eq!(problem.class, Class::Deadline);
        assert!(gate.enter(&Call::new(), "/P/api").is_ok());
    }
}

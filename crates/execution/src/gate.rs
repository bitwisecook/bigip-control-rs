// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Writes in parallel on one appliance.
//!
//! Units with separate conflict keys run at the same time, up to a limit for
//! each appliance. A unit whose key another unit holds waits until that unit
//! ends, then qualifies again against a fresh read. This gate is in one
//! process. The file journal coordinates its participating executors across
//! processes. Virtual transactions also use locks on the device.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use bigip_call::{Call, Problem, clock};

/// The limit of units in parallel on one appliance, as a host such as
/// Terraform applies ten resources at a time.
pub const PARALLEL: usize = 10;

/// The longest wait between two checks of the call.
const TICK: Duration = Duration::from_millis(100);

#[derive(Debug, Default)]
struct Held {
    running: usize,
    exclusive: bool,
    keys: BTreeSet<String>,
}

/// The gate of one appliance.
pub struct Gate {
    limit: usize,
    held: Mutex<Held>,
    freed: Condvar,
    idle: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl fmt::Debug for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gate")
            .field("limit", &self.limit)
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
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
            idle: OnceLock::new(),
        }
    }

    /// Runs work now if no unit runs, and each time that the last unit ends.
    /// A second call keeps the work of the first.
    pub fn when_idle(&self, work: impl Fn() + Send + Sync + 'static) {
        let work = self.idle.get_or_init(|| Box::new(work));
        if self.running() == 0 {
            work();
        }
    }

    /// Waits until the key is free and a place is free, then holds both
    /// until the pass is dropped.
    ///
    /// # Errors
    /// `cancelled` or `deadline` from the call, with nothing held.
    pub fn enter(&self, call: &Call, key: &str) -> Result<Pass<'_>, Problem> {
        self.enter_scope(call, Some(key))
    }

    /// Waits for all writes on this appliance in this process, then holds the
    /// gate for a device-wide operation.
    ///
    /// # Errors
    /// `cancelled` or `deadline` from the call, with nothing held.
    pub fn enter_exclusive(&self, call: &Call) -> Result<Pass<'_>, Problem> {
        self.enter_scope(call, None)
    }

    fn enter_scope(&self, call: &Call, key: Option<&str>) -> Result<Pass<'_>, Problem> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            call.check().map_err(|p| p.operation("execution.gate"))?;
            let free = match key {
                Some(key) => {
                    !held.exclusive && held.running < self.limit && !held.keys.contains(key)
                }
                None => held.running == 0,
            };
            if free {
                held.running += 1;
                if let Some(key) = key {
                    held.keys.insert(key.to_owned());
                } else {
                    held.exclusive = true;
                }
                return Ok(Pass {
                    gate: self,
                    key: key.map(str::to_owned),
                });
            }
            if !clock::can_wait() {
                return Err(clock::no_wait().operation("execution.gate"));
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
    key: Option<String>,
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        let mut held = self
            .gate
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.running = held.running.saturating_sub(1);
        if let Some(key) = &self.key {
            held.keys.remove(key);
        } else {
            held.exclusive = false;
        }
        let idle = held.running == 0;
        drop(held);
        self.gate.freed.notify_all();
        if idle && let Some(work) = self.gate.idle.get() {
            work();
        }
    }
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;
    use bigip_call::Class;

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
    #[test]
    fn a_device_wide_write_waits_for_keys_and_blocks_new_writes() {
        let gate = Gate::new(4);
        let active = gate.enter(&Call::new(), "/P/web").unwrap();
        assert_eq!(
            gate.enter_exclusive(&Call::within(Duration::from_millis(5)))
                .unwrap_err()
                .class,
            Class::Deadline
        );
        drop(active);
        let exclusive = gate.enter_exclusive(&Call::new()).unwrap();
        assert_eq!(
            gate.enter(&Call::within(Duration::from_millis(5)), "/P/api")
                .unwrap_err()
                .class,
            Class::Deadline
        );
        drop(exclusive);
        assert!(gate.enter(&Call::new(), "/P/api").is_ok());
    }

    #[test]
    fn idle_work_runs_after_each_last_unit() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let gate = Gate::default();
        let ran = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&ran);
        let call = Call::new();
        let (one, two) = (
            gate.enter(&call, "a").unwrap(),
            gate.enter(&call, "b").unwrap(),
        );
        gate.when_idle(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        drop(one);
        assert_eq!(ran.load(Ordering::SeqCst), 0);
        drop(two);
        assert_eq!(ran.load(Ordering::SeqCst), 1);
        drop(gate.enter_exclusive(&call).unwrap());
        assert_eq!(ran.load(Ordering::SeqCst), 2);
    }
}

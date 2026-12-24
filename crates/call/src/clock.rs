// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The wall clock of the journal and the request IDs.
//!
//! A host without a clock in `std`, such as a browser, gives one with
//! [`set_source`]. Without a source there, the time is 0.

use std::sync::OnceLock;
use std::time::Duration;
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use std::time::Instant;

static SOURCE: OnceLock<fn() -> Duration> = OnceLock::new();

/// Gives the clock of the host: the time since the Unix epoch. The first
/// source stays. Returns false if a source was already set.
pub fn set_source(source: fn() -> Duration) -> bool {
    SOURCE.set(source).is_ok()
}

/// The time since the Unix epoch.
#[must_use]
pub fn since_epoch() -> Duration {
    if let Some(source) = SOURCE.get() {
        return source();
    }
    system()
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn system() -> Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn system() -> Duration {
    Duration::ZERO
}

/// A number for this process in request IDs. The browser has no process ID.
#[must_use]
pub fn process() -> u32 {
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    {
        std::process::id()
    }
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    {
        0
    }
}

/// A time on the steady clock. The browser has only the wall clock, and
/// [`Instant`] stops the program there.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub type Steady = Instant;
/// A time on the steady clock. The browser has only the wall clock, and
/// [`Instant`](std::time::Instant) stops the program there.
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub type Steady = Duration;

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn steady() -> Steady {
    Instant::now()
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn steady() -> Steady {
    since_epoch()
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn between(from: Steady, to: Steady) -> Duration {
    to.saturating_duration_since(from)
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn between(from: Steady, to: Steady) -> Duration {
    to.saturating_sub(from)
}

/// One moment on the steady clock and on the wall clock. The steady clock can
/// stop while the host sleeps, and the wall clock can go back, so an age needs
/// both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// The steady clock.
    pub steady: Steady,
    /// The time since the Unix epoch.
    pub wall: Duration,
}

impl Moment {
    /// This moment.
    #[must_use]
    pub fn now() -> Self {
        Self {
            steady: steady(),
            wall: since_epoch(),
        }
    }

    /// How long ago this was: the longer time of the two clocks. `None` if the
    /// wall clock went back since, because the age is then not known.
    #[must_use]
    pub fn age_at(self, now: Self) -> Option<Duration> {
        let steady = between(self.steady, now.steady);
        Some(now.wall.checked_sub(self.wall)?.max(steady))
    }

    /// The earlier time on each clock.
    #[must_use]
    pub fn earlier(self, other: Self) -> Self {
        Self {
            steady: self.steady.min(other.steady),
            wall: self.wall.min(other.wall),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_after_the_year_2019() {
        assert!(since_epoch() > Duration::from_hours(438_288));
    }

    #[test]
    fn an_age_uses_both_clocks() {
        let seconds = Duration::from_secs;
        let start = Moment {
            steady: Instant::now(),
            wall: seconds(100),
        };
        let after = |steady, wall| Moment {
            steady: start.steady + seconds(steady),
            wall: seconds(wall),
        };
        assert_eq!(start.age_at(after(5, 105)), Some(seconds(5)));
        assert_eq!(start.age_at(after(5, 3700)), Some(seconds(3600)), "a sleep");
        assert_eq!(start.age_at(after(5, 99)), None, "the wall clock went back");
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The clocks and the wait of the library, on each host.
//!
//! A host without a clock in `std`, such as a browser, gives one with
//! [`set_source`]. Without a source there, the time is 0.

use std::ops::Add;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{Class, Problem};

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
#[expect(clippy::disallowed_methods, reason = "this host has the clock")]
fn system() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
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

/// The time now, for a record that a person or the journal reads.
#[must_use]
pub fn wall_time() -> SystemTime {
    UNIX_EPOCH + since_epoch()
}

/// A time on the steady clock. The browser has only the wall clock, because
/// [`std::time::Instant`] stops the program there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Instant(steady::Time);

impl Instant {
    /// This time.
    #[must_use]
    pub fn now() -> Self {
        Self(steady::now())
    }

    /// The time from an earlier time to this one. It is zero for a later time.
    #[must_use]
    pub fn saturating_duration_since(self, earlier: Self) -> Duration {
        steady::between(earlier.0, self.0)
    }

    /// The time since this time.
    #[must_use]
    pub fn elapsed(self) -> Duration {
        Self::now().saturating_duration_since(self)
    }

    /// A later time, or `None` if the clock cannot hold it.
    #[must_use]
    pub fn checked_add(self, time: Duration) -> Option<Self> {
        self.0.checked_add(time).map(Self)
    }

    /// An earlier time, or `None` if the clock cannot hold it.
    #[must_use]
    pub fn checked_sub(self, time: Duration) -> Option<Self> {
        self.0.checked_sub(time).map(Self)
    }
}

impl Add<Duration> for Instant {
    type Output = Self;

    fn add(self, time: Duration) -> Self {
        Self(self.0 + time)
    }
}

/// Whether this host can wait. A browser runs the library on the thread of the
/// page, which cannot sleep.
#[must_use]
pub const fn can_wait() -> bool {
    !cfg!(all(target_family = "wasm", target_os = "unknown"))
}

/// The problem of a wait on a host that cannot wait.
#[must_use]
pub fn no_wait() -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.call.no-wait",
        "the call has to wait, and a browser cannot: call again later",
    )
}

/// Waits. A cancellation does not end this wait, so use [`crate::Call::sleep`]
/// if the program can cancel it.
///
/// # Errors
/// `unsupported`, `bigip.call.no-wait`, in a browser.
pub fn sleep(time: Duration) -> Result<(), Problem> {
    if time.is_zero() {
        return Ok(());
    }
    if !can_wait() {
        return Err(no_wait());
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "only a host with threads gets here"
    )]
    std::thread::sleep(time);
    Ok(())
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
mod steady {
    use std::time::Duration;

    pub(super) type Time = std::time::Instant;

    #[expect(clippy::disallowed_methods, reason = "this host has the clock")]
    pub(super) fn now() -> Time {
        Time::now()
    }

    pub(super) fn between(from: Time, to: Time) -> Duration {
        to.saturating_duration_since(from)
    }
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
mod steady {
    use std::time::Duration;

    pub(super) type Time = Duration;

    pub(super) fn now() -> Time {
        super::since_epoch()
    }

    pub(super) fn between(from: Time, to: Time) -> Duration {
        to.saturating_sub(from)
    }
}

/// One moment on the steady clock and on the wall clock. The steady clock can
/// stop while the host sleeps, and the wall clock can go back, so an age needs
/// both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// The steady clock.
    pub steady: Instant,
    /// The time since the Unix epoch.
    pub wall: Duration,
}

impl Moment {
    /// This moment.
    #[must_use]
    pub fn now() -> Self {
        Self {
            steady: Instant::now(),
            wall: since_epoch(),
        }
    }

    /// How long ago this was: the longer time of the two clocks. `None` if the
    /// wall clock went back since, because the age is then not known.
    #[must_use]
    pub fn age_at(self, now: Self) -> Option<Duration> {
        let steady = now.steady.saturating_duration_since(self.steady);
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

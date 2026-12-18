// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The wall clock of the journal and the request IDs.
//!
//! A host without a clock in `std`, such as a browser, gives one with
//! [`set_source`]. Without a source there, the time is 0.

use std::sync::OnceLock;
use std::time::Duration;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_is_after_the_year_2019() {
        assert!(since_epoch() > Duration::from_hours(438_288));
    }
}

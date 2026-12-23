// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A preview that only a missing capability record can stop.

use bigip_control::Preview;

/// Checks that a lab record is all that the change can need. A private
/// catalogue can have the record, and then nothing blocks the change.
pub fn check(preview: &Preview) {
    assert_eq!(preview.requirements, []);
    let codes = preview.blockers.iter().map(|problem| &*problem.code);
    assert!(
        codes.clone().all(|code| code == "bigip.qualify.capability"),
        "{:?}",
        preview.blockers
    );
}

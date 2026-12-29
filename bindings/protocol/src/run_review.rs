// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The JSON form of what the device shows for a run in doubt.

use bigip_adaptor::port::key_json;
use bigip_control::blocking::{RunClosure, RunReview};
use serde_json::{Value, json};

/// The objects that the change can have made, and the input of the close.
#[must_use]
pub fn report(review: &RunReview) -> Value {
    let present: Value = review
        .present
        .iter()
        .map(|one| json!({"object": key_json(&one.key), "generation": one.generation}))
        .collect();
    json!({
        "run": review.run,
        "target": key_json(&review.target),
        "present": present,
        "close_after": review.close_after,
        "digest": review.digest,
    })
}

/// Who ended the run, why and when.
#[must_use]
pub fn closure(closed: &RunClosure) -> Value {
    json!({
        "actor": closed.actor,
        "reason": closed.reason,
        "at": closed.at,
        "digest": closed.digest,
    })
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The portable result of a status report of a workload.

use bigip_adaptor::port::key_json;
use bigip_control::status::{NoStatus, ObjectStatus};
use serde_json::{Value, json};

/// Each object with its state and the words of the device. `no_status` tells
/// why a state is `unknown`, and is null for another state.
#[must_use]
pub fn report(objects: &[ObjectStatus]) -> Value {
    objects
        .iter()
        .map(|status| {
            json!({
                "object": key_json(&status.object),
                "state": status.state.as_str(),
                "no_status": status.state.no_status().map(NoStatus::as_str),
                "availability": status.availability,
                "enabled": status.enabled,
                "reason": status.reason,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use bigip_control::ObjectRef;
    use bigip_control::status::State;

    use super::*;

    #[test]
    fn a_report_gives_the_state_and_the_reason_of_an_unknown_one() {
        let pool = ObjectRef::new("ltm/pool", "/P/web");
        let status = |object, state, availability: Option<&str>| ObjectStatus {
            object,
            state,
            availability: availability.map(Into::into),
            enabled: None,
            reason: None,
        };
        let report = report(&[
            status(pool.clone(), State::Available, Some("available")),
            status(
                pool.part("ltm/pool/members", "/P/n:80"),
                State::Unknown(NoStatus::NotReported),
                None,
            ),
        ]);
        assert_eq!(report[0]["state"], "available");
        assert_eq!(report[0]["no_status"], Value::Null);
        assert_eq!(report[1]["state"], "unknown");
        assert_eq!(report[1]["no_status"], "not-reported");
        assert_eq!(report[1]["availability"], Value::Null);
        assert_eq!(report[1]["object"]["parent"]["name"], "/P/web");
    }
}

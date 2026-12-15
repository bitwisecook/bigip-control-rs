// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_model::lifecycle::{
    Change, CheckedChange, Kind, ObjectId,
    ObjectMutation::{Create, Delete, Update},
    Observation,
};
use serde_json::json;

#[test]
fn checked_object_edits_pair_forward_and_inverse_operations() {
    let object = ObjectId {
        authority: "east".into(),
        partition: "Common".into(),
        kind: Kind::Virtual,
        name: "/Common/vs".into(),
    };
    let owner = "checkout";
    let before = json!({"pool": "/Common/blue"});
    let after = json!({"pool": "/Common/green"});
    let present = Observation::Present {
        revision: "1".into(),
        owner: Some(owner.into()),
        value: before.clone(),
        restorable: true,
    };
    let absent = Observation::VersionedAbsent {
        revision: "0".into(),
    };
    for (expected, change, forward, inverse) in [
        (&absent, Change::Ensure(&after), Create(&after), Delete),
        (
            &present,
            Change::Ensure(&after),
            Update(&after),
            Update(&before),
        ),
        (&present, Change::Delete, Delete, Create(&before)),
    ] {
        let checked = CheckedChange {
            object: &object,
            expected,
            owner,
            change,
        };
        let operations = checked.operations().unwrap();
        assert_eq!((operations.forward, operations.inverse), (forward, inverse));
    }
}

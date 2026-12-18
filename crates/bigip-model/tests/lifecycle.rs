// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_model::lifecycle::{
    Change, CheckedChange, ObjectId,
    ObjectMutation::{Create, Delete, Update},
    Observation,
};
use serde_json::json;

#[test]
fn checked_object_edits_pair_forward_and_inverse_operations() {
    let object = ObjectId::new("east", "ltm/virtual", "/Common/vs");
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

#[test]
fn a_key_is_the_authority_and_the_object() {
    let pool = ObjectId::new("east", "ltm pool", "/Payments/checkout");
    let text = serde_json::to_value(&pool).unwrap();
    assert_eq!(
        text,
        json!({"authority": "east", "kind": "ltm/pool", "name": "/Payments/checkout"})
    );
    assert_eq!(serde_json::from_value::<ObjectId>(text).unwrap(), pool);
    assert_eq!(pool.partition(), Some("Payments"));
    assert!(pool.is_qualified() && pool.is("ltm/pool"));
    let member = ObjectId {
        authority: "gtm".into(),
        object: bigip_model::object::ObjectRef::new("gtm server", "/Common/dc-east")
            .part("gtm server virtual-servers", "/Common/checkout"),
    };
    let text = serde_json::to_value(&member).unwrap();
    assert_eq!(
        text,
        json!({"authority": "gtm", "kind": "gtm/server/virtual-servers", "name": "/Common/checkout",
               "parent": {"kind": "gtm/server", "name": "/Common/dc-east"}})
    );
    assert_eq!(serde_json::from_value::<ObjectId>(text).unwrap(), member);
    // The partition is never a second field.
    let partition = json!({"authority": "east", "partition": "Common", "kind": "ltm/pool", "name": "/Common/p"});
    assert!(serde_json::from_value::<ObjectId>(partition).is_err());
    for unqualified in ["p", "/Common/", "/Common/../p", "/p"] {
        assert!(
            !ObjectId::new("east", "ltm/pool", unqualified).is_qualified(),
            "{unqualified}"
        );
    }
}

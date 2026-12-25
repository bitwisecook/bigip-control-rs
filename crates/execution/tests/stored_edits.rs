// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The stored form of each edit gives back the same edit, so a recovered
//! run plans as the program did.

use std::collections::{BTreeMap, BTreeSet};

use bigip_execution::{edit_json, json_edit};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Activation, Desired, Edit, FieldPath};

#[test]
fn each_edit_comes_back_from_its_stored_form() {
    let pool = ObjectRef::new("ltm/pool", "/P/p");
    let waf = ObjectRef::new("asm/policy", "/P/wp");
    let edits = [
        Edit::Set {
            key: pool.clone(),
            path: FieldPath::new(["description"]),
            value: Value::Text("x".into()),
        },
        Edit::Clear {
            key: pool.clone(),
            path: FieldPath::new(["description"]),
        },
        Edit::Pending {
            key: pool.clone(),
            path: FieldPath::new(["description"]),
            source: "ipam".into(),
        },
        Edit::Add {
            key: pool.clone(),
            fields: BTreeMap::new(),
        },
        Edit::RequireLink {
            key: ObjectRef::new("ltm/virtual", "/P/v"),
            field: "policies".into(),
            name: "/P/lp".into(),
        },
        Edit::Ensure {
            key: ObjectRef::new("gtm/server", "/P/edge").part("gtm/server/virtual-servers", "/P/a"),
            fields: BTreeMap::from([("destination".into(), "192.0.2.1:443".into())]),
        },
        Edit::Delete { key: pool.clone() },
        Edit::Converge {
            key: pool,
            desired: BTreeMap::from([("description".into(), Desired::Null)]),
            managed: BTreeSet::from(["description".into()]),
        },
        Edit::Activation {
            key: waf.clone(),
            mode: Activation::InPlace,
        },
        Edit::Activation {
            key: waf.clone(),
            mode: Activation::Copy,
        },
        Edit::AsNamed { key: waf.clone() },
        Edit::UseCopy {
            key: waf.clone(),
            copy: ObjectRef::new("asm/policy", "/P/copy"),
        },
        Edit::SwitchBack {
            copy: ObjectRef::new("asm/policy", "/P/copy"),
            key: waf,
        },
    ];
    for edit in edits {
        assert_eq!(json_edit(&edit_json(&edit)), Some(edit));
    }
}

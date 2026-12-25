// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! REST gives a time in UTC. tmsh gives the local time of the device without a
//! zone, which is no point in time, so the field keeps the text.

use bigip_adaptor::{
    Read, ReadPlan, assemble, codec::rest::native, codec::tmsh::read_text, schema,
};
use bigip_object::{FieldState, Form, Kind, ObjectRef, Observation, Value};
use bigip_planner::{Change, Edit, FieldPath, plan};
use serde_json::json;

/// The times that a person sets.
const WRITTEN: [&str; 4] = [
    "first-occurrence",
    "first-time",
    "last-occurrence",
    "last-updated",
];

#[test]
fn a_time_is_a_point_in_time_only_with_its_zone() {
    let mut checked = 0;
    for known in schema().kinds() {
        for field in known.fields.iter().filter(|f| f.form == Form::Time) {
            checked += 1;
            let kind = &known.kind;
            let what = format!("{kind} {}", field.name);
            assert_ne!(field.device, WRITTEN.contains(&&*field.name), "{what}");
            let read = Read::kind(&kind.path());
            let key = ObjectRef::new(kind.clone(), "/P/one");
            let state = |batch| {
                let view = assemble("east", batch, &read).unwrap();
                view.observation(&key).unwrap().field(&field.name)
            };

            let reply = json!({"fullPath": "/P/one", &*field.rest: "2026-12-24T21:42:12Z"});
            let mut batch = read_text("", "/", &ReadPlan::default(), "rest");
            batch.inputs.push(native(kind, &reply).unwrap());
            assert_eq!(
                state(batch).value(),
                Some(&Value::Integer(1_798_148_532)),
                "{what}"
            );

            let plan = ReadPlan {
                kinds: [kind.clone()].into(),
                ..ReadPlan::default()
            };
            let text = format!(
                "{kind} /P/one {{\n    {} 2026-12-24:13:42:12\n}}\n",
                field.tmsh
            );
            let state = state(read_text(&text, "/", &plan, "tmsh"));
            assert_eq!(
                state,
                FieldState::Opaque("2026-12-24:13:42:12".into()),
                "{what}"
            );
        }
    }
    assert!(checked > 50, "{checked}");
}

/// REST gives `epoch` for a time that is not set, and leaves out another one.
#[test]
fn a_time_that_is_not_set_is_no_value() {
    let kind = "sys/icall/handler/periodic";
    let key = ObjectRef::new(kind, "/P/one");
    let seen = |first: Option<&str>| {
        let mut reply = json!({"fullPath": "/P/one", "interval": 60});
        if let Some(first) = first {
            reply["firstOccurrence"] = json!(first);
        }
        let mut batch = read_text("", "/", &ReadPlan::default(), "rest");
        batch.inputs.push(native(&Kind::new(kind), &reply).unwrap());
        let view = assemble("east", batch, &Read::kind(kind)).unwrap();
        view.observation(&key).unwrap().clone()
    };
    let path = || FieldPath::new(["first-occurrence"]);
    let planned = |before: &Observation, edit: Edit| {
        let baselines = [(key.clone(), before.clone())].into();
        let plan = plan(&baselines, &[edit]);
        assert_eq!(plan.blockers, []);
        plan.operations
    };
    let not_set = [Some("epoch"), Some("0"), None].map(seen);
    for before in &not_set {
        assert_eq!(before.field("first-occurrence"), FieldState::Unset);
        assert_eq!(before.field("last-occurrence"), FieldState::Unset);
        let clear = Edit::Clear {
            key: key.clone(),
            path: path(),
        };
        assert_eq!(planned(before, clear), [], "it has no value already");

        // The revert of a first time clears it.
        let set = Edit::Set {
            key: key.clone(),
            path: path(),
            value: Value::Integer(1_798_148_532),
        };
        let [operation] = &planned(before, set)[..] else {
            panic!("one operation")
        };
        assert_eq!(operation.inverse, Change::Clear);
    }
}

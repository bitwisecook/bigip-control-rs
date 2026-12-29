// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use serde_json::json;

use super::*;

fn device_of(common: &Json, credentials: &Json) -> Objects {
    let mut document = json!({"class": "Device", "schemaVersion": "1.47.0", "Common": common});
    document["Common"]["class"] = "Tenant".into();
    document["Credentials"] = credentials.clone();
    Schema::onboarding().objects(&document)
}

fn find<'a>(objects: &'a Objects, path: &str) -> &'a Object {
    let mut own = objects.objects.iter();
    own.find(|object| object.path == path).unwrap()
}

fn text(value: &Value) -> String {
    serde_json::to_string(value).unwrap()
}

#[test]
fn a_link_leads_to_its_object_and_the_object_has_its_users() {
    let read = device_of(
        &json!({
            "internal": {"class": "VLAN", "interfaces": [{"name": 1.1, "tagged": "true"}], "tag": "4094"},
            "self": {"class": "SelfIp", "address": "192.0.2.1/24", "vlan": "internal"},
            "lost": {"class": "SelfIp", "address": "192.0.2.2/24"},
        }),
        &json!([]),
    );
    let own = find(&read, "/Common/self");
    assert_eq!(own.class.as_deref(), Some("SelfIp"));
    assert_eq!(own.parent.as_deref(), Some("/Common"));
    assert_eq!(
        text(own.values.get("vlan").unwrap()),
        r#"{"is":"link","name":"internal","to":{"is":"object","path":"/Common/internal"}}"#
    );
    assert_eq!(
        text(own.values.get("trafficGroup").unwrap()),
        r#"{"is":"link","name":"traffic-group-local-only","to":{"is":"device","path":"/Common/traffic-group-local-only","kinds":["cm/traffic-group"]}}"#
    );
    assert_eq!(own.given, ["address", "class", "vlan"]);
    let vlan = find(&read, "/Common/internal");
    assert_eq!(vlan.used_by[0].object, "/Common/self");
    assert_eq!(vlan.used_by[0].path, "/Common/self/vlan");
    assert_eq!(vlan.values.get("tag"), Some(&Value::Number(4094.into())));
    let port = find(&read, "/Common/internal/interfaces/0");
    // The number is the name of an interface, which is in no partition.
    assert_eq!(
        text(port.values.get("name").unwrap()),
        r#"{"is":"link","name":"1.1","to":{"is":"device","path":"1.1","kinds":["net/interface"]}}"#
    );
    assert_eq!(port.values.get("tagged"), Some(&Value::Flag(true)));
    let lost = find(&read, "/Common/lost").values.get("vlan").unwrap();
    assert_eq!(
        text(lost),
        r#"{"is":"error","error":"missing","text":"/Common/lost: vlan is missing"}"#
    );
}

#[test]
fn a_pointer_gives_the_value_at_its_place() {
    let read = device_of(
        &json!({
            "a": {"class": "VLAN", "tag": "/Credentials/0/tag", "interfaces": []},
            "b": {"class": "VLAN", "tag": "/Credentials/1/tag", "interfaces": []},
            "db": {"class": "DbVariables", "ui.advisory.text": "/Common/none"},
        }),
        &json!([{"tag": "7"}]),
    );
    let tag = |path| find(&read, path).values.get("tag").unwrap().clone();
    assert_eq!(tag("/Common/a"), Value::Number(7.into()));
    assert!(text(&tag("/Common/b")).contains("no_object"));
    let variable = &find(&read, "/Common/db").others.0[0].1;
    assert_eq!(*variable, Value::Text("/Common/none".into()));
}

#[test]
fn a_class_or_a_word_without_types_gives_an_object_without_a_class() {
    let read = device_of(
        &json!({
            "later": {"class": "Later", "size": 5},
            "license": {"class": "License", "licenseType": "later"},
        }),
        &json!([]),
    );
    let later = find(&read, "/Common/later");
    assert_eq!((later.class.as_ref(), later.unknown.len()), (None, 2));
    assert_eq!(find(&read, "/Common/license").class, None);
    assert_eq!(find(&read, "/Common").others.0.len(), 2);
}

#[test]
fn no_error_shows_a_value_and_a_secret_has_its_mark() {
    let read = device_of(
        &json!({
            "hush-name": {"class": "SnmpCommunity", "name": "hush-real", "ipv6": "hush-flag"},
            "admin": {"class": "User", "userType": "regular", "password": "hush-password"},
            "wrong": {"class": "VLAN", "tag": "hush-tag", "interfaces": []},
        }),
        &json!([]),
    );
    let community = find(&read, "/Common/hush-name");
    assert_eq!(community.shown.as_deref(), Some("/Common/*"));
    for (object, name) in [(community, "ipv6"), (find(&read, "/Common/wrong"), "tag")] {
        let value = object.values.get(name).unwrap();
        assert!(matches!(
            value,
            Value::Formed(Form::Error {
                error: Problem::Type,
                ..
            })
        ));
        assert!(!text(value).contains("hush"), "{value:?}");
    }
    let password = find(&read, "/Common/admin").values.get("password");
    assert!(matches!(password, Some(Value::Formed(Form::Secret { .. }))));
}

#[test]
fn a_time_has_its_seconds() {
    assert_eq!(seconds("2026-12-24T18:30:00Z"), Some((1_798_137_000, 0)));
    assert_eq!(
        seconds("2026-12-24T19:30:00.25+01:00"),
        Some((1_798_137_000, 250_000_000))
    );
    assert_eq!(seconds("1970-01-01T00:00:00Z"), Some((0, 0)));
    assert_eq!(seconds("2000-02-29T00:00:00Z"), Some((951_782_400, 0)));
    for wrong in [
        "2026-02-29T00:00:00Z",
        "2026-12-24",
        "2026-12-24T18:30:00",
        "",
        "é026-12-24T18:30:00Z",
    ] {
        assert_eq!(seconds(wrong), None, "{wrong}");
    }
}

#[cfg(feature = "document-types")]
#[test]
fn a_default_is_a_value_of_the_type() {
    let service = json!({"class": "Service_HTTP", "virtualAddresses": ["192.0.2.1"]});
    let schema = Schema::as3();
    let root = schema.root_of("Service_HTTP").unwrap();
    let read = schema.objects_as(&root, &service);
    let own = find(&read, "");
    assert_eq!(
        own.values.get("virtualPort"),
        Some(&Value::Number(80.into()))
    );
    let methods = text(own.values.get("persistenceMethods").unwrap());
    assert!(methods.contains("cookie"), "{methods}");
    assert_eq!(own.given, ["class", "virtualAddresses"]);
}

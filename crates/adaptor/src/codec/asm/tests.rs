// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use serde_json::json;

use super::*;

#[test]
fn a_part_is_named_by_its_key_fields() {
    let url = Kind::new("asm/policy/url");
    let item = json!({"id": "x1", "name": "/login", "protocol": "https"});
    assert_eq!(part_name(&url, &item).as_deref(), Some("https:/login"));
    // The name splits at the first colon only: a URL may have more.
    let values = key_values(&url, "http:/a:b");
    assert_eq!(values[0].1, "http");
    assert_eq!(values[1].1, "/a:b");
    let set = Kind::new("asm/policy/signature-set");
    let item = json!({"signatureSetReference": {"link": "https://localhost/x", "name": "Generic"}});
    assert_eq!(part_name(&set, &item).as_deref(), Some("Generic"));
}

#[test]
fn a_placeholder_keeps_any_name_and_reads_back() {
    let policy = ObjectRef::new("asm/policy", "/P/wp");
    let url = policy.clone().part("asm/policy/url", "http:/a b}%");
    let path = part_path(&policy, &url).unwrap();
    assert_eq!(path, "{policy}/urls/{part:urls:http%3A%2Fa%20b%7D%25}");
    let inner = path
        .split("{part:urls:")
        .nth(1)
        .unwrap()
        .trim_end_matches('}');
    assert_eq!(decode(inner), "http:/a b}%");
    // A `%` before a character of more than one byte stays as it is. The
    // hand decoder before the library panicked on it.
    assert_eq!(decode("a%\u{e9}%20b"), "a%\u{e9} b");
}

#[test]
fn the_parts_of_a_policy_come_from_the_catalogue() {
    let parts = parts_fields(&Kind::new("asm/policy"));
    let urls = parts.iter().find(|p| &*p.field == "urls").unwrap();
    assert_eq!(urls.segment, "urls");
    assert_eq!(&*urls.rest, "url");
    assert!(parts.iter().any(|p| p.segment == "signature-sets"));
}

#[test]
fn a_policy_document_gives_the_fields_and_parts_that_it_has() {
    let text = json!({"policy": {
        "name": "wp", "fullPath": "/P/wp", "enforcementMode": "blocking",
        "template": {"name": "POLICY_TEMPLATE_FUNDAMENTAL"},
        "urls": [{"name": "/a", "protocol": "http", "isAllowed": false}],
        "signature-sets": [{"name": "Generic", "block": false}]
    }})
    .to_string();
    let view = document_view("east-a", &text, true).unwrap();
    let policy = view
        .observation(&ObjectRef::new("asm/policy", "/P/wp"))
        .expect("the policy");
    assert_eq!(
        policy.field("enforcement-mode").value(),
        Some(&bigip_object::Value::Text("blocking".into()))
    );
    // A minimal document does not say that a field is unset.
    assert!(policy.field("description").value().is_none());
    assert!(!matches!(
        policy.field("description"),
        bigip_object::FieldState::Unset
    ));
    let names: Vec<&str> = policy.parts.keys().map(AsRef::as_ref).collect();
    assert_eq!(names, ["signature-sets/Generic", "urls/http:/a"]);
    // A minimal document lists only the parts that differ from the template.
    assert!(matches!(
        policy.field("urls"),
        bigip_object::FieldState::Unread(_)
    ));
    let full = document_view("east-a", &text, false).unwrap();
    let full = full
        .observation(&ObjectRef::new("asm/policy", "/P/wp"))
        .unwrap();
    assert!(full.field("urls").value().is_some());
    // The document leaves out a flag that the live policy gives.
    let url = &full.parts["urls/http:/a"];
    assert!(matches!(
        url.field("is-referrer"),
        bigip_object::FieldState::Unread(_)
    ));
}

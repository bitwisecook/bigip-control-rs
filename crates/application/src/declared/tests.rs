// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::*;
use serde_json::json;

fn declaration(resources: &Value) -> Result<Declaration, String> {
    let request = json!({"name": "shop", "partition": "Store", "resources": resources});
    serde_json::from_value(request).map_err(|error| error.to_string())
}

fn pool(name: &str, description: &str) -> Value {
    json!({"kind": "tm:ltm:pool", "properties": {"name": name, "description": description}})
}

#[test]
fn an_application_path_has_a_partition_and_a_name() {
    let path: ApplicationPath = "/Store/shop.v1".parse().unwrap();
    assert_eq!((path.partition(), path.name()), ("Store", "shop.v1"));
    assert_eq!(path.to_string(), "/Store/shop.v1");
    for text in [
        "shop",
        "/shop",
        "Store/shop",
        "/Store/",
        "//shop",
        "/Store/folder/shop",
        "/Store/..",
        "/Store/~shop",
        "/Store/my shop",
    ] {
        assert_eq!(
            text.parse::<ApplicationPath>(),
            Err(DeclarationError::Path { path: text.into() })
        );
    }
}

#[test]
fn a_declaration_has_the_form_of_the_request() {
    let request = json!({
        "name": "shop", "partition": "Store", "futureField": {"a": 1},
        "resources": [pool("web", "one"), pool("api", "two")],
    });
    let declared: Declaration = serde_json::from_value(request.clone()).unwrap();
    assert_eq!(declared.application().to_string(), "/Store/shop");
    assert_eq!(declared.settings()["futureField"], json!({"a": 1}));
    assert_eq!(declared.resources()[1].name(), "api");
    assert_eq!(serde_json::to_value(&declared).unwrap(), request);
}

#[test]
fn a_declaration_refuses_what_the_device_would_lose() {
    let same_partition = json!([
        {"kind": "tm:ltm:pool", "properties": {"name": "web", "partition": "Store"}},
    ]);
    assert!(declaration(&same_partition).is_ok());
    let cases = [
        (
            json!([pool("web", "one"), pool("web", "two")]),
            "tm:ltm:pool web is in the declaration twice",
        ),
        (
            json!([pool("/Store/web", "")]),
            "needs a name in its properties",
        ),
        (
            json!([{"kind": "tm:ltm:pool", "properties": {}}]),
            "needs a name in its properties, or a path below the application, not null",
        ),
        (
            json!([{"kind": "tm:ltm:pool", "name": "other", "properties": {"name": "web"}}]),
            "name is not a setting",
        ),
        (
            json!([{"kind": "tm:ltm:pool", "properties": {"name": "web", "partition": "Common"}}]),
            "has the partition \"Common\"",
        ),
        (
            json!([{"kind": "tm:ltm:pool", "properties": {"name": "web", "generation": 1}}]),
            "has the read-only property generation",
        ),
        (
            json!([{"kind": "tm:ltm:pool", "properties": {"name": "web", "membersReference": {}}}]),
            "has the read-only property membersReference",
        ),
        (
            json!([{"kind": "ltm:pool", "properties": {"name": "web"}}]),
            "is not a resource kind",
        ),
        (
            json!([{"kind": "tm:ltm:pool", "properties": []}]),
            "the properties of tm:ltm:pool are not an object",
        ),
        (
            json!([{"kind": "tm:ltm:pool:poolstate", "properties": {"name": "web"}}]),
            "use tm:ltm:pool",
        ),
    ];
    for (resources, message) in cases {
        let error = declaration(&resources).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    let probe = |password: Value| {
        let properties = json!({"name": "web", "username": "probe", "password": password});
        declaration(&json!([{"kind": "tm:ltm:monitor:http", "properties": properties}]))
    };
    assert!(probe(json!({"secret": "checkout-probe"})).is_ok());
    let error = probe(json!("sentinel hunter2")).unwrap_err();
    assert!(
        error.starts_with("tm:ltm:monitor:http web: /password contains a secret value"),
        "{error}"
    );
    assert!(!error.contains("hunter2"));
    let error = serde_json::from_value::<Declaration>(json!({"name": "shop", "resources": []}));
    assert!(error.unwrap_err().to_string().contains("partition"));
}

#[test]
fn a_setting_cannot_replace_a_field() {
    let declared = declaration(&json!([pool("web", "")])).unwrap();
    let settings = Map::from_iter([("partition".into(), json!("Common"))]);
    assert_eq!(
        declared.with_settings(settings),
        Err(DeclarationError::Setting {
            field: "partition".into()
        })
    );
}

#[test]
fn a_declaration_error_has_its_fields_for_a_program() {
    let kind = || "tm:ltm:pool".to_owned();
    let name = || "web".to_owned();
    let secret = Resource::new(
        "tm:ltm:monitor:http",
        json!({"name": "web", "password": "sentinel hunter2"}),
    )
    .unwrap_err();
    let secret = serde_json::to_value(secret).unwrap();
    assert_eq!(secret["reason"], "secret");
    let fault = secret["fault"].as_str().unwrap();
    assert!(fault.starts_with("/password") && !fault.contains("hunter2"));
    let declarations = [
        (
            DeclarationError::Path { path: name() },
            json!({"reason": "path", "path": "web"}),
        ),
        (
            DeclarationError::Kind { kind: name() },
            json!({"reason": "kind", "kind": "web"}),
        ),
        (
            DeclarationError::ResponseKind {
                kind: name(),
                declared: kind(),
            },
            json!({"reason": "response_kind", "kind": "web", "declared": "tm:ltm:pool"}),
        ),
        (
            DeclarationError::Properties { kind: kind() },
            json!({"reason": "properties", "kind": "tm:ltm:pool"}),
        ),
        (
            DeclarationError::Name {
                kind: kind(),
                name: name(),
            },
            json!({"reason": "name", "kind": "tm:ltm:pool", "name": "web"}),
        ),
        (
            DeclarationError::Partition {
                kind: kind(),
                name: name(),
                partition: "Common".into(),
            },
            json!({
                "reason": "partition", "kind": "tm:ltm:pool", "name": "web", "partition": "Common",
            }),
        ),
        (
            DeclarationError::ReadOnly {
                kind: kind(),
                name: name(),
                property: "generation".into(),
            },
            json!({
                "reason": "read_only", "kind": "tm:ltm:pool", "name": "web",
                "property": "generation",
            }),
        ),
        (
            DeclarationError::Duplicate {
                resource: Member {
                    kind: kind(),
                    name: name(),
                },
            },
            json!({"reason": "duplicate", "kind": "tm:ltm:pool", "name": "web"}),
        ),
        (
            DeclarationError::Setting { field: name() },
            json!({"reason": "setting", "field": "web"}),
        ),
    ];
    for (error, expected) in declarations {
        assert_eq!(serde_json::to_value(error).unwrap(), expected);
    }
}

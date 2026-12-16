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
fn a_plan_shows_each_resource_and_can_go_back() {
    let before = declaration(&json!([
        pool("web", "one"),
        pool("api", "two"),
        pool("old", "")
    ]));
    let after = declaration(&json!([
        pool("api", "two"),
        pool("web", "changed"),
        pool("new", "")
    ]));
    let (before, after) = (before.unwrap(), after.unwrap());
    let plan = Plan::new(Some(before.clone()), Some(after.clone())).unwrap();
    assert_eq!(plan.action(), Action::Replace);
    let changes: Vec<_> = plan
        .changes()
        .iter()
        .map(|change| (change.resource.name.as_str(), change.action))
        .collect();
    assert_eq!(
        changes,
        [
            ("api", ResourceAction::Keep),
            ("web", ResourceAction::Update),
            ("new", ResourceAction::Add),
            ("old", ResourceAction::Remove),
        ]
    );
    assert_eq!(plan.changes()[1].properties, ["description"]);
    let back = plan.inverse().unwrap();
    assert_eq!(
        (back.previous(), back.desired()),
        (Some(&after), Some(&before))
    );
    assert_eq!(back, Plan::new(Some(after), Some(before)).unwrap());
    assert_eq!(back.inverse().unwrap(), plan);
}

#[test]
fn a_plan_creates_deletes_or_does_nothing() {
    let shop = declaration(&json!([pool("web", "one"), pool("api", "")])).unwrap();
    let reordered = declaration(&json!([pool("api", ""), pool("web", "one")])).unwrap();
    let create = Plan::new(None, Some(shop.clone())).unwrap();
    assert_eq!(create.action(), Action::Create);
    assert_eq!(create.inverse().unwrap().action(), Action::Delete);
    assert_eq!(create.inverse().unwrap().inverse().unwrap(), create);
    let unchanged = Plan::new(Some(shop.clone()), Some(reordered)).unwrap();
    assert_eq!(unchanged.action(), Action::Unchanged);
    let json = serde_json::to_value(&create).unwrap();
    assert_eq!(json["application"], "/Store/shop");
    assert_eq!(json["action"], "create");
    assert_eq!(
        json["changes"][0],
        json!({"kind": "tm:ltm:pool", "name": "web", "action": "add", "properties": []})
    );
    assert_eq!(json["previous"], Value::Null);
    assert_eq!(json["desired"], json!(shop));
}

#[test]
fn a_plan_is_for_one_application_with_the_same_settings() {
    let shop = declaration(&json!([pool("web", "")])).unwrap();
    let other = Declaration::new(
        ApplicationPath::new("Store", "other").unwrap(),
        shop.resources().to_vec(),
    )
    .unwrap();
    assert_eq!(Plan::new(None, None), Err(PlanError::NoDeclaration));
    assert_eq!(
        Plan::new(Some(shop.clone()), Some(other.clone())),
        Err(PlanError::Applications {
            previous: shop.application().clone(),
            desired: other.application().clone(),
        })
    );
    let settings = Map::from_iter([("futureField".into(), json!(true))]);
    let changed = shop.clone().with_settings(settings).unwrap();
    assert_eq!(
        Plan::new(Some(shop.clone()), Some(changed)),
        Err(PlanError::Settings {
            application: shop.application().clone()
        })
    );
}

#[test]
fn a_plan_can_empty_an_application_but_not_create_an_empty_one() {
    let shop = declaration(&json!([pool("web", "")])).unwrap();
    let empty = declaration(&json!([])).unwrap();
    let plan = Plan::new(Some(shop), Some(empty.clone())).unwrap();
    assert_eq!(plan.action(), Action::Replace);
    assert_eq!(plan.changes()[0].action, ResourceAction::Remove);
    let refused = Err(PlanError::NoResources {
        application: empty.application().clone(),
    });
    assert_eq!(Plan::new(None, Some(empty.clone())), refused);
    let delete = Plan::new(Some(empty), None).unwrap();
    assert_eq!(delete.inverse(), refused);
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

#[test]
fn a_plan_error_has_its_fields_for_a_program() {
    let application = || "/Store/shop".parse().unwrap();
    let plans = [
        (
            PlanError::NoDeclaration,
            json!({"reason": "no_declaration"}),
        ),
        (
            PlanError::Applications {
                previous: application(),
                desired: application(),
            },
            json!({"reason": "applications", "previous": "/Store/shop", "desired": "/Store/shop"}),
        ),
        (
            PlanError::Settings {
                application: application(),
            },
            json!({"reason": "settings", "application": "/Store/shop"}),
        ),
        (
            PlanError::NoResources {
                application: application(),
            },
            json!({"reason": "no_resources", "application": "/Store/shop"}),
        ),
    ];
    for (error, expected) in plans {
        assert_eq!(serde_json::to_value(error).unwrap(), expected);
    }
}

fn observed(resources: &Value) -> ObservedApplication {
    let response = json!({"name": "/Store/shop", "partition": "Store", "resources": resources});
    ObservedApplication::from_response(&"/Store/shop".parse().unwrap(), &response).unwrap()
}

fn reported(kind: &str, path: &str, properties: Value) -> Value {
    let Value::Object(mut properties) = properties else {
        unreachable!("a test gives an object")
    };
    properties.insert("fullPath".into(), json!(path));
    let name = path.rsplit('/').next();
    properties.insert("name".into(), json!(name));
    json!({"kind": kind, "properties": properties})
}

#[test]
fn a_response_must_be_for_the_application() {
    let shop = "/Store/shop".parse().unwrap();
    let response = |name: &str, partition: &str| json!({"name": name, "partition": partition, "resources": []});
    let read = |value| ObservedApplication::from_response(&shop, &value);
    assert_eq!(
        read(response("/Store/shop", "Store"))
            .unwrap()
            .resources
            .len(),
        0
    );
    assert!(read(response("shop", "Store")).is_some());
    assert!(read(response("/Store/other", "Store")).is_none());
    assert!(read(response("shop", "Common")).is_none());
    assert!(read(json!([])).is_none());
    assert!(read(json!({"name": "shop", "partition": "Store"})).is_none());
    let without_path = json!([{"kind": "tm:ltm:pool", "properties": {"name": "web"}}]);
    assert!(
        read(json!({"name": "shop", "partition": "Store", "resources": without_path})).is_none()
    );
}

#[test]
fn a_comparison_completes_names_and_finds_lost_properties() {
    let declared = declaration(&json!([
        {"kind": "tm:ltm:virtual", "properties": {
            "name": "https", "destination": "192.0.2.10:443", "pool": "web",
            "profiles": ["client", "/Common/http"],
            "sourceAddressTranslation": {"type": "automap"},
        }},
        {"kind": "tm:ltm:pool", "properties": {
            "name": "web", "monitor": "/Common/http", "members": [{"name": "192.0.2.20:80"}],
            "descripton": "a wrong name", "loadBalancingMode": "ratio-member",
        }},
        {"kind": "tm:ltm:pool", "properties": {"name": "lost"}},
    ]))
    .unwrap();
    let found = observed(&json!([
        reported("tm:sys:folder", "/Store/shop", json!({})),
        reported(
            "tm:ltm:virtual",
            "/Store/shop/https",
            json!({
                "destination": "/Store/192.0.2.10:443", "pool": "/Store/shop/web",
                "profilesReference": {"items": [
                    {"name": "client", "fullPath": "/Store/shop/client"},
                    {"name": "http", "fullPath": "/Common/http"},
                    {"name": "tcp", "fullPath": "/Common/tcp"},
                ]},
                "sourceAddressTranslation": {"type": "automap", "other": "default"},
            })
        ),
        reported(
            "tm:ltm:pool",
            "/Store/shop/web",
            json!({
                "monitor": "/Common/http ", "loadBalancingMode": "round-robin",
                "membersReference": {"items": [
                    {"name": "192.0.2.20:80", "fullPath": "/Store/shop/192.0.2.20:80"},
                ]},
            })
        ),
        reported("tm:ltm:node", "/Store/shop/192.0.2.20", json!({})),
        reported("tm:ltm:pool", "/Common/elsewhere", json!({})),
    ]))
    .compare(&declared);
    let member = |kind: &str, name: &str| Member {
        kind: kind.into(),
        name: name.into(),
    };
    let unconfirmed = |kind, name, property: &str, doubt| Unconfirmed {
        resource: member(kind, name),
        property: property.into(),
        doubt,
    };
    assert_eq!(
        found,
        Comparison {
            missing: vec![member("tm:ltm:pool", "lost")],
            unexpected: vec![
                member("tm:ltm:node", "192.0.2.20"),
                member("tm:ltm:pool", "/Common/elsewhere"),
            ],
            unconfirmed: vec![
                unconfirmed("tm:ltm:virtual", "https", "profiles", Doubt::Additional),
                unconfirmed("tm:ltm:pool", "web", "descripton", Doubt::NotReported),
                unconfirmed("tm:ltm:pool", "web", "loadBalancingMode", Doubt::Different),
            ],
            incomplete: false,
        }
    );
    assert!(!found.is_confirmed());
}

#[test]
fn an_object_can_have_the_name_of_its_application() {
    let declared = declaration(&json!([pool("shop", "one")])).unwrap();
    let found = observed(&json!([reported(
        "tm:ltm:pool",
        "/Store/shop",
        json!({"description": "one"})
    )]));
    assert!(found.compare(&declared).is_confirmed());
}

#[test]
fn an_object_can_be_in_a_folder_of_the_application() {
    let policy = json!({
        "kind": "tm:ltm:policy",
        "properties": {"name": "Drafts/checkout", "requires": ["http"], "rules": [
            {"name": "web", "actions": [{"name": "0", "pool": "api"}]},
        ]},
    });
    let declared = declaration(&json!([policy])).unwrap();
    for name in ["Drafts/", "Drafts//checkout", "../checkout", "a/./b", "a~b"] {
        assert!(declaration(&json!([pool(name, "")])).is_err(), "{name}");
    }
    let folder = |path: &str| json!({"kind": "tm:sys:folder", "properties": {"fullPath": path}});
    let observed = ObservedApplication::from_response(
        declared.application(),
        &json!({"name": "shop", "partition": "Store", "resources": [
            folder("/"),
            folder("/Store/shop"),
            folder("/Store/shop/Drafts"),
            folder("/Store/shop/Draft"),
            {"kind": "tm:ltm:policy", "properties": {
                "fullPath": "/Store/shop/Drafts/checkout", "name": "checkout",
                "subPath": "shop/Drafts", "requires": ["http"],
                "rulesReference": {"items": [{"name": "web", "ordinal": 0, "actionsReference": {
                    "items": [{"name": "0", "pool": "/Store/shop/api"}]}}]}}},
        ]}),
    )
    .unwrap();
    let comparison = observed.compare(&declared);
    assert!(comparison.missing.is_empty() && comparison.unconfirmed.is_empty());
    let unexpected: Vec<_> = comparison
        .unexpected
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(unexpected, ["tm:sys:folder Draft"]);
}

#[test]
fn a_list_in_an_object_agrees_with_its_complete_form() {
    let compare = |declared: Value, observed: Value| {
        let declared = declaration(&json!([
            {"kind": "tm:ltm:probe", "properties": {"name": "web", "field": declared}},
        ]))
        .unwrap();
        let observed = json!({"name": "shop", "partition": "Store", "resources": [
            {"kind": "tm:ltm:probe", "properties": {"fullPath": "/Store/shop/web", "field": observed}},
        ]});
        ObservedApplication::from_response(declared.application(), &observed)
            .unwrap()
            .compare(&declared)
            .is_confirmed()
    };
    let placed = json!([{"name": "allow", "partition": "Store", "subPath": "shop", "type": "x"}]);
    for declared in [
        json!(["/Store/shop/allow"]),
        json!([{"name": "/Store/shop/allow", "type": "x"}]),
        json!(["allow"]),
    ] {
        assert!(compare(declared.clone(), placed.clone()), "{declared}");
    }
    assert!(!compare(json!(["/Common/allow"]), placed.clone()));
    assert!(!compare(json!([{"name": "allow", "type": "y"}]), placed));
    assert!(compare(json!("10000"), json!(10000)));
    assert!(!compare(json!("10000"), json!(1000)));
    // The device changed the name of this record.
    let record = json!([{"name": "a", "data": "b"}]);
    assert!(compare(record.clone(), record.clone()));
    assert!(!compare(record, json!([{"name": "shop/a", "data": "b"}])));
}

#[test]
fn a_resource_keeps_other_fields_and_a_read_does_not_confirm_them() {
    let rule = |settings: Value| {
        serde_json::from_value::<Declaration>(json!({
            "name": "shop",
            "partition": "Common",
            "resources": [{
                "kind": "tm:ltm:rule",
                "properties": {"name": "web"},
                "fromData": settings,
            }],
        }))
    };
    let before = rule(json!({"text": "a"})).unwrap();
    assert_eq!(
        json!(before)["resources"][0]["fromData"],
        json!({"text": "a"})
    );
    let after = rule(json!({"text": "b"})).unwrap();
    let plan = Plan::new(Some(before.clone()), Some(after)).unwrap();
    assert_eq!(plan.changes()[0].properties, ["fromData"]);

    let response = json!({
        "name": "/Common/shop",
        "partition": "Common",
        "resources": [{
            "kind": "tm:ltm:rule",
            "properties": {"name": "web", "fullPath": "/Common/shop/web"},
        }],
    });
    let observed = ObservedApplication::from_response(before.application(), &response).unwrap();
    let unconfirmed = observed.compare(&before).unconfirmed;
    assert_eq!(unconfirmed.len(), 1);
    assert_eq!(unconfirmed[0].property, "fromData");
    assert_eq!(unconfirmed[0].doubt, Doubt::NotReported);

    let error = rule(json!({"password": "hunter2"})).unwrap_err();
    assert!(!error.to_string().contains("hunter2"));
    let resource = before.resources()[0].clone();
    for field in ["kind", "properties", "members"] {
        let settings = Map::from_iter([(field.into(), json!("other"))]);
        assert!(matches!(
            resource.clone().with_settings(settings),
            Err(DeclarationError::Setting { .. })
        ));
    }
}

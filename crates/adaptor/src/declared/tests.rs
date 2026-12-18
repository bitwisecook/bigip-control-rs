// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::*;
use bigip_driver_declared::*;
use serde_json::{Value, json};

fn declaration(resources: &Value) -> Result<Declaration, String> {
    let request = json!({"name": "shop", "partition": "Store", "resources": resources});
    serde_json::from_value(request).map_err(|error| error.to_string())
}

fn pool(name: &str, description: &str) -> Value {
    json!({"kind": "tm:ltm:pool", "properties": {"name": name, "description": description}})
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

mod codec {
    use std::collections::BTreeMap;

    use bigip_object::{FieldState, Observation, Presence, Provenance};
    use bigip_planner::{Change as Edit, Operation};

    use super::*;
    use crate::port::{ChangeSet, Guarantee, Step};

    const SHOP: &str = "/Store/shop";

    fn key() -> ObjectRef {
        ObjectRef::new(KIND, SHOP)
    }

    fn text(resources: &Value) -> bigip_object::Value {
        bigip_object::Value::Text(
            json!({"name": "shop", "partition": "Store", "resources": resources})
                .to_string()
                .into(),
        )
    }

    fn baseline(reply: Option<&Value>) -> Observation {
        let provenance = Provenance {
            source: "rest".into(),
            revision: None,
            complete: true,
        };
        let mut object = Observation::present("east-a", key(), provenance);
        match reply {
            Some(reply) => {
                object.fields.insert(
                    FIELD.into(),
                    FieldState::explicit(bigip_object::Value::Text(reply.to_string().into())),
                );
            }
            None => object.presence = Presence::Absent,
        }
        object
    }

    fn change(object: Observation, change: Edit, field: Option<&str>) -> ChangeSet {
        ChangeSet {
            baselines: vec![object],
            operations: vec![Operation {
                target: key(),
                field: field.map(Into::into),
                change,
                inverse: Edit::Delete,
            }],
        }
    }

    fn device(resources: &Value) -> Value {
        json!({"name": SHOP, "partition": "Store", "resources": resources})
    }

    #[test]
    fn a_create_posts_and_a_delete_deletes_without_a_fence() {
        let fields = BTreeMap::from([(FIELD.into(), text(&json!([pool("web", "one")])))]);
        let made = units(&change(baseline(None), Edit::Create(fields), None)).unwrap();
        assert!(matches!(&made[0].steps[0], Step::Rest { method, path, .. }
            if method == "POST" && path == APPLICATIONS));
        assert_eq!(made[0].guarantee, Guarantee::Atomic);
        assert_eq!(made[0].fence, "");
        assert_eq!(made[0].needs[0].operation, "create");
        let reply = device(&json!([reported(
            "tm:ltm:pool",
            "/Store/shop/web",
            json!({"description": "one"})
        )]));
        let gone = units(&change(baseline(Some(&reply)), Edit::Delete, None)).unwrap();
        assert!(
            matches!(&gone[0].steps[0], Step::Rest { method, path, body }
            if method == "DELETE" && path.ends_with("~Store~shop") && body.is_null())
        );
    }

    #[test]
    fn a_set_replaces_unless_the_device_shows_the_declaration() {
        let reply = device(&json!([reported(
            "tm:ltm:pool",
            "/Store/shop/web",
            json!({"description": "one"})
        )]));
        let same = units(&change(
            baseline(Some(&reply)),
            Edit::Set(text(&json!([pool("web", "one")]))),
            Some(FIELD),
        ))
        .unwrap();
        assert_eq!(
            same.len(),
            0,
            "a replacement that changes nothing is not sent"
        );
        let other = units(&change(
            baseline(Some(&reply)),
            Edit::Set(text(&json!([pool("web", "two")]))),
            Some(FIELD),
        ))
        .unwrap();
        assert!(matches!(&other[0].steps[0], Step::Rest { method, .. } if method == "PUT"));
        assert_eq!(other[0].needs[0].operation, "set-field");
    }

    #[test]
    fn an_inverse_declares_the_baseline_again_without_read_only_fields() {
        let reply = device(&json!([
            reported(
                "tm:ltm:pool",
                "/Store/shop/web",
                json!({"description": "one", "generation": 7, "selfLink": "x", "membersReference": {}})
            ),
            reported("tm:sys:folder", "/Store/shop", json!({}))
        ]));
        let back = units(&change(
            baseline(Some(&reply)),
            Edit::Set(bigip_object::Value::Text(reply.to_string().into())),
            Some(FIELD),
        ));
        // The baseline shows itself, so the inverse needs no step.
        assert_eq!(back.unwrap().len(), 0);
        let declared = declaration_of(&key(), &reply.to_string()).unwrap();
        assert_eq!(
            declared.resources().len(),
            1,
            "the folder of the application is not declared"
        );
        let properties = declared.resources()[0].properties();
        assert_eq!(properties["name"], json!("web"));
        assert!(
            !properties.contains_key("generation") && !properties.contains_key("membersReference")
        );
    }

    #[test]
    fn two_reads_in_another_order_give_the_same_baseline() {
        let web = reported("tm:ltm:pool", "/Store/shop/web", json!({}));
        let api = reported("tm:ltm:pool", "/Store/shop/api", json!({}));
        let one = native(&key(), &device(&json!([web.clone(), api.clone()])));
        let two = native(&key(), &device(&json!([api, web])));
        assert_eq!(one.input.words, two.input.words);
    }

    #[test]
    fn a_declaration_for_another_application_or_with_a_secret_is_refused() {
        let other = bigip_object::Value::Text(
            json!({"name": "other", "partition": "Store", "resources": [pool("web", "")]})
                .to_string()
                .into(),
        );
        let fields = BTreeMap::from([(FIELD.into(), other)]);
        let problem = units(&change(baseline(None), Edit::Create(fields), None)).unwrap_err();
        assert_eq!(problem.code, "bigip.declared.declaration");
        let secret = json!([{"kind": "tm:ltm:monitor:http", "properties": {"name": "probe",
            "password": {"secret": "checkout-probe"}}}]);
        let fields = BTreeMap::from([(FIELD.into(), text(&secret))]);
        let problem = units(&change(baseline(None), Edit::Create(fields), None)).unwrap_err();
        assert_eq!(problem.code, "bigip.units.secret");
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use super::*;
use bigip_application::declared::*;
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
fn the_profile_that_the_device_adds_for_a_waf_policy_is_not_a_difference() {
    let compare = |profiles: Value, added: Value, policies: Value| {
        let declared = declaration(&json!([{"kind": "tm:ltm:virtual", "properties": {
            "name": "https", "profiles": profiles,
        }}]))
        .unwrap();
        let mut items = vec![
            json!({"name": "http", "fullPath": "/Common/http"}),
            json!({"name": "websecurity", "fullPath": "/Common/websecurity"}),
        ];
        items.push(added);
        let server = json!({
            "profilesReference": {"items": items}, "policiesReference": {"items": policies},
        });
        observed(&json!([reported(
            "tm:ltm:virtual",
            "/Store/shop/https",
            server
        )]))
        .compare(&declared)
        .unconfirmed
        .into_iter()
        .map(|unconfirmed| unconfirmed.doubt)
        .collect::<Vec<_>>()
    };
    let listed = || json!(["/Common/http", "/Common/websecurity"]);
    let added = || json!({"name": "ASM_shop", "partition": "Store", "fullPath": "/Store/ASM_shop"});
    let policy = || json!([{"name": "shop", "fullPath": "/Store/shop/shop"}]);
    assert_eq!(compare(listed(), added(), policy()), []);
    let complete = json!(["/Common/http", "/Common/websecurity", "/Store/ASM_shop"]);
    assert_eq!(compare(complete, added(), policy()), []);

    assert_eq!(
        compare(listed(), added(), json!([])),
        [Doubt::Additional],
        "no policy explains it"
    );
    let other = json!({"name": "tcp", "fullPath": "/Common/tcp"});
    assert_eq!(compare(listed(), other, policy()), [Doubt::Additional]);
    let mut from_user = added();
    from_user["nameReference"] =
        json!({"link": "https://localhost/mgmt/tm/ltm/profile/http/~Store~ASM_shop"});
    assert_eq!(compare(listed(), from_user, policy()), [Doubt::Additional]);
    let missing = json!(["/Common/http", "/Common/tcp"]);
    assert_eq!(compare(missing, added(), policy()), [Doubt::Different]);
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
    fn a_historical_delete_receipt_cannot_confirm_absence() {
        struct NoExchange;

        impl bigip_transport::HttpExchange for NoExchange {
            fn exchange(
                &self,
                _: &bigip_call::Call,
                _: &bigip_transport::HttpRequest,
            ) -> Result<bigip_transport::HttpReply, bigip_call::Problem> {
                panic!("a historical delete receipt cannot identify the appliance to query");
            }
        }

        let reply = device(&json!([]));
        let gone = units(&change(baseline(Some(&reply)), Edit::Delete, None)).unwrap();
        let outcome = DeclaredCodec::new(NoExchange).resolve(
            &bigip_call::Call::new(),
            &gone[0],
            "attempt",
            Some(&crate::port::Receipt::Declaration { sent: true }),
        );
        assert!(matches!(outcome, crate::port::Outcome::InDoubt { .. }));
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
        let one = native(&key(), &device(&json!([web.clone(), api.clone()]))).unwrap();
        let two = native(&key(), &device(&json!([api, web]))).unwrap();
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
        assert_eq!(problem.code, "bigip.secret.version");
    }
}

mod inventory {
    use std::{collections::VecDeque, sync::Mutex};

    use bigip_transport::{HttpReply, HttpRequest};

    use super::*;

    const LIST: &str = "/mgmt/shared/declarative/app-service";
    const ITEM: &str = "/mgmt/shared/declarative/app-service/~Store~shop%3Fpreview%23fragment";

    struct Replies(Mutex<VecDeque<(&'static str, u16, Json)>>);

    impl HttpExchange for Replies {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let (path, status, reply) = self.0.lock().unwrap().pop_front().unwrap();
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, path);
            Ok(HttpReply {
                status,
                headers: Vec::new(),
                body: serde_json::to_vec(&reply).unwrap(),
            })
        }
    }

    fn identity(member: &str) -> [(&'static str, u16, Json); 2] {
        [
            (
                "/mgmt/tm/sys/version",
                200,
                json!({"entries": {"version": {"nestedStats": {"entries": {
                    "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
                }}}}}),
            ),
            (
                "/mgmt/tm/cm/device",
                200,
                json!({"items": [{"selfDevice": true, "machineId": member}]}),
            ),
        ]
    }

    #[test]
    fn a_pinned_inventory_refuses_a_peer_change_before_reading_the_application() {
        let wire = Replies(Mutex::new(VecDeque::from(identity("other-peer"))));
        let codec = DeclaredCodec::new(&wire).pinned_to(DeviceIdentity {
            member: "machineId:local".into(),
            version: "21.1.0.4".into(),
            build: "0.0.3".into(),
        });
        let error = codec.applications(&Call::new()).unwrap_err();
        assert_eq!(error.code, "bigip.device.identity-changed");
        assert!(wire.0.lock().unwrap().is_empty());
    }

    #[test]
    fn checks_fill_in_unreported_members_and_keep_partial_coverage() {
        let path = "/Store/shop".parse::<ApplicationPath>().unwrap();
        let previous = declaration(&json!([pool("web", "before")])).unwrap();
        let desired = declaration(&json!([pool("web", "after")])).unwrap();
        let plan = Plan::new(Some(previous), Some(desired)).unwrap();
        assert_eq!(plan.application(), &path);
        let mut replies = VecDeque::from(identity("local"));
        replies.extend([
            ("/mgmt/shared/declarative/app-service/~Store~shop", 400, json!({"code": 400})),
            (LIST, 200, json!([{"name": "shop", "partition": "Store"}])),
            ("/mgmt/tm/ltm/pool/~Store~shop~web?expandSubcollections=true", 404, json!({"code": 404})),
            ("/mgmt/tm/ltm/pool?%24filter=partition%20eq%20Store&expandSubcollections=true&%24top=500&%24skip=0",
                200, json!({"items": [{"fullPath": "/Store/shop/web", "name": "web", "description": "changed"}]})),
            ("/mgmt/tm/ltm/pool/~Store~shop~web?expandSubcollections=true",
                200, json!({"fullPath": "/Store/shop/web", "name": "web", "description": "changed"})),
        ]);
        replies.extend(identity("local"));
        let source = Replies(Mutex::new(replies));
        let check = DeclaredCodec::new(&source)
            .check(&Call::new(), &plan)
            .unwrap();
        assert!(
            !check
                .blockers
                .iter()
                .any(|entry| matches!(entry, Blocker::Absent | Blocker::MissingResource { .. }))
        );
        let comparison = check.comparison.unwrap();
        assert!(comparison.incomplete);
        assert_eq!(comparison.unconfirmed[0].property, "description");
        assert!(source.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_denied_check_never_falls_back_to_inventory_or_individual_objects() {
        let previous = declaration(&json!([pool("web", "before")])).unwrap();
        let desired = declaration(&json!([pool("web", "after")])).unwrap();
        let plan = Plan::new(Some(previous), Some(desired)).unwrap();
        let mut replies = VecDeque::from(identity("local"));
        replies.push_back(("/mgmt/shared/declarative/app-service/~Store~shop", 401,
            json!({"code":401,"apiError":1,"message":"user doesn't have access to show sys app-service"})));
        let source = Replies(Mutex::new(replies));
        let error = DeclaredCodec::new(&source)
            .check(&Call::new(), &plan)
            .unwrap_err();
        assert_eq!(error.class, Class::Denied);
        assert!(source.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_create_check_reports_missing_partition_and_protected_inputs() {
        let desired = declaration(&json!([{
            "kind": "tm:ltm:monitor:http",
            "properties": {"name": "probe", "password": {"secret": "monitor-password"}},
        }]))
        .unwrap();
        let plan = Plan::new(None, Some(desired)).unwrap();
        let mut replies = VecDeque::from(identity("local"));
        replies.extend([
            (
                "/mgmt/shared/declarative/app-service/~Store~shop",
                404,
                json!({"code": 404}),
            ),
            (LIST, 200, json!([])),
            (
                "/mgmt/tm/auth/partition?%24top=500&%24skip=0",
                200,
                json!({"items": [{"name": "Common"}]}),
            ),
        ]);
        replies.extend(identity("local"));
        let source = Replies(Mutex::new(replies));
        let check = DeclaredCodec::new(&source)
            .check(&Call::new(), &plan)
            .unwrap();
        assert!(check.blockers.contains(&Blocker::MissingPartition {
            partition: "Store".into()
        }));
        assert!(
            matches!(check.blockers.last(), Some(Blocker::Secret { resource }) if resource.name == "probe")
        );
        assert!(!check.is_ready());
        assert!(source.0.lock().unwrap().is_empty());
    }

    #[test]
    fn an_application_that_is_only_in_the_list_is_read_again() {
        let path = "/Store/shop?preview#fragment".parse().unwrap();
        let listed = || {
            let entry = json!([{"name": "shop?preview#fragment", "partition": "Store"}]);
            [(ITEM, 404, json!({"code": 404})), (LIST, 200, entry)]
        };
        let found = json!({
            "name": "shop?preview#fragment", "partition": "Store", "resources": [],
        });
        let mut replies = VecDeque::from(identity("local"));
        replies.extend(listed());
        replies.push_back((ITEM, 200, found));
        replies.extend(identity("local"));
        let source = Replies(Mutex::new(replies));
        let (_, application) = DeclaredCodec::new(&source)
            .application(&Call::new(), &path)
            .unwrap();
        assert!(application.is_some());
        assert!(source.0.lock().unwrap().is_empty());

        let mut replies = VecDeque::from(identity("local"));
        replies.extend([listed(), listed()].into_iter().flatten());
        let source = Replies(Mutex::new(replies));
        let call = Call::new().retry(bigip_call::RetryPolicy::default().attempts(2));
        let error = DeclaredCodec::new(&source)
            .application(&call, &path)
            .unwrap_err();
        assert_eq!(error.class, Class::Unavailable);
        assert!(error.retryable(), "{error:?}");
        assert_eq!(error.native.attempts.len(), 2);
    }

    #[test]
    fn item_absence_needs_a_matching_list_and_the_same_appliance() {
        let path = "/Store/shop?preview#fragment".parse().unwrap();
        let missing = || (ITEM, 404, json!({"code": 404}));
        let collection = |paths: Json| (LIST, 200, paths);

        let scripts = [
            (
                json!([]),
                "other-peer",
                Some("bigip.device.identity-changed"),
            ),
            (json!([]), "local", None),
        ];
        for (paths, peer, error) in scripts {
            let mut replies = VecDeque::from(identity("local"));
            replies.extend([missing(), collection(paths)]);
            replies.extend(identity(peer));
            let source = Replies(Mutex::new(replies));
            let codec = DeclaredCodec::new(&source);
            let result = codec.application(&Call::new(), &path);
            if let Some(code) = error {
                assert_eq!(result.unwrap_err().code, code);
            } else {
                let (device, application) = result.unwrap();
                assert_eq!(device.member, "machineId:local");
                assert!(application.is_none());
            }
            assert!(source.0.lock().unwrap().is_empty());
        }
    }
}

/// Gives this status and this start of a text, with the path, to each read.
struct Unregistered(u16, &'static str, &'static str);

impl bigip_transport::HttpExchange for Unregistered {
    fn exchange(
        &self,
        _: &Call,
        request: &bigip_transport::HttpRequest,
    ) -> Result<bigip_transport::HttpReply, Problem> {
        let Self(status, before, after) = self;
        let path = request.path.split('?').next().unwrap_or_default();
        let message = format!("{before}{}{after}", path.trim_start_matches("/mgmt"));
        let body = json!({"code": status, "message": message});
        Ok(bigip_transport::HttpReply {
            status: *status,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

/// While the REST service starts, no reply shows that an application or one of its
/// objects is absent.
#[test]
fn a_service_that_starts_does_not_show_an_application_as_absent() {
    let call = Call::new().retry(bigip_call::RetryPolicy::default().attempts(1));
    let application = ApplicationPath::new("Store", "shop").unwrap();
    let member = Member {
        kind: "tm:ltm:pool".into(),
        name: "web".into(),
    };
    let path = "/Store/shop/web";
    for (status, before, after) in [
        (
            404,
            "URI path ",
            " not registered.  Please verify URI is supported",
        ),
        (
            400,
            "URI path ",
            " not registered.  Please verify URI is supported",
        ),
        (404, "Public URI path not registered: ", ""),
    ] {
        let requests = requests::Requests::new(Unregistered(status, before, after));
        assert!(requests.read(&call, "/Store/shop").is_err(), "{before}");
        let collection = requests::member_collection(&member);
        let object = requests.object(&call, &collection, path);
        assert!(object.is_err(), "{status} {before}");
        let observed = requests.member(&call, &application, &member, path);
        assert!(observed.is_err(), "{status} {before}");
    }
}

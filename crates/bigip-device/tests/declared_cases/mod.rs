// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![expect(
    deprecated,
    reason = "the deprecated typed writes stay for one minor version, for their callers"
)]
use bigip_device::api::{Api, Class};
use bigip_device::appliance::{self, Appliance};
use bigip_device::declared::{
    Action, ApplicationPath, Applied, ApplyError, Blocker, Declaration, Doubt, Fault, Member, Plan,
    Rehearsal,
};
use bigip_device::http::Response;
use bigip_device::transport::{self, Delivery};
use bigip_model::observe::DeviceIdentity;
use serde_json::{Value, json};

use super::{Script, Step, answered, device_on, identity, local_device, lost_response};

const LIST: &str = "/mgmt/shared/declarative/app-service";
const SHOP: &str = "/mgmt/shared/declarative/app-service/~Store~shop";
const WEB: &str = "/mgmt/tm/ltm/pool/~Store~shop~web?expandSubcollections=true";
const PARTITIONS: &str = "/mgmt/tm/auth/partition";

fn shop() -> ApplicationPath {
    "/Store/shop".parse().unwrap()
}

fn request(resources: &Value) -> Value {
    json!({"name": "shop", "partition": "Store", "resources": resources})
}

fn pool(name: &str, description: &str) -> Value {
    json!({"kind": "tm:ltm:pool", "properties": {"name": name, "description": description}})
}

fn declaration(resources: &Value) -> Declaration {
    serde_json::from_value(request(resources)).unwrap()
}

/// The read of an application. Each pool has a name, a description and a
/// generation.
fn application(pools: &[(&str, &str, u64)]) -> Value {
    let folder = json!({
        "kind": "tm:sys:folder", "name": "/Store/shop",
        "properties": {"name": "shop", "fullPath": "/Store/shop", "generation": 1},
    });
    let pools = pools.iter().map(|(name, description, generation)| {
        json!({
            "kind": "tm:ltm:pool", "name": format!("/Store/shop/{name}"),
            "properties": {
                "name": name, "fullPath": format!("/Store/shop/{name}"),
                "generation": generation, "description": description, "state": "up",
            },
        })
    });
    json!({
        "name": "/Store/shop", "partition": "Store",
        "resources": std::iter::once(folder).chain(pools).collect::<Vec<_>>(),
    })
}

fn list(names: &[&str]) -> Step {
    let entries: Vec<_> = names
        .iter()
        .map(|name| json!({"name": name, "partition": "Store", "other": false}))
        .collect();
    Step::json("GET", LIST, &json!(entries))
}

/// Returns a session with the write path of a real device.
fn connected(script: &Script) -> Appliance<&Script> {
    Appliance::for_test(Api::new(script), identity("machineId:fixture-1"))
}

fn read(pools: &[(&str, &str, u64)]) -> Vec<Step> {
    around(vec![Step::json("GET", SHOP, &application(pools))])
}

/// The read of an application with a doubt. The driver then reads the pool by its
/// own path, which gives all the properties.
fn doubtful(pools: &[(&str, &str, u64)], web: &Value) -> Vec<Step> {
    around(vec![
        Step::json("GET", SHOP, &application(pools)),
        Step::json("GET", WEB, web),
    ])
}

fn web(description: &str) -> Value {
    json!({
        "kind": "tm:ltm:pool:poolstate", "name": "web", "fullPath": "/Store/shop/web",
        "description": description, "minActiveMembers": 0,
    })
}

/// The session reads the identity of the device before and after a read.
fn around(steps: Vec<Step>) -> Vec<Step> {
    local_device("fixture-1")
        .into_iter()
        .chain(steps)
        .chain(local_device("fixture-1"))
        .collect()
}

fn not_found(method: &'static str, action: &str) -> Step {
    let message = format!(
        "Failed to {action} application service: requested application instance (~Store~shop) was not found"
    );
    answered(method, SHOP, 404, &json!({"code": 404, "message": message}))
}

fn absent() -> Vec<Step> {
    around(vec![not_found("GET", "get"), list(&[])])
}

fn partitions(name: &str) -> Step {
    let collection = json!({
        "kind": "tm:auth:partition:partitioncollectionstate",
        "items": [{"name": "Common"}, {"name": name}],
    });
    Step::json("GET", PARTITIONS, &collection)
}

fn before_creation(partition: &str) -> Vec<Step> {
    around(vec![
        not_found("GET", "get"),
        list(&["/Store/other"]),
        partitions(partition),
    ])
}

fn commit_refused(method: &'static str, path: &'static str, status: u16) -> Step {
    let message = format!(
        "Failed to update application service: transaction commit failed with status {status}"
    );
    answered(
        method,
        path,
        status,
        &json!({"code": status, "message": message}),
    )
}

fn apply(steps: Vec<Vec<Step>>, plan: &Plan) -> Result<Applied, ApplyError> {
    let script = Script::new(steps.into_iter().flatten());
    let result = connected(&script)
        .with_test_writes()
        .apply_declared(plan, true);
    assert!(script.0.borrow().is_empty(), "{result:?}");
    result
}

fn create(resources: &Value) -> Plan {
    Plan::new(None, Some(declaration(resources))).unwrap()
}

fn replace(previous: &Value, desired: &Value) -> Plan {
    Plan::new(Some(declaration(previous)), Some(declaration(desired))).unwrap()
}

fn delete(previous: &Value) -> Plan {
    Plan::new(Some(declaration(previous)), None).unwrap()
}

#[test]
fn reads_show_full_paths_and_the_current_objects() {
    let mut steps = around(vec![list(&["/Store/shop", "leaf"])]);
    steps.extend(read(&[("web", "changed later", 7)]));
    let script = Script::new(steps);
    let device = connected(&script);
    let list = device.declared_applications().unwrap();
    assert_eq!(list.applications, ["/Store/shop", "/Store/leaf"]);
    assert_eq!(list.device.member, "machineId:fixture-1");
    let found = device.declared_application(&shop()).unwrap();
    let found = found.application.unwrap();
    assert_eq!(found.resources[1].path, "/Store/shop/web");
    assert_eq!(
        found.resources[1].properties["description"],
        "changed later"
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn an_application_is_absent_only_if_both_reads_agree() {
    let script = Script::new([
        not_found("GET", "get"),
        list(&[]),
        not_found("GET", "get"),
        list(&["/Store/shop"]),
        commit_refused("GET", SHOP, 404),
    ]);
    let api = Api::new(&script);
    assert_eq!(api.declared_application(&shop()).unwrap(), None);
    let error = api.declared_application(&shop()).unwrap_err();
    assert!(
        bigip_model::Report::new(&error)
            .to_string()
            .contains("the device lists /Store/shop but does not find it")
    );
    let error = api.declared_application(&shop()).unwrap_err();
    assert_eq!(error.class(), Some(Class::Rejected));
}

#[test]
fn the_list_refuses_a_different_form() {
    let script = Script::new([
        Step::json("GET", LIST, &json!({"items": []})),
        answered(
            "GET",
            LIST,
            404,
            &json!({"code": 404, "message": "Public URI path not registered"}),
        ),
    ]);
    let api = Api::new(&script);
    for _ in 0..2 {
        let error = api.declared_applications().unwrap_err();
        assert_eq!(error.class(), Some(Class::Unrecognised));
    }
}

#[test]
fn a_creation_is_read_back() {
    let resources = json!([pool("web", "one"), pool("api", "two")]);
    let applied = apply(
        vec![
            before_creation("Store"),
            vec![Step::json("POST", LIST, &request(&resources)).sending(request(&resources))],
            read(&[("api", "two", 2), ("web", "one", 2)]),
        ],
        &create(&resources),
    )
    .unwrap();
    assert_eq!(applied.action, Action::Create);
    assert_eq!(applied.device.member, "machineId:fixture-1");
    assert!(applied.comparison.unwrap().is_confirmed());
}

#[test]
fn a_replacement_shows_what_the_device_kept_or_lost() {
    let before = json!([pool("web", "one"), pool("old", "")]);
    let after = json!([
        {"kind": "tm:ltm:pool", "properties": {"name": "web", "descripton": "wrong name"}},
    ]);
    let applied = apply(
        vec![
            read(&[("web", "one", 2), ("old", "", 2)]),
            vec![Step::json("PUT", SHOP, &request(&after)).sending(request(&after))],
            doubtful(&[("web", "", 3), ("old", "", 2)], &web("")),
        ],
        &replace(&before, &after),
    )
    .unwrap();
    let comparison = applied.comparison.unwrap();
    assert_eq!(comparison.missing, []);
    assert_eq!(comparison.unexpected[0].to_string(), "tm:ltm:pool old");
    assert_eq!(comparison.unconfirmed[0].property, "descripton");
    assert_eq!(comparison.unconfirmed[0].doubt, Doubt::NotReported);
}

#[test]
fn a_deletion_has_an_empty_response_and_is_read_back() {
    let resources = json!([pool("web", "one")]);
    let deleted = || {
        let mut step = Step::json("DELETE", SHOP, &json!(null));
        step.reply = Ok(Response::new(Vec::new()));
        step
    };
    let applied = apply(
        vec![read(&[("web", "one", 2)]), vec![deleted()], absent()],
        &delete(&resources),
    )
    .unwrap();
    assert_eq!((applied.action, applied.comparison), (Action::Delete, None));
    let error = apply(
        vec![
            read(&[("web", "one", 2)]),
            vec![deleted()],
            read(&[("web", "one", 2)]),
        ],
        &delete(&resources),
    )
    .unwrap_err();
    assert!(matches!(
        &error,
        ApplyError::Uncertain {
            observed: Some(_),
            ..
        }
    ));
    assert_eq!(error.delivery(), Delivery::MaybeDelivered);
}

#[test]
fn an_unchanged_plan_sends_no_request() {
    let resources = json!([pool("web", "one")]);
    let plan = replace(&resources, &resources);
    let script = Script::new(doubtful(&[("web", "other", 2)], &web("other")));
    let applied = connected(&script).apply_declared(&plan, true).unwrap();
    assert_eq!(applied.action, Action::Unchanged);
    assert_eq!(
        applied.comparison.unwrap().unconfirmed[0].doubt,
        Doubt::Different
    );
}

#[test]
fn a_device_without_a_qualified_write_gets_no_request() {
    let resources = json!([pool("web", "one")]);
    let script = Script::new(before_creation("Store"));
    let error = connected(&script)
        .apply_declared(&create(&resources), true)
        .unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
    assert_eq!(
        error.to_string(),
        "/Store/shop was not changed: no declarative write is qualified for this device and build"
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn only_the_tested_version_and_build_is_qualified() {
    let plan = create(&json!([pool("web", "one")]));
    for (machine, version, build, qualified) in [
        ("fixture-1", "21.1.0.4", "0.0.3", true),
        ("fixture-2", "21.1.0.4", "0.0.3", true),
        ("fixture-1", "21.1.0.4", "0.0.4", false),
        ("fixture-1", "21.1.0.5", "0.0.3", false),
        ("fixture-1", "21.1.0.1", "0.0.26", false),
    ] {
        let steps = device_on(machine, version, build)
            .into_iter()
            .chain([
                not_found("GET", "get"),
                list(&["/Store/other"]),
                partitions("Store"),
            ])
            .chain(device_on(machine, version, build));
        let script = Script::new(steps.collect::<Vec<_>>());
        let device = DeviceIdentity {
            version: version.into(),
            build: build.into(),
            ..identity(&format!("machineId:{machine}"))
        };
        let check = Appliance::for_test(Api::new(&script), device)
            .check_declared(&plan)
            .unwrap();
        assert_eq!(check.is_ready(), qualified, "{version} {build}");
        assert_eq!(check.blockers.is_empty(), qualified, "{version} {build}");
    }
}

#[test]
fn a_write_needs_the_confirmation_of_the_only_writer() {
    let resources = json!([pool("web", "one")]);
    let script = Script::new(before_creation("Store"));
    let error = connected(&script)
        .with_test_writes()
        .apply_declared(&create(&resources), false)
        .unwrap_err();
    assert!(
        matches!(&error, ApplyError::Blocked { blockers, .. } if *blockers == [Blocker::OtherWriters]),
        "{error:?}"
    );
    assert!(script.0.borrow().is_empty());
}

/// The Declarative API omits a property that has its default.
#[test]
fn a_default_value_is_confirmed_by_the_object_itself() {
    let resources = json!([
        {"kind": "tm:ltm:pool", "properties": {"name": "web", "minActiveMembers": 0}},
    ]);
    let script = Script::new(doubtful(&[("web", "", 2)], &web("")));
    let check = connected(&script)
        .with_test_writes()
        .check_declared(&delete(&resources))
        .unwrap();
    assert!(check.comparison.unwrap().is_confirmed());
    assert!(script.0.borrow().is_empty());
}

#[test]
fn an_answer_for_another_task_is_not_an_absence() {
    let message = "Failed to get application service resources: server returned error status: 503, Body: {\"code\":503,\"message\":\"There is an active asynchronous task executing.\"}";
    let busy = || answered("GET", SHOP, 404, &json!({"code": 404, "message": message}));
    // A read can be sent again, and it does not go on to the list.
    let script = Script::new([busy(), busy(), busy()]);
    let error = Api::new(&script).declared_application(&shop()).unwrap_err();
    assert_eq!(error.class(), Some(Class::Busy));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn a_change_after_a_gateway_error_is_uncertain() {
    let before = json!([pool("web", "one")]);
    let after = json!([pool("web", "two")]);
    let plan = replace(&before, &after);
    for (status, refused) in [(500, true), (502, false), (504, false)] {
        let body = json!({"code": status, "message": "the service did not answer"});
        let error = apply(
            vec![
                read(&[("web", "one", 2)]),
                vec![answered("PUT", SHOP, status, &body).sending(request(&after))],
                read(&[("web", "one", 2)]),
            ],
            &plan,
        )
        .unwrap_err();
        assert_eq!(
            matches!(error, ApplyError::Refused { .. }),
            refused,
            "{error:?}"
        );
    }
}

#[test]
fn a_check_finds_a_different_start() {
    let resources = json!([pool("web", "one"), pool("api", "two")]);
    let blockers = |steps: Vec<Step>, plan: &Plan| {
        let script = Script::new(steps);
        let check = connected(&script)
            .with_test_writes()
            .check_declared(plan)
            .unwrap();
        assert!(script.0.borrow().is_empty());
        assert!(!check.is_ready());
        check.blockers
    };
    assert_eq!(
        blockers(before_creation("Other"), &create(&resources)),
        [Blocker::MissingPartition {
            partition: "Store".into()
        }]
    );
    let existing = around(vec![
        Step::json("GET", SHOP, &application(&[("web", "", 2)])),
        partitions("Store"),
    ]);
    assert_eq!(blockers(existing, &create(&resources)), [Blocker::Exists]);
    assert_eq!(blockers(absent(), &delete(&resources)), [Blocker::Absent]);
    let without_api = around(vec![
        Step::json("GET", SHOP, &application(&[("web", "one", 2)])),
        answered(
            "GET",
            "/mgmt/tm/ltm/pool/~Store~shop~api?expandSubcollections=true",
            404,
            &json!({"code": 404, "message": "01020036:3: The requested Pool (/Store/shop/api) was not found."}),
        ),
        Step::json(
            "GET",
            "/mgmt/tm/ltm/pool?$filter=partition%20eq%20Store&expandSubcollections=true",
            &json!({"items": []}),
        ),
    ]);
    assert_eq!(
        blockers(without_api, &delete(&resources)),
        [Blocker::MissingResource {
            resource: Member {
                kind: "tm:ltm:pool".into(),
                name: "api".into()
            },
        }]
    );
    let probe = json!([{
        "kind": "tm:ltm:monitor:http",
        "properties": {"name": "web", "password": {"secret": "checkout-probe"}},
    }]);
    assert_eq!(
        blockers(before_creation("Store"), &create(&probe)),
        [Blocker::Secret {
            resource: Member {
                kind: "tm:ltm:monitor:http".into(),
                name: "web".into()
            },
        }]
    );
}

#[test]
fn a_refusal_needs_the_same_application_after_it() {
    let before = json!([pool("web", "one")]);
    let plan = replace(&before, &json!([pool("web", "two")]));
    let refuse =
        || vec![commit_refused("PUT", SHOP, 404).sending(request(&json!([pool("web", "two")])))];
    let error = apply(
        vec![
            read(&[("web", "one", 2)]),
            refuse(),
            read(&[("web", "one", 2)]),
        ],
        &plan,
    )
    .unwrap_err();
    let ApplyError::Refused { cause, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(cause.class(), Some(Class::Rejected));
    assert_eq!(error.delivery(), Delivery::Answered);
    for after in [read(&[("web", "two", 3)]), absent()] {
        let error = apply(vec![read(&[("web", "one", 2)]), refuse(), after], &plan).unwrap_err();
        assert!(matches!(error, ApplyError::Uncertain { .. }), "{error:?}");
    }
}

#[test]
fn a_refusal_names_the_resources_with_markup() {
    let before = json!([pool("web", "one")]);
    let after = json!([pool("web", "a < b")]);
    let plan = replace(&before, &after);
    let script = vec![
        read(&[("web", "one", 2)]),
        vec![commit_refused("PUT", SHOP, 400).sending(request(&after))],
        read(&[("web", "one", 2)]),
    ];
    let error = apply(script, &plan).unwrap_err();
    let ApplyError::Refused { markup, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(markup.len(), 1);
    assert!(error.to_string().contains("in tm:ltm:pool web"), "{error}");
}

#[test]
fn a_creation_that_finds_an_application_is_uncertain() {
    let resources = json!([pool("web", "one")]);
    let exists = answered(
        "POST",
        LIST,
        422,
        &json!({"code": 422, "message": "Failed to create application service: application service shop already exists, please use the update operation instead"}),
    );
    let error = apply(
        vec![
            before_creation("Store"),
            vec![exists.sending(request(&resources))],
            read(&[("web", "one", 2)]),
        ],
        &create(&resources),
    )
    .unwrap_err();
    assert!(matches!(
        &error,
        ApplyError::Uncertain {
            observed: Some(_),
            ..
        }
    ));
    assert!(error.to_string().contains("already exists"));
}

#[test]
fn a_lost_or_strange_response_is_uncertain_and_never_sent_again() {
    let before = json!([pool("web", "one")]);
    let after = json!([pool("web", "two")]);
    let plan = replace(&before, &after);
    let mut lost = Step::json("PUT", SHOP, &json!(null)).sending(request(&after));
    lost.reply = Err(lost_response());
    let strange = Step::json("PUT", SHOP, &json!({"kind": "other"})).sending(request(&after));
    for step in [lost, strange] {
        let error = apply(
            vec![
                read(&[("web", "one", 2)]),
                vec![step],
                read(&[("web", "one", 2)]),
            ],
            &plan,
        )
        .unwrap_err();
        let ApplyError::Uncertain { observed, .. } = &error else {
            panic!("{error:?}");
        };
        assert_eq!(
            observed.as_ref().unwrap().resources[1].properties["description"],
            "one"
        );
    }
}

#[test]
fn a_request_that_was_not_sent_or_permitted_is_not_uncertain() {
    let before = json!([pool("web", "one")]);
    let after = json!([pool("web", "two")]);
    let plan = replace(&before, &after);
    let mut unsent = Step::json("PUT", SHOP, &json!(null)).sending(request(&after));
    unsent.reply = Err(transport::Error::MutationDisabled);
    let error = apply(vec![read(&[("web", "one", 2)]), vec![unsent]], &plan).unwrap_err();
    assert!(matches!(
        error,
        ApplyError::Appliance(appliance::Error::Api(_))
    ));
    let denied = answered(
        "PUT",
        SHOP,
        403,
        &json!({"code": 403, "message": "Operation is not supported"}),
    )
    .sending(request(&after));
    let error = apply(vec![read(&[("web", "one", 2)]), vec![denied]], &plan).unwrap_err();
    assert!(matches!(error, ApplyError::Refused { .. }));
}

#[test]
fn another_device_at_the_address_stops_the_plan() {
    let resources = json!([pool("web", "one")]);
    let script = Script::new(local_device("other-device"));
    let error = connected(&script)
        .with_test_writes()
        .apply_declared(&create(&resources), true)
        .unwrap_err();
    assert!(matches!(
        error,
        ApplyError::Appliance(appliance::Error::WrongDevice(_))
    ));
}

#[test]
fn an_object_that_the_api_omits_is_read_by_its_own_path() {
    const WIDE_IP: &str =
        "/mgmt/tm/gtm/wideip/a/~Store~shop~www.shop.example?expandSubcollections=true";
    const WIDE_IPS: &str =
        "/mgmt/tm/gtm/wideip/a?$filter=partition%20eq%20Store&expandSubcollections=true";
    let wide_ip = |ttl: u32| {
        Step::json(
            "GET",
            WIDE_IP,
            &json!({
                "kind": "tm:gtm:wideip:a:astate", "name": "www.shop.example",
                "fullPath": "/Store/shop/www.shop.example", "generation": ttl, "ttl": ttl,
            }),
        )
    };
    let gone = || {
        let message = "01020036:3: The requested Wide IP was not found.";
        vec![
            answered(
                "GET",
                WIDE_IP,
                404,
                &json!({"code": 404, "message": message}),
            ),
            Step::json("GET", WIDE_IPS, &json!({"items": []})),
        ]
    };
    let resources = json!([
        {"kind": "tm:gtm:wideip:a", "properties": {"name": "www.shop.example", "ttl": 30}},
    ]);
    let holds = |objects: Vec<Step>| {
        let mut steps = vec![Step::json("GET", SHOP, &application(&[]))];
        steps.extend(objects);
        around(steps)
    };
    let script = Script::new(holds(vec![wide_ip(60), wide_ip(60)]));
    let check = connected(&script)
        .with_test_writes()
        .check_declared(&delete(&resources))
        .unwrap();
    assert!(check.is_ready());
    let comparison = check.comparison.unwrap();
    assert_eq!(comparison.unexpected, []);
    assert_eq!(comparison.unconfirmed[0].property, "ttl");
    assert_eq!(comparison.unconfirmed[0].doubt, Doubt::Different);

    let applied = apply(
        vec![
            before_creation("Store"),
            vec![Step::json("POST", LIST, &request(&resources)).sending(request(&resources))],
            holds(vec![wide_ip(30)]),
        ],
        &create(&resources),
    )
    .unwrap();
    assert!(applied.comparison.unwrap().is_confirmed());

    // The device refused the change, but the object is different after it.
    let changed = json!([
        {"kind": "tm:gtm:wideip:a", "properties": {"name": "www.shop.example", "ttl": 60}},
    ]);
    for (after, refused) in [
        (vec![wide_ip(30)], true),
        (vec![wide_ip(60)], false),
        (gone(), false),
    ] {
        let error = apply(
            vec![
                holds(vec![wide_ip(30)]),
                vec![commit_refused("PUT", SHOP, 409).sending(request(&changed))],
                holds(after),
            ],
            &replace(&resources, &changed),
        )
        .unwrap_err();
        assert_eq!(
            matches!(error, ApplyError::Refused { .. }),
            refused,
            "{error:?}"
        );
    }
}

#[test]
fn an_application_that_the_api_cannot_read_is_read_by_its_objects() {
    const MONITOR: &str = "/mgmt/tm/gtm/monitor/http/~Store~shop~web?expandSubcollections=true";
    const MONITORS: &str =
        "/mgmt/tm/gtm/monitor/http?$filter=partition%20eq%20Store&expandSubcollections=true";
    let resources = json!([
        {"kind": "tm:gtm:monitor:http", "properties": {"name": "web", "interval": 30}},
    ]);
    let monitor = json!({"name": "web", "fullPath": "/Store/shop/web", "interval": 30});
    let other = json!({"name": "web", "fullPath": "/Store/web", "interval": 5});
    let unreadable = || {
        let message =
            "Failed to get application service resources: server returned error status: 400";
        answered("GET", SHOP, 404, &json!({"code": 404, "message": message}))
    };
    let direct = || vec![Step::json("GET", MONITOR, &monitor)];
    let hidden = || {
        vec![
            answered(
                "GET",
                MONITOR,
                404,
                &json!({"code": 404, "message": "not found"}),
            ),
            Step::json("GET", MONITORS, &json!({"items": [other, monitor]})),
        ]
    };
    let objects: [&dyn Fn() -> Vec<Step>; 2] = [&direct, &hidden];
    for object in objects {
        let holds = || {
            let mut steps = vec![unreadable(), list(&["/Store/shop"])];
            steps.extend(object());
            around(steps)
        };
        let applied = apply(
            vec![
                before_creation("Store"),
                vec![Step::json("POST", LIST, &request(&resources)).sending(request(&resources))],
                holds(),
            ],
            &create(&resources),
        )
        .unwrap();
        let comparison = applied.comparison.unwrap();
        assert!(comparison.incomplete && !comparison.is_confirmed());
        assert_eq!(
            (comparison.missing, comparison.unconfirmed),
            (vec![], vec![])
        );

        let mut request = Step::json("DELETE", SHOP, &json!(null));
        request.reply = Ok(Response::new(Vec::new()));
        let steps = vec![holds(), vec![request], absent()];
        let deleted = apply(steps, &delete(&resources)).unwrap();
        assert_eq!(deleted.comparison, None);
    }

    // Without a declaration, the driver does not know which objects to read.
    let script = Script::new(around(vec![unreadable()]));
    assert!(connected(&script).declared_application(&shop()).is_err());
}

#[test]
fn a_value_that_the_device_keeps_is_not_confirmed() {
    let before = json!([pool("web", "one")]);
    let after = json!([{"kind": "tm:ltm:pool", "properties": {"name": "web", "state": "up"}}]);
    for (description, doubts) in [("one", vec![("description", Doubt::Kept)]), ("", vec![])] {
        let applied = apply(
            vec![
                read(&[("web", "one", 2)]),
                vec![Step::json("PUT", SHOP, &request(&after)).sending(request(&after))],
                read(&[("web", description, 3)]),
            ],
            &replace(&before, &after),
        )
        .unwrap();
        let unconfirmed = applied.comparison.unwrap().unconfirmed;
        let found: Vec<_> = unconfirmed
            .iter()
            .map(|row| (row.property.as_str(), row.doubt))
            .collect();
        assert_eq!(found, doubts);
    }
}

#[test]
fn a_rehearsal_runs_the_write_path_in_memory() {
    let before = declaration(&json!([pool("web", "one")]));
    let after = declaration(&json!([pool("web", "two"), pool("api", "")]));
    let create = Plan::new(None, Some(before.clone())).unwrap();
    let replace = Plan::new(Some(before.clone()), Some(after)).unwrap();
    let device = Rehearsal::new(None);
    for (plan, action) in [
        (&create, Action::Create),
        (&replace, Action::Replace),
        (&replace.inverse().unwrap(), Action::Replace),
        (&create.inverse().unwrap(), Action::Delete),
    ] {
        assert!(device.check(plan).unwrap().is_ready());
        let applied = device.apply(plan).unwrap();
        assert_eq!(applied.action, action);
        assert_eq!(applied.device.member, "machineId:rehearsal");
        assert!(
            applied
                .comparison
                .is_none_or(|comparison| comparison.is_confirmed())
        );
    }
    let blocked = device.apply(&replace).unwrap_err();
    assert!(
        matches!(&blocked, ApplyError::Blocked { blockers, .. } if *blockers == [Blocker::Absent])
    );

    let holding = || Rehearsal::new(Some(before.clone()));
    let refused = holding().with_fault(Fault::Refuse).apply(&replace);
    assert!(matches!(refused, Err(ApplyError::Refused { .. })));
    let device = holding().with_fault(Fault::LoseResponse);
    let error = device.apply(&replace).unwrap_err();
    let ApplyError::Uncertain { observed, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(observed.as_ref().unwrap().resources.len(), 3);
    // The device made the change, so the same plan finds a different start.
    let changed = device.check(&replace).unwrap().comparison.unwrap();
    assert_eq!(changed.unconfirmed[0].doubt, Doubt::Different);
}

#[test]
fn the_driver_puts_a_secret_in_the_request_only() {
    let probe = |password: Value| {
        json!([{
            "kind": "tm:ltm:monitor:http",
            "properties": {"name": "web", "password": password},
        }])
    };
    let mut observed = application(&[]);
    observed["resources"].as_array_mut().unwrap().push(json!({
        "kind": "tm:ltm:monitor:http",
        "name": "/Store/shop/web",
        "properties": {"fullPath": "/Store/shop/web", "generation": 1, "password": "$M$x$y"},
    }));
    let sent = request(&probe(json!("not-a-real-value")));
    let script = Script::new(
        [
            before_creation("Store"),
            vec![Step::json("POST", LIST, &sent).sending(sent.clone())],
            around(vec![
                Step::json("GET", SHOP, &observed),
                Step::json(
                    "GET",
                    "/mgmt/tm/ltm/monitor/http/~Store~shop~web?expandSubcollections=true",
                    &json!({"name": "web", "fullPath": "/Store/shop/web", "password": "$M$x$z"}),
                ),
            ]),
        ]
        .into_iter()
        .flatten(),
    );
    let device = connected(&script)
        .with_secrets(|_: &bigip_model::secret::SecretLookup| {
            Ok(Some("not-a-real-value".to_owned().into()))
        })
        .with_test_writes();
    let plan = create(&probe(json!({"secret": "checkout-probe"})));
    let applied = device.apply_declared(&plan, true).unwrap();
    assert!(script.0.borrow().is_empty());
    let comparison = applied.comparison.unwrap();
    assert_eq!(comparison.missing, []);
    let doubts: Vec<_> = comparison
        .unconfirmed
        .iter()
        .map(|found| (found.property.as_str(), found.doubt))
        .collect();
    assert_eq!(doubts, [("password", Doubt::NotReported)]);
}

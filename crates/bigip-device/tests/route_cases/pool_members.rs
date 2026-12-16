// SPDX-License-Identifier: MIT

use bigip_device::{
    api::{Api, Class},
    appliance::Appliance,
    managed::ReadDriver,
};
use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use serde_json::{Value, json};

use super::{Script, Step, local_device};

const POOL: &str = "/Tenant/Apps/backend";
const MEMBERS: &str = "/mgmt/tm/ltm/pool/~Tenant~Apps~backend/members";
const NEXT: &str = "/mgmt/tm/ltm/pool/~Tenant~Apps~backend/members?$skip=1";
const KIND: &str = "tm:ltm:pool:members:memberscollectionstate";

fn id() -> ObjectId {
    ObjectId {
        authority: "site".into(),
        partition: "Tenant".into(),
        kind: Kind::Pool,
        name: POOL.into(),
    }
}

fn member_page(
    path: &'static str,
    start: u64,
    total: u64,
    items: &Value,
    next: Option<&str>,
) -> Step {
    let count = items.as_array().unwrap().len();
    let mut body = json!({
        "kind": KIND, "startIndex": start, "totalItems": total, "itemsPerPage": count, "items": items,
    });
    if let Some(next) = next {
        body["nextLink"] = json!(next);
    }
    Step::json("GET", path, &body)
}

#[test]
fn managed_pool_members_follow_verified_pages_and_preserve_unresolved_endpoints() {
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([
                member_page(
                    MEMBERS,
                    1,
                    3,
                    &json!([{"fullPath":"/Tenant/Apps/front:0","address":"2001:db8::1%0"}]),
                    Some(NEXT),
                ),
                member_page(
                    NEXT,
                    2,
                    3,
                    &json!([
                        {"fullPath":"/Tenant/Apps/pending:443"},
                        {"fullPath":"/Common/192.0.2.10%7:443"}
                    ]),
                    None,
                ),
            ])
            .chain(local_device("east")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let observed = appliance
        .observe("machineId:east", &id(), &json!({"member_endpoints":null}))
        .unwrap();
    let Observation::Present {
        value,
        owner: None,
        restorable: false,
        ..
    } = observed
    else {
        panic!("unexpected pool observation: {observed:?}");
    };
    assert_eq!(
        value,
        json!({
            "member_endpoints":[
                {"name":"/Tenant/Apps/front:0","endpoint":"/Tenant/Apps/[2001:db8::1%0]:0"},
                {"name":"/Tenant/Apps/pending:443","endpoint":null},
                {"name":"/Common/192.0.2.10%7:443","endpoint":"/Common/192.0.2.10%7:443"}
            ]
        })
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn managed_pool_configured_endpoints_keep_explicit_route_domain_and_port() {
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([member_page(
                MEMBERS,
                1,
                1,
                &json!([
                    {"fullPath":"/Common/192.0.2.10%0:0"}
                ]),
                None,
            )])
            .chain(local_device("east")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    assert!(matches!(
        appliance.observe("machineId:east", &id(), &json!({"members":null})).unwrap(),
        Observation::Present { value, owner: None, restorable: false, .. }
            if value == json!({"members":["/Common/192.0.2.10%0:0"]})
    ));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn managed_pool_members_accept_a_full_reply_and_reject_a_partial_one() {
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([member_page(MEMBERS, 1, 0, &json!([]), None)])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([Step::json("GET", MEMBERS, &json!({"kind":KIND}))])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([Step::json(
                "GET",
                MEMBERS,
                &json!({"kind":KIND,"items":[{"fullPath":"/Tenant/Apps/front:0"}]}),
            )])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([Step::json(
                "GET",
                MEMBERS,
                &json!({"kind":KIND,"items":[],"totalItems":2}),
            )]),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let fields = json!({"member_endpoints":null});
    for members in [
        json!([]),
        json!([]),
        json!([{"name":"/Tenant/Apps/front:0","endpoint":null}]),
    ] {
        assert!(matches!(
            appliance.observe("machineId:east", &id(), &fields).unwrap(),
            Observation::Present { value, restorable: false, .. }
                if value == json!({"member_endpoints":members})
        ));
    }
    let error = appliance
        .observe("machineId:east", &id(), &fields)
        .unwrap_err();
    assert_eq!(error.class(), Some(Class::Unrecognised));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn managed_pool_members_reject_missing_and_duplicate_identities() {
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([member_page(
                MEMBERS,
                1,
                1,
                &json!([{"name":"only-short-name:443"}]),
                None,
            )])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([member_page(
                MEMBERS,
                1,
                2,
                &json!([
                    {"fullPath":"/Tenant/Apps/front:0"},
                    {"fullPath":"/Tenant/Apps/front:0"}
                ]),
                None,
            )])
            .chain(local_device("east")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    for _ in 0..2 {
        assert_eq!(
            appliance
                .observe("machineId:east", &id(), &json!({"members":null}))
                .unwrap(),
            Observation::Unknown
        );
    }
    assert!(script.0.borrow().is_empty());
}

const POOL_ROUTE: &str = "/mgmt/tm/ltm/pool/~Tenant~Apps~backend";

fn pool_monitor(generation: u64, expression: &str) -> Step {
    Step::json(
        "GET",
        POOL_ROUTE,
        &json!({
            "kind":"tm:ltm:pool:poolstate", "fullPath": POOL,
            "generation":generation, "monitor":expression,
        }),
    )
}

fn combined_pool_script(generation_after: u64, monitor_after: &str) -> Script {
    Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([pool_monitor(15, "min 1 of { /Common/tcp /Common/http }")])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([member_page(
                MEMBERS,
                1,
                1,
                &json!([{"fullPath":"/Tenant/Apps/front:0","address":"2001:db8::1%0"}]),
                None,
            )])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([pool_monitor(generation_after, monitor_after)])
            .chain(local_device("east")),
    )
}

#[test]
fn managed_pool_projects_members_with_rechecked_monitor_policy() {
    let script = combined_pool_script(15, "min 1 of { /Common/tcp /Common/http }");
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let observed = appliance
        .observe(
            "machineId:east",
            &id(),
            &json!({"member_endpoints":null, "monitor_policy":null}),
        )
        .unwrap();
    assert!(matches!(
        observed,
        Observation::Present { value, owner: None, restorable: false, .. }
            if value == json!({
                "member_endpoints":[{"name":"/Tenant/Apps/front:0","endpoint":"/Tenant/Apps/[2001:db8::1%0]:0"}],
                "monitor_policy":{"mode":"at_least","minimum":1,"monitors":["/Common/tcp","/Common/http"]},
            })
    ));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn managed_pool_discards_combined_read_if_the_monitor_revision_or_policy_changes() {
    for (generation, policy) in [
        (16, "min 1 of { /Common/tcp /Common/http }"),
        (15, "/Common/tcp"),
    ] {
        let script = combined_pool_script(generation, policy);
        let appliance = Appliance::connect(Api::new(&script)).unwrap();
        assert_eq!(
            appliance
                .observe(
                    "machineId:east",
                    &id(),
                    &json!({"member_endpoints":null, "monitor_policy":null}),
                )
                .unwrap(),
            Observation::Unknown,
        );
        assert!(script.0.borrow().is_empty());
    }
}

#[test]
fn managed_pool_rejects_an_unsupported_projection_before_reading() {
    let script = Script::new(local_device("east"));
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let fields = json!({"member_endpoints":null, "other":null});
    assert_eq!(
        appliance.observe("machineId:east", &id(), &fields).unwrap(),
        Observation::Unknown
    );
    assert!(script.0.borrow().is_empty());
}

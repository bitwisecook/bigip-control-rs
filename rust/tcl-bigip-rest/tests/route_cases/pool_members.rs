// SPDX-License-Identifier: MIT

use serde_json::{Value, json};
use tcl_bigip_rest::{
    api::{Api, Class},
    appliance::Appliance,
    lifecycle::{Kind, ObjectId, Observation},
    managed::ReadDriver,
};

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
fn managed_pool_members_distinguish_verified_empty_from_unqualified_collection() {
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([member_page(MEMBERS, 1, 0, &json!([]), None)])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([Step::json("GET", MEMBERS, &json!({"kind":KIND,"items":[]}))]),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let fields = json!({"member_endpoints":null});
    assert!(matches!(
        appliance.observe("machineId:east", &id(), &fields).unwrap(),
        Observation::Present { value, restorable: false, .. } if value == json!({"member_endpoints":[]})
    ));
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

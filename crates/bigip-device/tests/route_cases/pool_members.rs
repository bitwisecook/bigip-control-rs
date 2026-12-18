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
const ROUTE: &str = "/mgmt/tm/ltm/pool/~Tenant~Apps~backend?expandSubcollections=true";

fn id() -> ObjectId {
    ObjectId {
        authority: "site".into(),
        partition: "Tenant".into(),
        kind: Kind::Pool,
        name: POOL.into(),
    }
}

/// The reply to one read of the pool. `members` is the list of its members,
/// or `None` for a reply that leaves the list out.
fn pool(generation: u64, monitor: Option<&str>, members: Option<Value>) -> Value {
    let mut reply = json!({
        "kind": "tm:ltm:pool:poolstate", "fullPath": POOL, "generation": generation,
    });
    if let Some(monitor) = monitor {
        reply["monitor"] = json!(monitor);
    }
    if let Some(members) = members {
        let mut reference = json!({
            "link": "https://localhost/mgmt/tm/ltm/pool/~Tenant~Apps~backend/members",
            "isSubcollection": true,
        });
        // An expanded reply leaves out the items of an empty list.
        if members
            .as_array()
            .is_some_and(|members| !members.is_empty())
        {
            reference["items"] = members;
        }
        reply["membersReference"] = reference;
    }
    reply
}

fn read(reply: &Value) -> impl Iterator<Item = Step> {
    local_device("east")
        .into_iter()
        .chain([Step::json("GET", ROUTE, reply)])
        .chain(local_device("east"))
}

fn script(replies: &[Value]) -> Script {
    Script::new(
        local_device("east")
            .into_iter()
            .chain(replies.iter().flat_map(read)),
    )
}

fn present(observed: Observation) -> (String, Value) {
    let Observation::Present {
        revision,
        value,
        owner: None,
        restorable: false,
    } = observed
    else {
        panic!("unexpected pool observation: {observed:?}");
    };
    (revision, value)
}

#[test]
fn managed_pool_members_preserve_unresolved_endpoints() {
    let script = script(&[pool(
        3,
        None,
        Some(json!([
            {"fullPath":"/Tenant/Apps/front:0","address":"2001:db8::1%0"},
            {"fullPath":"/Tenant/Apps/pending:443"},
            {"fullPath":"/Common/192.0.2.10%7:443"}
        ])),
    )]);
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let observed = appliance
        .observe("machineId:east", &id(), &json!({"member_endpoints":null}))
        .unwrap();
    assert_eq!(
        present(observed).1,
        json!({
            "member_endpoints":[
                {"name":"/Common/192.0.2.10%7:443","endpoint":"/Common/192.0.2.10%7:443"},
                {"name":"/Tenant/Apps/front:0","endpoint":"/Tenant/Apps/[2001:db8::1%0]:0"},
                {"name":"/Tenant/Apps/pending:443","endpoint":null}
            ]
        })
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn managed_pool_configured_endpoints_keep_explicit_route_domain_and_port() {
    let script = script(&[pool(
        1,
        None,
        Some(json!([{"fullPath":"/Common/192.0.2.10%0:0"}])),
    )]);
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let observed = appliance
        .observe("machineId:east", &id(), &json!({"members":null}))
        .unwrap();
    assert_eq!(
        present(observed).1,
        json!({"members":["/Common/192.0.2.10%0:0"]})
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn managed_pool_members_tell_an_empty_list_from_a_missing_one() {
    // A reply of another kind fails before the second identity check.
    let wrong = json!({"kind":"tm:ltm:pool:members:memberscollectionstate","fullPath":POOL});
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(
                [pool(1, None, Some(json!([]))), pool(1, None, None)]
                    .iter()
                    .flat_map(read),
            )
            .chain(local_device("east"))
            .chain([Step::json("GET", ROUTE, &wrong)]),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let fields = json!({"member_endpoints":null});
    assert_eq!(
        present(appliance.observe("machineId:east", &id(), &fields).unwrap()).1,
        json!({"member_endpoints":[]})
    );
    assert_eq!(
        appliance.observe("machineId:east", &id(), &fields).unwrap(),
        Observation::Unknown
    );
    let error = appliance
        .observe("machineId:east", &id(), &fields)
        .unwrap_err();
    assert_eq!(error.class(), Some(Class::Unrecognised));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn managed_pool_members_reject_missing_and_duplicate_identities() {
    let script = script(&[
        pool(1, None, Some(json!([{"name":"only-short-name:443"}]))),
        pool(
            1,
            None,
            Some(json!([
                {"fullPath":"/Tenant/Apps/front:0"},
                {"fullPath":"/Tenant/Apps/front:0"}
            ])),
        ),
    ]);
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

#[test]
fn managed_pool_projects_members_and_monitor_policy_from_one_read() {
    let members = json!([{"fullPath":"/Tenant/Apps/front:0","address":"2001:db8::1%0"}]);
    let script = script(&[pool(
        15,
        Some("min 1 of { /Common/tcp /Common/http }"),
        Some(members),
    )]);
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let observed = appliance
        .observe(
            "machineId:east",
            &id(),
            &json!({"member_endpoints":null, "monitor_policy":null}),
        )
        .unwrap();
    assert_eq!(
        present(observed).1,
        json!({
            "member_endpoints":[{"name":"/Tenant/Apps/front:0","endpoint":"/Tenant/Apps/[2001:db8::1%0]:0"}],
            "monitor_policy":{"mode":"at_least","minimum":1,"monitors":["/Common/tcp","/Common/http"]},
        })
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn a_new_generation_or_member_list_gives_a_new_revision() {
    let one = json!([{"fullPath":"/Tenant/Apps/192.0.2.1:0","address":"192.0.2.1"}]);
    let two = json!([{"fullPath":"/Tenant/Apps/192.0.2.2:0","address":"192.0.2.2"}]);
    let script = script(&[
        pool(15, None, Some(one.clone())),
        pool(15, None, Some(one)),
        pool(16, None, Some(two.clone())),
        pool(15, None, Some(two)),
    ]);
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let revisions: Vec<_> = (0..4)
        .map(|_| {
            let observed = appliance.observe("machineId:east", &id(), &json!({"members":null}));
            present(observed.unwrap()).0
        })
        .collect();
    assert_eq!(revisions[0], revisions[1]);
    assert!(revisions[0].starts_with("machineId:east:21.1.0.1:0.0.26:15/"));
    assert_ne!(revisions[1], revisions[2]);
    assert_ne!(revisions[2], revisions[3]);
    assert_ne!(revisions[0], revisions[3]);
    assert!(script.0.borrow().is_empty());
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_device::{
    api::{Api, Class, DeviceIdentity},
    appliance::Appliance,
    managed::{ReadDriver, ReadShape, ReadValue},
    routes::{InspectMethod, PathError, RouteCatalogue},
    transport::Delivery,
};
use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use serde_json::json;

use super::{Script, Step, answered, local_device};

#[test]
fn the_catalog_covers_v21_and_keeps_each_profile_separate() {
    let catalog = RouteCatalogue::v21();
    assert_eq!(catalog.profiles.len(), 4);
    assert_eq!(
        catalog
            .endpoints()
            .iter()
            .filter(|row| row.has_v21_evidence())
            .count(),
        4847
    );
    let identity = DeviceIdentity {
        member: "fixture".into(),
        version: "21.1.0.1".into(),
        build: "0.0.26".into(),
    };
    assert_eq!(catalog.profiles_for(&identity).count(), 4);
    let unknown = DeviceIdentity {
        build: "other".into(),
        ..identity
    };
    assert_eq!(catalog.profiles_for(&unknown).count(), 0);
    for endpoint in catalog.endpoints() {
        let parameters = endpoint
            .path()
            .split('/')
            .filter(|part| part.starts_with(['{', '<']))
            .map(|_| "fixture")
            .collect::<Vec<_>>();
        let bound = endpoint
            .bind(&parameters)
            .unwrap_or_else(|error| panic!("{}: {error}", endpoint.path()));
        assert!(!bound.as_str().contains(['{', '<']));
    }
    let gtm = catalog.endpoint("/mgmt/tm/gtm/wideip").unwrap();
    assert_eq!(gtm.captures["ha"].options_status, Some(404));
    assert_eq!(gtm.captures["gtm-sync-only"].options_status, Some(200));
}

#[test]
fn bind_keys_and_queries_without_changing_the_request_target() {
    let catalog = RouteCatalogue::v21();
    let route = catalog
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}")
        .unwrap();
    let path = route
        .bind(&["/Common/app/pool", "/Common/2001:db8::1%7.443"])
        .unwrap();
    assert_eq!(
        path.with_query(&[("$select", "fullPath,generation"), ("name", "a&b")])
            .as_str(),
        "/mgmt/tm/ltm/pool/~Common~app~pool/members/~Common~2001%3Adb8%3A%3A1%257.443?%24select=fullPath%2Cgeneration&name=a%26b"
    );
    assert_eq!(
        route.bind(&["/Common/pool"]),
        Err(PathError::ParameterCount)
    );
    assert_eq!(
        route.bind(&["/Common/../pool", "x"]),
        Err(PathError::InvalidParameter)
    );
    assert_eq!(
        route.bind(&["//elsewhere/pool", "x"]),
        Err(PathError::InvalidParameter)
    );
}

#[test]
fn the_driver_preserves_native_options_status() {
    let path = "/mgmt/tm/gtm/wideip";
    let script = Script::new([answered("OPTIONS", path, 404, &json!({"code": 404}))]);
    let endpoint = RouteCatalogue::v21()
        .endpoint(path)
        .unwrap()
        .bind(&[])
        .unwrap();
    let response = Api::new(&script)
        .inspect_endpoint(&endpoint, InspectMethod::Options)
        .unwrap();
    assert_eq!(response.status(), 404);
    assert!(script.0.borrow().is_empty());
}

#[test]
fn the_adapter_paginates_and_stamps_a_collection() {
    let path = "/mgmt/tm/ltm/pool";
    let kind = "tm:ltm:pool:poolcollectionstate";
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([
                Step::json("GET", path, &json!({
                    "kind":kind,"startIndex":1,"itemsPerPage":1,"totalItems":2,
                    "items":[{"name":"first"}],"nextLink":"https://localhost/mgmt/tm/ltm/pool?$skip=1"
                })),
                Step::json("GET", "/mgmt/tm/ltm/pool?$skip=1", &json!({
                    "kind":kind,"startIndex":2,"itemsPerPage":1,"totalItems":2,
                    "items":[{"name":"second"}]
                })),
            ])
            .chain(local_device("east")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let endpoint = RouteCatalogue::v21()
        .endpoint(path)
        .unwrap()
        .bind(&[])
        .unwrap();
    let result = appliance
        .read_endpoint(&endpoint, ReadShape::Collection { kind })
        .unwrap();
    assert_eq!(result.device.member, "machineId:east");
    assert!(matches!(result.value, ReadValue::Collection(result) if result.items.len() == 2));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn the_adapter_rejects_an_error_envelope_inside_http_success() {
    let path = "/mgmt/tm/sys/log/ltm/stats";
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([Step::json(
                "GET",
                path,
                &json!({
                    "code":400,"apiError":26_214_401,"message":"01070822:3: Access Denied"
                }),
            )]),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let endpoint = RouteCatalogue::v21()
        .endpoint(path)
        .unwrap()
        .bind(&[])
        .unwrap();
    let error = appliance
        .read_endpoint(
            &endpoint,
            ReadShape::Document {
                kind: "tm:sys:log:logstats",
            },
        )
        .unwrap_err();
    assert_eq!(error.delivery(), Some(Delivery::Answered));
    assert_eq!(error.class(), Some(Class::Unrecognised));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn the_adapter_discards_a_successful_read_after_a_peer_change() {
    let path = "/mgmt/tm/ltm/rule/~Common~example";
    let kind = "tm:ltm:rule:rulestate";
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([Step::json(
                "GET",
                path,
                &json!({"kind":kind,"fullPath":"/Common/example"}),
            )])
            .chain(local_device("west")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let endpoint = RouteCatalogue::v21()
        .endpoint("/mgmt/tm/ltm/rule/{resource-id}")
        .unwrap()
        .bind(&["/Common/example"])
        .unwrap();
    let error = appliance
        .read_endpoint(
            &endpoint,
            ReadShape::Object {
                kind,
                full_path: "/Common/example",
                projected: false,
            },
        )
        .unwrap_err();
    assert!(matches!(
        error,
        bigip_device::managed::ReadError::Rest(bigip_device::appliance::Error::WrongDevice(_))
    ));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn bound_native_route_discards_a_response_after_a_peer_change() {
    let path = "/mgmt/tm/ltm/virtual";
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain([Step::json("GET", path, &json!({"items": []}))])
            .chain(local_device("west")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let endpoint = RouteCatalogue::v21()
        .endpoint(path)
        .unwrap()
        .bind(&[])
        .unwrap();
    let error = appliance
        .inspect_endpoint(&endpoint, InspectMethod::Get)
        .unwrap_err();
    assert!(matches!(
        error,
        bigip_device::managed::ReadError::Rest(bigip_device::appliance::Error::WrongDevice(_))
    ));
    assert!(script.0.borrow().is_empty());
}

#[test]
fn the_adapter_reads_an_unpaged_collection_without_claiming_completeness() {
    let path = "/mgmt/tm/ltm/pool/~Common~example/members";
    let kind = "tm:ltm:pool:members:memberscollectionstate";
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([Step::json(
                "GET",
                path,
                &json!({"kind":kind,"items":[{"name":"member"}]}),
            )])
            .chain(local_device("east")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let endpoint = RouteCatalogue::v21()
        .endpoint("/mgmt/tm/ltm/pool/{resource-id}/members")
        .unwrap()
        .bind(&["/Common/example"])
        .unwrap();
    let result = appliance
        .read_endpoint(&endpoint, ReadShape::CollectionPage { kind })
        .unwrap();
    assert!(
        matches!(result.value, ReadValue::Document(response) if response.body()["items"][0]["name"] == "member")
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn the_pool_adapter_normalises_the_captured_monitor_forms() {
    let path = "/mgmt/tm/ltm/pool/~Common~example?expandSubcollections=true";
    let native = |monitor: Option<&str>| {
        let mut value =
            json!({"kind":"tm:ltm:pool:poolstate","fullPath":"/Common/example","generation":7});
        if let Some(expression) = monitor {
            value["monitor"] = json!(expression);
        }
        Step::json("GET", path, &value)
    };
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([native(None)])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([native(Some("/Common/tcp and /Common/http"))])
            .chain(local_device("east")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let disabled = appliance
        .pool_monitor_policy("/Common/example")
        .unwrap()
        .unwrap();
    let id = ObjectId {
        authority: "site".into(),
        partition: "Common".into(),
        kind: Kind::Pool,
        name: "/Common/example".into(),
    };
    let observed = appliance
        .observe("machineId:east", &id, &json!({"monitor_policy": null}))
        .unwrap();
    assert_eq!(disabled.projection(), json!({"mode":"disabled"}));
    assert_eq!(
        observed,
        Observation::Present {
            revision: "machineId:east:21.1.0.1:0.0.26:7".into(),
            owner: None,
            value: json!({"monitor_policy":{"mode":"all_of","monitors":["/Common/tcp", "/Common/http"]}}),
            restorable: false,
        },
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn managed_virtual_and_tcp_monitor_reads_use_catalogued_projections() {
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([Step::json(
                "GET",
                "/mgmt/tm/ltm/virtual/~Common~checkout?expandSubcollections=true",
                &json!({
                    "kind":"tm:ltm:virtual:virtualstate","fullPath":"/Common/checkout","generation":8,
                    "destination":"/Common/192.0.2.10%0:443","pool":"/Common/checkout-backend"
                }),
            )])
            .chain(local_device("east"))
            .chain(local_device("east"))
            .chain([Step::json(
                "GET",
                "/mgmt/tm/ltm/monitor/tcp/~Common~checkout-tcp?expandSubcollections=true",
                &json!({"kind":"tm:ltm:monitor:tcp:tcpstate","fullPath":"/Common/checkout-tcp","generation":9,"interval":5,"timeout":16}),
            )])
            .chain(local_device("east")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let virtual_id = ObjectId {
        authority: "site".into(),
        partition: "Common".into(),
        kind: Kind::Virtual,
        name: "/Common/checkout".into(),
    };
    let monitor_id = ObjectId {
        kind: Kind::Monitor,
        name: "/Common/checkout-tcp".into(),
        ..virtual_id.clone()
    };
    let object = appliance
        .observe(
            "machineId:east",
            &virtual_id,
            &json!({"destination":null,"pool":null}),
        )
        .unwrap();
    assert!(
        matches!(&object, Observation::Present { value, owner: None, restorable: false, .. }
        if *value == json!({"destination":"/Common/192.0.2.10%0:443","pool":"/Common/checkout-backend"})),
        "{object:?}"
    );
    let monitor = appliance
        .observe(
            "machineId:east",
            &monitor_id,
            &json!({"interval":null,"timeout":null}),
        )
        .unwrap();
    assert!(
        matches!(monitor, Observation::Present { value, owner: None, restorable: false, .. }
        if value == json!({"interval":5,"timeout":16}))
    );
    assert!(script.0.borrow().is_empty());
}

#[test]
fn a_virtual_server_without_a_pool_or_irules_is_present() {
    let script = Script::new(
        local_device("east")
            .into_iter()
            .chain(local_device("east"))
            .chain([Step::json(
                "GET",
                "/mgmt/tm/ltm/virtual/~Common~idle?expandSubcollections=true",
                &json!({"kind":"tm:ltm:virtual:virtualstate","fullPath":"/Common/idle","generation":8}),
            )])
            .chain(local_device("east")),
    );
    let appliance = Appliance::connect(Api::new(&script)).unwrap();
    let id = ObjectId {
        authority: "site".into(),
        partition: "Common".into(),
        kind: Kind::Virtual,
        name: "/Common/idle".into(),
    };
    let fields = json!({"pool":null,"rule_paths":null});
    let object = appliance.observe("machineId:east", &id, &fields).unwrap();
    assert!(matches!(object, Observation::Present { value, .. }
        if value == json!({"pool":null,"rule_paths":[]})));
    assert!(script.0.borrow().is_empty());
}

mod catalogue_requests;

mod pool_members;

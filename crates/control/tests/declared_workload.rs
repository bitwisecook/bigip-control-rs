// SPDX-License-Identifier: MIT

use std::sync::{Arc, Mutex};

use bigip_control::application::declared::{ApplicationPath, Declaration};
use bigip_control::blocking::{Adaptor, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Adoption, Call, Class, ObjectRef, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const COLLECTION: &str = "/mgmt/shared/declarative/app-service";
const SHOP: &str = "/mgmt/shared/declarative/app-service/~P~shop";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Removal {
    #[default]
    Absent,
    Retained,
    Listed,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Replacement {
    #[default]
    Applied,
    Deferred,
}

#[derive(Default)]
struct Appliance {
    declaration: Option<Json>,
    methods: Vec<String>,
    lose_reply: bool,
    replacement: Replacement,
    removal: Removal,
    move_on_delete: bool,
    on_other_member: bool,
}

struct Exchange(Arc<Mutex<Appliance>>);

impl HttpExchange for Exchange {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let mut appliance = self.0.lock().unwrap();
        let reply = |status, body: Json| HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        };
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", SHOP) => Ok(appliance.declaration.as_ref().map_or_else(
                || reply(404, json!({"code": 404})),
                |document| reply(200, document.clone()),
            )),
            ("GET", COLLECTION) => Ok(reply(
                200,
                if appliance.declaration.is_some() || appliance.removal == Removal::Listed {
                    json!([{"name":"shop","partition":"P"}])
                } else {
                    json!([])
                },
            )),
            ("GET", "/mgmt/tm/cm/device") => Ok(reply(
                200,
                json!({"items":[{"selfDevice":true,"machineId":
                    if appliance.on_other_member { "other" } else { "fixture" }
                }]}),
            )),
            ("GET", "/mgmt/tm/sys/version") => Ok(reply(
                200,
                json!({"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.4"}, "Build":{"description":"0.0.3"}
                }}}}}),
            )),
            ("GET", "/mgmt/tm/ltm/pool/~P~shop~web?expandSubcollections=true") => {
                let properties =
                    &appliance.declaration.as_ref().unwrap()["resources"][0]["properties"];
                Ok(reply(200, properties.clone()))
            }
            (method @ ("POST" | "PUT"), path) if path == COLLECTION || path == SHOP => {
                assert_eq!(method == "POST", appliance.declaration.is_none());
                let mut document: Json = serde_json::from_slice(&request.body).unwrap();
                document["name"] = json!("/P/shop");
                document["resources"][0]["properties"]["fullPath"] = json!("/P/shop/web");
                if method == "POST" || appliance.replacement == Replacement::Applied {
                    appliance.declaration = Some(document);
                }
                appliance.methods.push(method.into());
                if appliance.lose_reply {
                    return Err(bigip_transport::lost_reply(
                        "fixture disconnected after write",
                    ));
                }
                Ok(reply(200, json!({})))
            }
            ("DELETE", SHOP) => {
                assert_eq!(request.body, [] as [u8; 0]);
                if appliance.removal != Removal::Retained {
                    appliance.declaration = None;
                }
                appliance.methods.push("DELETE".into());
                appliance.on_other_member = appliance.move_on_delete;
                if appliance.lose_reply {
                    return Err(bigip_transport::lost_reply(
                        "fixture disconnected after delete",
                    ));
                }
                Ok(reply(200, json!({})))
            }
            other => panic!("unexpected Declarative API request: {other:?}"),
        }
    }
}

#[test]
fn retirement_checks_readback_and_never_resends() {
    let path = ApplicationPath::new("P", "shop").unwrap();
    for (removal, lost) in [
        (Removal::Absent, false),
        (Removal::Absent, true),
        (Removal::Retained, false),
        (Removal::Listed, false),
    ] {
        let appliance = Arc::new(Mutex::new(Appliance {
            declaration: Some(json!({
                "name": "/P/shop", "partition": "P", "resources": [
                    {"kind": "tm:ltm:pool", "properties": {"fullPath": "/P/shop/web"}}
                ],
            })),
            removal,
            lose_reply: lost,
            ..Appliance::default()
        }));
        let rest = RestDriver::new(Connection::exchange(Exchange(Arc::clone(&appliance))));
        let adaptor = Adaptor::open([("edge", rest)], Providers::in_memory()).unwrap();
        let device = adaptor.device("edge").unwrap();
        let call = Call::new();

        assert!(device.declared_retirement(&path, " ", None).is_err());
        device
            .adopt(
                &call,
                &[ObjectRef::new("sys/app-service", "/P/shop")],
                &Adoption {
                    owner: "payments".into(),
                    managed: vec![],
                    actor: "engineer".into(),
                    approval: "fixture".into(),
                },
                None,
            )
            .unwrap();
        let mut wrong_owner = device.declared_retirement(&path, "other", None).unwrap();
        wrong_owner.load(&call).unwrap();
        assert_eq!(
            wrong_owner.qualify(&call).unwrap_err().problem().code,
            "bigip.ownership.other"
        );
        let mut tx = device
            .declared_retirement(&path, "payments", Some("retire-shop"))
            .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.qualify(&call).unwrap();
        assert_eq!(preview.units[0].writes, ["/P/shop"]);
        assert_eq!(preview.irreversible.len(), 1);
        assert!(tx.commit(&call).is_err());
        assert_eq!(appliance.lock().unwrap().methods, [] as [String; 0]);
        tx.accept_irreversible();
        let outcome = tx.commit(&call);
        let run = adaptor.run_for_request("retire-shop").unwrap();
        if removal == Removal::Absent {
            assert_eq!(outcome.unwrap().is_committed(), !lost);
            assert_eq!(run.outcome(&call).unwrap().is_committed(), !lost);
        } else {
            assert!(outcome.is_err());
            assert!(run.outcome(&call).is_err());
            assert_eq!(run.status().unwrap().state, "in-doubt");
        }
        assert_eq!(run.status().unwrap().attempts, 1);
        assert_eq!(appliance.lock().unwrap().methods, ["DELETE"]);

        if removal != Removal::Retained {
            let mut absent = device.declared_retirement(&path, "payments", None).unwrap();
            if removal == Removal::Listed {
                assert!(absent.load(&call).is_err());
            } else {
                absent.load(&call).unwrap();
                assert_eq!(absent.qualify(&call).unwrap().units.len(), 0);
            }
        }
    }
}

#[test]
fn retirement_recovery_requires_the_original_member_after_reopening_the_journal() {
    let path = ApplicationPath::new("P", "shop").unwrap();
    let appliance = Arc::new(Mutex::new(Appliance {
        declaration: Some(json!({
            "name": "/P/shop", "partition": "P", "resources": [
                {"kind": "tm:ltm:pool", "properties": {"fullPath": "/P/shop/web"}}
            ],
        })),
        move_on_delete: true,
        ..Appliance::default()
    }));
    let directory =
        std::env::temp_dir().join(format!("bigip-declared-retirement-{}", std::process::id()));
    let open = || {
        let rest = RestDriver::new(Connection::exchange(Exchange(Arc::clone(&appliance))));
        Adaptor::open([("edge", rest)], Providers::journal(&directory).unwrap()).unwrap()
    };
    let call = Call::new();
    {
        let adaptor = open();
        let device = adaptor.device("edge").unwrap();
        let mut tx = device
            .declared_retirement(&path, "payments", Some("retire-shop"))
            .unwrap();
        tx.load(&call).unwrap();
        tx.accept_irreversible();
        assert!(tx.commit(&call).is_err());
    }

    let adaptor = open();
    let run = adaptor.run_for_request("retire-shop").unwrap();
    assert!(run.outcome(&call).is_err());
    assert_eq!(run.status().unwrap().state, "in-doubt");
    // Either member reports absence. Only the original member can satisfy the readback.
    appliance.lock().unwrap().on_other_member = false;
    assert!(!run.outcome(&call).unwrap().is_committed());
    assert_eq!(run.status().unwrap().state, "satisfied");
    assert_eq!(run.status().unwrap().attempts, 1);
    assert_eq!(appliance.lock().unwrap().methods, ["DELETE"]);
    std::fs::remove_dir_all(&directory).unwrap();
}

fn declaration(description: &str) -> Declaration {
    Declaration::parse(
        &json!({"partition": "P", "name": "shop", "resources": [
            {"kind": "tm:ltm:pool", "properties": {"name": "web", "description": description}}
        ]})
        .to_string(),
    )
    .unwrap()
}

#[test]
fn deployment_creates_and_converges_through_the_checked_journal() {
    let appliance = Arc::new(Mutex::new(Appliance::default()));
    let rest = RestDriver::new(Connection::exchange(Exchange(Arc::clone(&appliance))));
    let adaptor = Adaptor::open([("edge", rest)], Providers::in_memory()).unwrap();
    let device = adaptor.device("edge").unwrap();
    let call = Call::new();

    let mut tx = device
        .declared_workload(&declaration("old"), "payments", Some("create-shop"))
        .unwrap();
    assert_eq!(appliance.lock().unwrap().methods, Vec::<String>::new());
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    assert_eq!(preview.units[0].writes, ["/P/shop"]);
    let outcome = tx.commit(&call).unwrap();
    assert!(outcome.is_committed());

    appliance.lock().unwrap().lose_reply = true;
    let mut tx = device
        .declared_workload(&declaration("new"), "payments", Some("update-shop"))
        .unwrap();
    tx.load(&call).unwrap();
    let outcome = tx.commit(&call).unwrap();
    assert!(
        !outcome.is_committed(),
        "readback alone cannot attribute the change"
    );
    let mut converged = device
        .declared_workload(&declaration("new"), "payments", None)
        .unwrap();
    converged.load(&call).unwrap();
    assert_eq!(converged.preview().units.len(), 0);
    assert_eq!(appliance.lock().unwrap().methods, ["POST", "PUT"]);
}

#[test]
fn lost_replacement_stays_in_doubt_while_a_declared_property_differs() {
    let appliance = Arc::new(Mutex::new(Appliance {
        replacement: Replacement::Deferred,
        ..Appliance::default()
    }));
    let directory =
        std::env::temp_dir().join(format!("bigip-declared-replacement-{}", std::process::id()));
    let open = || {
        let rest = RestDriver::new(Connection::exchange(Exchange(Arc::clone(&appliance))));
        Adaptor::open([("edge", rest)], Providers::journal(&directory).unwrap()).unwrap()
    };
    let call = Call::new();
    {
        let adaptor = open();
        let device = adaptor.device("edge").unwrap();
        let mut create = device
            .declared_workload(&declaration("old"), "payments", Some("create-shop"))
            .unwrap();
        create.load(&call).unwrap();
        assert!(create.commit(&call).unwrap().is_committed());

        appliance.lock().unwrap().lose_reply = true;
        let mut replace = device
            .declared_workload(&declaration("new"), "payments", Some("update-shop"))
            .unwrap();
        replace.load(&call).unwrap();
        assert!(replace.commit(&call).is_err());
    }

    let adaptor = open();
    let run = adaptor.run_for_request("update-shop").unwrap();
    assert!(run.outcome(&call).is_err());
    assert_eq!(run.status().unwrap().state, "in-doubt");

    // The device finishes the original request between two readback attempts.
    appliance.lock().unwrap().declaration.as_mut().unwrap()["resources"][0]["properties"]["description"] =
        json!("new");
    assert!(!run.outcome(&call).unwrap().is_committed());
    assert_eq!(run.status().unwrap().state, "satisfied");
    assert_eq!(run.status().unwrap().attempts, 1);
    assert_eq!(appliance.lock().unwrap().methods, ["POST", "PUT"]);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn workload_draft_and_baseline_refuse_protected_fields_without_disclosing_them() {
    let appliance = Arc::new(Mutex::new(Appliance {
        declaration: Some(json!({
            "name": "/P/shop", "partition": "P",
            "resources": [], "password": "fixture-protected-reply",
        })),
        ..Appliance::default()
    }));
    let rest = RestDriver::new(Connection::exchange(Exchange(Arc::clone(&appliance))));
    let adaptor = Adaptor::open([("edge", rest)], Providers::in_memory()).unwrap();
    let device = adaptor.device("edge").unwrap();

    let unsafe_document = Declaration::parse(
        r#"{"name":"shop","partition":"P","resources":[],"password":"fixture-protected-input"}"#,
    )
    .unwrap();
    let error = device
        .declared_workload(&unsafe_document, "payments", None)
        .unwrap_err();
    assert_eq!(error.problem().class, Class::Unsupported);
    assert!(!error.to_string().contains("fixture-protected-input"));

    let mut tx = device
        .declared_workload(&declaration("new"), "payments", None)
        .unwrap();
    let result = tx.load(&Call::new());
    assert!(!format!("{result:?} {:?}", tx.preview()).contains("fixture-protected-reply"));
    assert!(!tx.preview().is_ready());
    assert_eq!(appliance.lock().unwrap().methods, Vec::<String>::new());
}

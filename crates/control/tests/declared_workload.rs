// SPDX-License-Identifier: MIT

use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions, Unit};
use bigip_call::Native;
use bigip_control::application::declared::{ApplicationPath, Declaration};
use bigip_control::blocking::{Adaptor, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Adoption, Call, Class, Delivery, ObjectRef, Problem, RetryClass};
use bigip_execution::{FileStore, Store};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const COLLECTION: &str = "/mgmt/shared/declarative/app-service";
const SHOP: &str = "/mgmt/shared/declarative/app-service/~P~shop";
const POOL: &str = "/mgmt/tm/ltm/pool/~P~shop~web?expandSubcollections=true";
const DIAGNOSTIC_SENTINEL: &str = "synthetic-declared-readback-secret";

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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ReadbackFault {
    #[default]
    None,
    Application,
    Pool,
}

fn readback_error() -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.transport.failed",
        DIAGNOSTIC_SENTINEL,
    )
    .step(RetryClass::Read)
    .delivered(Delivery::Answered)
    .native(Native {
        status: Some(503),
        message_id: Some("01234567".into()),
        text: Some(DIAGNOSTIC_SENTINEL.into()),
        ..Native::default()
    })
    .caused_by(
        Problem::new(Class::Unavailable, "bigip.rest.503", DIAGNOSTIC_SENTINEL).native(Native {
            text: Some(DIAGNOSTIC_SENTINEL.into()),
            ..Native::default()
        }),
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum FixtureIdentity {
    #[default]
    Original,
    OtherMember,
    OtherBuild,
    Unreadable,
}

#[derive(Default)]
struct Appliance {
    declaration: Option<Json>,
    methods: Vec<String>,
    lose_reply: bool,
    replacement: Replacement,
    readback_fault: ReadbackFault,
    removal: Removal,
    move_on_delete: bool,
    on_other_member: bool,
    identity: FixtureIdentity,
    identity_after_application_read: Option<FixtureIdentity>,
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
            ("GET", SHOP)
                if appliance.readback_fault == ReadbackFault::Application
                    && appliance
                        .methods
                        .last()
                        .is_some_and(|method| method == "PUT") =>
            {
                Err(readback_error())
            }
            ("GET", SHOP) => {
                let response = appliance.declaration.as_ref().map_or_else(
                    || reply(404, json!({"code": 404})),
                    |document| reply(200, document.clone()),
                );
                if let Some(identity) = appliance.identity_after_application_read.take() {
                    appliance.identity = identity;
                }
                Ok(response)
            }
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
                    if appliance.on_other_member || appliance.identity == FixtureIdentity::OtherMember {
                        "other"
                    } else { "fixture" }
                }]}),
            )),
            ("GET", "/mgmt/tm/sys/version")
                if appliance.identity == FixtureIdentity::Unreadable =>
            {
                Err(readback_error())
            }
            ("GET", "/mgmt/tm/sys/version") => Ok(reply(
                200,
                json!({"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.4"}, "Build":{"description":
                        if appliance.identity == FixtureIdentity::OtherBuild { "0.0.4" } else { "0.0.3" }
                    }
                }}}}}),
            )),
            ("GET", POOL) if appliance.readback_fault == ReadbackFault::Pool => {
                Err(readback_error())
            }
            ("GET", POOL) => {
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
        readback_fault: ReadbackFault::Application,
        ..Appliance::default()
    }));
    let directory =
        std::env::temp_dir().join(format!("bigip-declared-replacement-{}", std::process::id()));
    let open = || {
        let rest = RestDriver::new(Connection::exchange(Exchange(Arc::clone(&appliance))));
        Adaptor::open([("edge", rest)], Providers::journal(&directory).unwrap()).unwrap()
    };
    let call = Call::new();
    let (run_id, unit) = {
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
        let preview = replace.preview();
        let unit = preview.units_for_execution()[0].clone();
        assert_identity_required_before_recording(&appliance, &unit, &call);
        let problem = replace.commit(&call).unwrap_err();
        let run = adaptor.run_for_request("update-shop").unwrap();
        assert_redacted_pending(&problem, &run, &directory);
        (run.id().to_owned(), unit)
    };

    appliance.lock().unwrap().readback_fault = ReadbackFault::Pool;
    let adaptor = open();
    let run = adaptor.run_for_request("update-shop").unwrap();
    assert_eq!(run.id(), run_id);
    let problem = run.outcome(&call).unwrap_err();
    assert_redacted_pending(&problem, &run, &directory);

    let store = FileStore::open(&directory).unwrap();
    let stored = store.get(run.id()).unwrap().unwrap();
    let receipt = Receipt::from_json(stored.attempts[0].receipt.as_ref().unwrap()).unwrap();
    let codec = RestCodec::new(Exchange(Arc::clone(&appliance)));
    let outcome = codec.resolve(&call, &unit, run.id(), "fixture-check", Some(&receipt));
    let Outcome::InDoubt { cause, .. } = outcome else {
        panic!("fixture readback error must leave the attempt in doubt");
    };
    assert!(!format!("{cause:?}").contains(DIAGNOSTIC_SENTINEL));
    assert_eq!(cause.class, Class::Unavailable);
    assert_eq!(cause.code, "bigip.transport.failed");
    assert_eq!(cause.delivery, Delivery::Answered);
    assert_eq!(cause.retry_class, Some(RetryClass::Read));
    assert_eq!(cause.retry, readback_error().retry);
    assert_eq!(cause.native.status, Some(503));
    assert_eq!(cause.native.message_id.as_deref(), Some("01234567"));
    assert_eq!(cause.cause.as_ref().unwrap().code, "bigip.rest.503");

    appliance.lock().unwrap().readback_fault = ReadbackFault::None;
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

fn assert_identity_required_before_recording(
    appliance: &Arc<Mutex<Appliance>>,
    unit: &Unit,
    call: &Call,
) {
    struct NoReceipt;
    impl Recorder for NoReceipt {
        fn receipt(&self, _: &str, _: &Receipt) -> Result<(), Problem> {
            panic!("a replacement without an appliance identity must not record a possible send");
        }
    }

    appliance.lock().unwrap().identity = FixtureIdentity::Unreadable;
    let codec = RestCodec::new(Exchange(Arc::clone(appliance)));
    let outcome = codec.submit(call, unit, "fixture", "preflight", &NoReceipt);
    let Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    } = outcome
    else {
        panic!("an unreadable appliance identity must prevent a replacement");
    };
    assert_eq!(cause.code, "bigip.transport.failed");
    assert!(!format!("{cause:?}").contains(DIAGNOSTIC_SENTINEL));
    let mut state = appliance.lock().unwrap();
    assert_eq!(state.methods, ["POST"]);
    state.identity = FixtureIdentity::Original;
}

fn assert_redacted_pending(
    error: &bigip_control::Error,
    run: &bigip_control::blocking::Run,
    directory: &std::path::Path,
) {
    assert_eq!(error.problem().code, "bigip.transport.failed");
    assert!(!format!("{error:?} {error}").contains(DIAGNOSTIC_SENTINEL));
    assert!(
        !bigip_control::record::record(error)
            .to_string()
            .contains(DIAGNOSTIC_SENTINEL)
    );
    let store = FileStore::open(directory).unwrap();
    let stored = store.get(run.id()).unwrap().unwrap();
    assert!(
        !serde_json::to_string(&stored)
            .unwrap()
            .contains(DIAGNOSTIC_SENTINEL)
    );
    let status = run.status().unwrap();
    assert_eq!(status.state, "in-doubt");
    assert_eq!(status.attempts, 1);
}

fn open_replacement(appliance: &Arc<Mutex<Appliance>>, directory: &std::path::Path) -> Adaptor {
    let driver = RestDriver::new(Connection::exchange(Exchange(Arc::clone(appliance))));
    Adaptor::open([("edge", driver)], Providers::journal(directory).unwrap()).unwrap()
}

fn lost_replacement(
    appliance: &Arc<Mutex<Appliance>>,
    directory: &std::path::Path,
    call: &Call,
) -> String {
    let open = open_replacement(appliance, directory);
    let device = open.device("edge").unwrap();
    let mut create = device
        .declared_workload(&declaration("old"), "payments", None)
        .unwrap();
    create.load(call).unwrap();
    assert!(create.commit(call).unwrap().is_committed());

    appliance.lock().unwrap().lose_reply = true;
    let mut replace = device
        .declared_workload(&declaration("new"), "payments", Some("update-shop"))
        .unwrap();
    replace.load(call).unwrap();
    assert!(replace.commit(call).is_err());
    let run = open.run_for_request("update-shop").unwrap();
    assert_eq!(run.status().unwrap().state, "in-doubt");
    let mut state = appliance.lock().unwrap();
    state.declaration.as_mut().unwrap()["resources"][0]["properties"]["description"] = json!("new");
    run.id().to_owned()
}

#[test]
fn replacement_recovers_only_on_its_original_member_and_build() {
    let appliance = Arc::new(Mutex::new(Appliance {
        replacement: Replacement::Deferred,
        ..Appliance::default()
    }));
    let directory = std::env::temp_dir().join(format!(
        "bigip-declared-put-identity-{}",
        std::process::id()
    ));
    let call = Call::new();
    let run_id = lost_replacement(&appliance, &directory, &call);
    let store = FileStore::open(&directory).unwrap();
    let pending = store.get(&run_id).unwrap().unwrap();
    assert_eq!(
        pending.attempts[0].receipt,
        Some(json!({
            "declaration": {"sent": true, "replacement_device": {
                "member": "machineId:fixture", "version": "21.1.0.4", "build": "0.0.3"
            }}
        }))
    );

    let adaptor = open_replacement(&appliance, &directory);
    let run = adaptor.run_for_request("update-shop").unwrap();
    assert_eq!(run.id(), run_id);
    for identity in [FixtureIdentity::OtherMember, FixtureIdentity::OtherBuild] {
        appliance.lock().unwrap().identity = identity;
        let error = run.outcome(&call).unwrap_err();
        assert_eq!(error.problem().code, "bigip.device.identity-changed");
        assert_eq!(run.status().unwrap().state, "in-doubt");
    }

    appliance.lock().unwrap().identity = FixtureIdentity::Unreadable;
    let error = run.outcome(&call).unwrap_err();
    assert_redacted_pending(&error, &run, &directory);

    {
        let mut state = appliance.lock().unwrap();
        state.identity = FixtureIdentity::Original;
        state.identity_after_application_read = Some(FixtureIdentity::OtherMember);
    }
    let error = run.outcome(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.device.identity-changed");
    assert_eq!(run.status().unwrap().state, "in-doubt");

    appliance.lock().unwrap().identity = FixtureIdentity::Original;
    assert!(!run.outcome(&call).unwrap().is_committed());
    assert_eq!(run.status().unwrap().state, "satisfied");
    assert_eq!(run.status().unwrap().attempts, 1);
    assert_eq!(appliance.lock().unwrap().methods, ["POST", "PUT"]);

    let mut settled = store.get(&run_id).unwrap().unwrap();
    settled.attempts[0].receipt = Some(json!({"declaration": {"sent": true}}));
    store.put(&settled).unwrap();
    drop((run, adaptor));
    appliance.lock().unwrap().identity = FixtureIdentity::Unreadable;
    let reopened = open_replacement(&appliance, &directory);
    let historical = reopened.run_for_request("update-shop").unwrap();
    assert!(!historical.outcome(&call).unwrap().is_committed());
    assert_eq!(historical.status().unwrap().state, "satisfied");
    assert_eq!(appliance.lock().unwrap().methods, ["POST", "PUT"]);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn replacement_keeps_missing_legacy_and_invalid_receipts_in_doubt() {
    let appliance = Arc::new(Mutex::new(Appliance {
        replacement: Replacement::Deferred,
        ..Appliance::default()
    }));
    let directory =
        std::env::temp_dir().join(format!("bigip-declared-put-legacy-{}", std::process::id()));
    let call = Call::new();
    let run_id = lost_replacement(&appliance, &directory, &call);
    let store = FileStore::open(&directory).unwrap();
    let mut pending = store.get(&run_id).unwrap().unwrap();

    for receipt in [
        None,
        Some(json!({"declaration": {"sent": true}})),
        Some(json!({"declaration": {"sent": true, "replacement_device": {"member": "fixture"}}})),
    ] {
        pending.attempts[0].receipt = receipt;
        store.put(&pending).unwrap();
        let adaptor = open_replacement(&appliance, &directory);
        let run = adaptor.run_for_request("update-shop").unwrap();
        let error = run.outcome(&call).unwrap_err();
        assert_eq!(error.problem().code, "bigip.commit.unknown");
        assert_eq!(run.status().unwrap().state, "in-doubt");
        assert_eq!(run.status().unwrap().attempts, 1);
        assert_eq!(appliance.lock().unwrap().methods, ["POST", "PUT"]);
    }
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

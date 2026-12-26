// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod unproven;

use std::sync::{Arc, Mutex, atomic::Ordering::SeqCst};

use bigip_control::baseline::onboarding::{Entry, Footprint, History, TaskId, TaskState};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const INFO: &str = "/mgmt/shared/declarative-onboarding/info";
const LATEST: &str = "/mgmt/shared/declarative-onboarding?statusCodes=experimental";
const INSPECT: &str = "/mgmt/shared/declarative-onboarding/inspect";
const CONFIG: &str = "/mgmt/shared/declarative-onboarding/config";
const ID: &str = "d7b29a78-374f-4d15-ae25-90e23bfc312c";
const TASK: &str = "/mgmt/shared/declarative-onboarding/task/d7b29a78-374f-4d15-ae25-90e23bfc312c";

type ScriptedReply = (&'static str, u16, Json);

#[derive(Clone)]
struct Exchange(Arc<Mutex<Vec<ScriptedReply>>>);

impl HttpExchange for Exchange {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let (path, status, body) = self.0.lock().unwrap().pop().expect("unexpected request");
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, path);
        assert_eq!(request.body, [] as [u8; 0]);
        let empty = body.is_null();
        Ok(HttpReply {
            status,
            headers: vec![],
            body: if empty {
                vec![]
            } else {
                serde_json::to_vec(&body).unwrap()
            },
        })
    }
}

fn fixture(replies: Vec<ScriptedReply>) -> (Device, Exchange) {
    let exchange = Exchange(Arc::new(Mutex::new(replies.into_iter().rev().collect())));
    let rest = RestDriver::new(Connection::exchange(exchange.clone()));
    let adaptor = Adaptor::open([("edge", Driver::from(rest))], Providers::in_memory()).unwrap();
    (adaptor.device("edge").unwrap(), exchange)
}

fn declaration(properties: Json) -> Json {
    let Json::Object(mut common) = properties else {
        panic!("expected tenant properties");
    };
    common.insert("class".into(), json!("Tenant"));
    json!({ "class": "Device", "schemaVersion": "1.9.0", "Common": common })
}

fn inspection(properties: Json) -> Json {
    json!([{
        "result": { "status": "OK", "code": 200 },
        "declaration": { "class": "DO", "declaration": declaration(properties) }
    }])
}

fn entry(name: &str, class: &str) -> Entry {
    Entry::Object {
        name: name.into(),
        class: class.into(),
    }
}

#[test]
fn a_device_without_the_extension_says_so() {
    let (device, _) = fixture(vec![(INFO, 404, Json::Null)]);
    let error = device.onboarding_extension(&Call::new()).unwrap_err();
    let problem = error.problem();
    assert_eq!(problem.class, Class::NotFound, "{problem:?}");
    assert!(problem.message.contains("not installed"), "{problem:?}");
}

#[test]
fn device_preview_includes_omitted_classes_entries_and_properties() {
    let (device, exchange) = fixture(vec![
        (
            INFO,
            200,
            json!([{ "version": "1.49.0", "schemaCurrent": "1.49.0", "schemaMinimum": "1.0.0" }]),
        ),
        (
            LATEST,
            200,
            json!({
                "result": { "status": "OK", "code": 200 },
                "declaration": declaration(json!({
                    "hostname": "edge.example.org",
                    "license": { "class": "License", "regKey": "fixture-licence" },
                    "oldVlan": { "class": "VLAN", "tag": 30 },
                    "provision": { "class": "Provision", "ltm": "nominal", "asm": "minimal" }
                }))
            }),
        ),
        (
            INSPECT,
            200,
            inspection(json!({
                "currentProvision": { "class": "Provision", "ltm": "nominal", "asm": "minimal" }
            })),
        ),
        (CONFIG, 404, json!({"message": "not found"})),
        (VLANS, 200, json!({"kind": "vlan"})),
        (SELF_IPS, 200, json!({"kind": "self"})),
        (ROUTES, 200, json!({"kind": "route"})),
        (TUNNELS, 200, tunnels(&[])),
        (MODULES, 200, json!({"kind": "provision"})),
    ]);
    let call = Call::new();
    let extension = device.onboarding_extension(&call).unwrap();
    assert_eq!(extension.version, "1.49.0");
    assert_eq!(extension.schema_current, "1.49.0");
    assert_eq!(extension.schema_minimum, "1.0.0");
    let plan = device
        .onboarding_preview(
            &call,
            &declaration(json!({
                "provision": { "class": "Provision", "ltm": "nominal" },
                "newVlan": { "class": "VLAN", "tag": 40 }
            })),
        )
        .unwrap();
    assert!(!plan.coverage_complete());
    assert_eq!(
        plan.known_classes,
        ["License", "Provision", "Tenant", "VLAN"]
            .map(str::to_owned)
            .into()
    );
    assert!(
        plan.observed
            .as_ref()
            .unwrap()
            .contains_key(&entry("currentProvision", "Provision"))
    );
    let debug = format!("{plan:?}");
    assert!(!debug.contains("fixture-licence"));
    assert!(!debug.contains("edge.example.org"));
    assert!(!plan.side_effects_known);
    assert_eq!(plan.side_effects, []);
    let restores = plan.possible_restores.unwrap();
    assert_eq!(restores[&Entry::Common], ["hostname".into()].into());
    assert_eq!(
        restores[&entry("license", "License")],
        ["regKey".into()].into()
    );
    assert_eq!(restores[&entry("oldVlan", "VLAN")], ["tag".into()].into());
    assert_eq!(
        restores[&entry("provision", "Provision")],
        ["asm".into()].into()
    );
    assert!(exchange.0.lock().unwrap().is_empty());
}

#[test]
fn a_wrong_type_stops_before_a_request() {
    let (device, _) = fixture(vec![]);
    let mut wrong = declaration(json!({
        "admin": { "class": "User", "userType": "regular", "password": ["fixture-word"] }
    }));
    wrong["async"] = true.into();
    let preview = device.onboarding_preview(&Call::new(), &wrong).unwrap_err();
    let deployment = device
        .onboarding_deployment(&wrong, document_token(), None)
        .err()
        .unwrap();
    for error in [preview, deployment] {
        let problem = error.problem();
        assert_eq!(problem.class, Class::Invalid, "{problem:?}");
        assert!(!format!("{problem:?}").contains("fixture-word"));
    }
}

#[test]
fn separates_an_explicit_empty_history_from_ambiguous_history() {
    let desired = json!({ "class": "Device", "schemaVersion": "1.9.0" });
    for (status, reply, history) in [
        (200, json!([]), History::Empty),
        (404, json!({ "message": "not found" }), History::Unknown),
        (
            200,
            json!({
                "result": { "status": "OK", "code": 200 },
                "declaration": {
                    "class": "Device", "schemaVersion": "1.9.0",
                    "controls": { "class": "Controls", "dryRun": true }
                }
            }),
            History::Unknown,
        ),
        (
            200,
            json!({ "result": { "status": "RUNNING", "code": 202 }, "declaration": desired }),
            History::Unknown,
        ),
        (
            200,
            json!({ "result": { "status": "ERROR", "code": 422 }, "declaration": desired }),
            History::Unknown,
        ),
        (
            200,
            json!({ "result": { "status": "OK", "code": 202 }, "declaration": desired }),
            History::Unknown,
        ),
    ] {
        let mut replies = vec![
            (LATEST, status, reply),
            (INSPECT, 200, inspection(json!({}))),
            (CONFIG, 200, json!([])),
        ];
        replies.extend(empty_device());
        let (device, _) = fixture(replies);
        let plan = device.onboarding_preview(&Call::new(), &desired).unwrap();
        assert_eq!(plan.previous, history);
        assert_eq!(plan.possible_restores.is_some(), history == History::Empty);
    }
}

#[test]
fn reads_only_the_named_task_on_the_bound_authority() {
    let (device, exchange) = fixture(vec![
        (
            TASK,
            200,
            json!([{
                "id": ID,
                "selfLink": "https://different.example/other-path",
                "result": { "status": "RUNNING", "code": 202 },
            }]),
        ),
        (
            TASK,
            200,
            json!({ "id": ID, "result": { "status": "OK", "code": 200 } }),
        ),
        (
            TASK,
            200,
            json!({ "id": ID, "result": { "status": "ERROR", "code": 422 } }),
        ),
        (
            TASK,
            500,
            json!({ "id": ID, "result": { "status": "ERROR", "code": 500 } }),
        ),
        (
            TASK,
            200,
            json!({ "id": ID, "result": { "status": "OK", "code": 202 } }),
        ),
        (
            TASK,
            200,
            json!({ "id": "5117f67a-3eec-41ca-b501-54c66112ceb2", "result": { "status": "OK", "code": 200 } }),
        ),
    ]);
    let id = TaskId::parse(&ID.to_ascii_uppercase()).unwrap();
    assert!(TaskId::parse("../info").is_err());
    let call = Call::new();
    for (state, code) in [
        (TaskState::Running, 202),
        (TaskState::Succeeded, 200),
        (TaskState::Failed, 422),
        (TaskState::Failed, 500),
        (TaskState::Unknown, 202),
    ] {
        let task = device.onboarding_task(&call, &id).unwrap();
        assert_eq!(task.id, id);
        assert_eq!(task.state, state);
        assert_eq!(task.result_code, Some(code));
    }
    let failure = device.onboarding_task(&call, &id).unwrap_err();
    assert_eq!(failure.problem().class, Class::Integrity);
    assert_eq!(failure.problem().delivery, Delivery::Answered);
    assert!(exchange.0.lock().unwrap().is_empty());
}

#[test]
fn errors_discard_declarations_and_native_text_before_returning() {
    let (device, _) = fixture(vec![(
        TASK,
        400,
        json!({
            "message": "wrong password fixture-password",
            "declaration": declaration(json!({ "license": { "regKey": "fixture-licence" } }))
        }),
    )]);
    let failure = device
        .onboarding_task(&Call::new(), &TaskId::parse(ID).unwrap())
        .unwrap_err();
    let problem = failure.problem();
    assert_eq!(problem.native.status, Some(400));
    assert_eq!(problem.code, "bigip.rest.400");
    assert_eq!(problem.delivery, Delivery::Answered);
    assert!(problem.native.text.is_none());
    assert!(problem.cause.is_none());
    assert!(!format!("{failure:?}").contains("fixture-"));
}

#[test]
fn task_http_failure_requires_an_exact_failed_task() {
    let other_id = "5117f67a-3eec-41ca-b501-54c66112ceb2";
    let id = TaskId::parse(ID).unwrap();
    let call = Call::new().retry(bigip_call::RetryPolicy::default().attempts(1));
    for unrelated in [
        json!({"code": 500, "message": "backend unavailable"}),
        json!({"id": other_id, "result": {"status": "ERROR", "code": 500}}),
        json!({"id": ID, "result": {"status": "OK", "code": 200}}),
        json!({"id": ID, "result": {"status": "ERROR", "code": 422}}),
    ] {
        let (device, _) = fixture(vec![(TASK, 500, unrelated)]);
        let failure = device.onboarding_task(&call, &id).unwrap_err();
        let problem = failure.problem();
        assert_eq!(problem.code, "bigip.rest.500");
        assert_eq!(problem.native.status, Some(500));
        assert!(problem.native.text.is_none());
    }
}

#[test]
fn remote_envelopes_and_remote_targets_are_rejected_before_reading() {
    let (device, _) = fixture(vec![]);
    for desired in [
        json!({ "class": "DO", "declaration": declaration(json!({})) }),
        json!({ "class": "Device", "schemaVersion": "1.9.0", "targetHost": "different.example" }),
    ] {
        let error = device
            .onboarding_preview(&Call::new(), &desired)
            .unwrap_err();
        assert_eq!(error.problem().class, Class::Invalid);
        assert_eq!(error.problem().delivery, Delivery::NotSent);
    }
}

#[test]
fn does_not_treat_failed_inspection_as_readback() {
    for code in [408, 412] {
        let mut replies = vec![
            (LATEST, 200, json!([])),
            (INSPECT, 200, failed_inspection(code)),
            (CONFIG, 200, json!([])),
        ];
        replies.extend(empty_device());
        let (device, _) = fixture(replies);
        let preview = device
            .onboarding_preview(&Call::new(), &declaration(json!({})))
            .unwrap();
        assert!(!format!("{preview:?}").contains("fixture"));
        let failure = preview.observed.unwrap_err();
        assert_eq!(failure.code, code);
        assert_eq!(
            failure.reasons,
            [
                "antiVirusProtection.hostname should match format \"hostname\"",
                "devices[0].addressTranslation should match format \"f5ip\"",
            ]
        );
        assert_eq!(preview.previous, History::Empty);
        assert_eq!(preview.possible_restores, Some(Footprint::new()));
    }
    // DO gives an unexpected error as a text, which can have a value.
    for (text, reason) in [
        (
            "01020036:3: The requested user (fixture-licence) was not found.",
            "BIG-IP message 01020036",
        ),
        ("tryUntil: max tries reached: fixture-licence", "try again"),
    ] {
        let failed = json!({"code": 500, "status": "ERROR", "message": "failed", "errors": [text]});
        let mut replies = vec![
            (LATEST, 200, json!([])),
            (INSPECT, 200, json!([{"id": 0, "result": failed}])),
            (CONFIG, 200, json!([])),
        ];
        replies.extend(empty_device());
        let (device, _) = fixture(replies);
        let preview = device
            .onboarding_preview(&Call::new(), &declaration(json!({})))
            .unwrap();
        let failure = preview.observed.unwrap_err();
        assert_eq!((failure.code, failure.reasons.len()), (500, 1));
        assert!(failure.reasons[0].contains(reason), "{failure}");
        assert!(!format!("{failure:?}").contains("fixture"));
    }
    // The account, a busy service or another server gives no DO result.
    for (http, reply) in [
        (200, failed_inspection(403)),
        (403, failed_inspection(403)),
        (412, failed_inspection(412)),
        (500, json!({"message": "fixture-licence"})),
        (200, json!([{"result": {"status": "OK", "code": 412}}])),
    ] {
        let (device, _) = fixture(vec![(LATEST, 200, json!([])), (INSPECT, http, reply)]);
        let failure = device
            .onboarding_preview(&Call::new(), &declaration(json!({})))
            .unwrap_err();
        assert_eq!(failure.problem().delivery, Delivery::Answered);
        assert!(!format!("{failure:?}").contains("fixture-licence"));
    }
}

/// The refusal of DO 1.47.0 (LAB-07), with both causes in one reply. Text that
/// starts with `fixture` stands for what must not show.
fn failed_inspection(code: u16) -> Json {
    let result = json!({
        "class": "Result",
        "code": code,
        "status": "ERROR",
        "message": "Precondition failed",
        "errors": [
            "Unable to verify declaration from existing state. fixture-licence",
            {
                "keyword": "format",
                "dataPath": ".declaration.Common['currentSecurityWaf'].antiVirusProtection.hostname",
                "schemaPath": "#/definitions/securityWaf/properties/antiVirusProtection/properties/hostname/format",
                "params": {"format": "hostname"},
                "message": "should match format \"hostname\""
            },
            {
                "keyword": "format",
                "dataPath": ".declaration.Common['fixture.server'].devices[0].addressTranslation",
                "schemaPath": "#/properties/addressTranslation/format",
                "params": {"format": "f5ip"},
                "message": "should match format \"f5ip\""
            },
            {
                "keyword": "additionalProperties",
                "dataPath": ".declaration.Common['fixture.server']",
                "params": {"additionalProperty": "fixture-property"},
                "message": "should NOT have additional properties"
            },
            {
                "keyword": "if",
                "dataPath": ".declaration.Common['fixture.server']",
                "schemaPath": "#/allOf/2/if",
                "params": {"failingKeyword": "then"},
                "message": "should match \"then\" schema"
            }
        ]
    });
    let mut reply = json!({
        "id": 0,
        "selfLink": "https://localhost/mgmt/shared/declarative-onboarding/inspect",
        "declaration": {"class": "DO", "declaration": {"fixture": "fixture-licence"}}
    });
    for key in ["code", "status", "message", "errors"] {
        reply[key] = result[key].clone();
    }
    reply["result"] = result;
    json!([reply])
}

#[test]
fn a_deployment_does_not_need_an_inspection() {
    use bigip_adaptor::{
        codec::rest::RestCodec,
        port::{Outcome, Proof, Transactions},
    };

    let baseline = |inspected: Option<u16>| {
        let mut replies = empty_baseline();
        if let Some(code) = inspected {
            let inspected = replies.iter_mut().find(|reply| reply.0 == INSPECT);
            *inspected.unwrap() = (INSPECT, 200, failed_inspection(code));
        }
        replies
    };
    // The second value is the inspection just before the send.
    for (first, second, sends) in [
        (Some(412), Some(412), true),
        (Some(412), None, false),
        (None, Some(412), false),
    ] {
        let document = deploy_document();
        let mut replies = baseline(first);
        replies.extend(baseline(second));
        if sends {
            replies.extend([
                (
                    TASK,
                    200,
                    json!({"id": ID, "result": {"status": "OK", "code": 200}}),
                ),
                (INSPECT, 200, failed_inspection(412)),
            ]);
        }
        let (device, exchange) = deploy_fixture(replies, false, document.clone());
        let call = Call::new();
        let mut transaction = device
            .onboarding_deployment(&document, document_token(), None)
            .unwrap();
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        unproven::check(&preview);
        let notes = &preview.irreversible[1..];
        assert_eq!(notes.len(), usize::from(first.is_some()));
        assert!(notes.iter().all(|note| {
            note.message
                .contains("could not inspect the device (result 412: antiVirus")
        }));
        let codec = RestCodec::with_secrets(Arc::clone(&exchange), document_resolver(document));
        let unit = &preview.units_for_execution()[0];
        let outcome = codec.submit(&call, unit, "run", "attempt", &NoJournal);
        assert!(!format!("{outcome:?}").contains("fixture-licence"));
        if sends {
            let Outcome::Committed { readback, .. } = outcome else {
                panic!("{outcome:?}");
            };
            let current = &readback.audit.unwrap().fields[0].current;
            assert!(
                current.starts_with("unknown: DO could not inspect"),
                "{current}"
            );
        } else {
            assert!(
                matches!(
                    outcome,
                    Outcome::NotCommitted {
                        proof: Proof::Stale,
                        ..
                    }
                ),
                "{outcome:?}"
            );
        }
        assert_eq!(exchange.posts.load(SeqCst), usize::from(sends));
        assert_eq!(exchange.reads.0.lock().unwrap().len(), 0);
    }
}

struct NoJournal;

impl bigip_adaptor::port::Recorder for NoJournal {
    fn receipt(&self, _: &str, _: &bigip_adaptor::port::Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

const TASKS: &str = "/mgmt/shared/declarative-onboarding/task";
const DEPLOY: &str = "/mgmt/shared/declarative-onboarding";

struct DeploymentExchange {
    reads: Exchange,
    document: Json,
    posts: std::sync::atomic::AtomicUsize,
    task_reads: std::sync::atomic::AtomicUsize,
    lose_post_reply: bool,
    /// Cancels the call when the task still runs.
    interrupt: std::sync::atomic::AtomicBool,
    member: Mutex<&'static str>,
}

impl HttpExchange for DeploymentExchange {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if request.method == "GET" {
            if request.path == TASK {
                self.task_reads.fetch_add(1, SeqCst);
            }
            let body = match request.path.as_str() {
                "/mgmt/tm/cm/device" => json!({
                    "items":[{"selfDevice":true,"machineId": *self.member.lock().unwrap()}]
                }),
                "/mgmt/tm/sys/version"
                    if self.reads.0.lock().unwrap().last().map(|reply| reply.0)
                        != Some("/mgmt/tm/sys/version") =>
                {
                    json!({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"},
                        "Build": {"description": "0.0.3"}
                    }}}}})
                }
                _ => {
                    let reply = self.reads.exchange(call, request)?;
                    let running = String::from_utf8_lossy(&reply.body).contains("RUNNING");
                    if running && self.interrupt.load(SeqCst) {
                        call.cancel();
                    }
                    return Ok(reply);
                }
            };
            return Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: serde_json::to_vec(&body).unwrap(),
            });
        }
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, DEPLOY);
        let submitted: Json = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(submitted, self.document);
        self.posts.fetch_add(1, SeqCst);
        if self.lose_post_reply {
            return Err(bigip_transport::lost_reply(
                "fixture disconnected after POST",
            ));
        }
        Ok(HttpReply {
            status: 202,
            headers: vec![],
            body: serde_json::to_vec(&json!({
                "id": ID,
                "result": {"status": "RUNNING", "code": 202},
                "declaration": submitted
            }))
            .unwrap(),
        })
    }

    fn protects_secrets(&self) -> bool {
        true
    }
}

/// The network objects and the modules of a device without any.
fn empty_device() -> [ScriptedReply; 5] {
    [
        (VLANS, 200, json!({"kind": "vlan"})),
        (SELF_IPS, 200, json!({"kind": "self"})),
        (ROUTES, 200, json!({"kind": "route"})),
        (TUNNELS, 200, tunnels(&[])),
        (MODULES, 200, json!({"kind": "provision"})),
    ]
}

fn empty_baseline() -> Vec<ScriptedReply> {
    let mut replies = vec![
        (
            INFO,
            200,
            json!({"version": "1.49.0", "schemaMinimum": "1.0.0", "schemaCurrent": "1.49.0"}),
        ),
        (LATEST, 200, json!([])),
        (TASKS, 200, json!([])),
        (INSPECT, 200, inspection(json!({}))),
        (CONFIG, 200, json!([])),
    ];
    replies.extend(empty_device());
    replies
}

fn deploy_document() -> Json {
    let mut document = declaration(json!({
        "license": {"class": "License", "regKey": "fixture-licence"}
    }));
    document["async"] = json!(true);
    document
}

fn document_token() -> bigip_control::secret::SecretToken {
    bigip_control::secret::SecretToken::new("do-document")
        .unwrap()
        .with_version("v1")
        .unwrap()
}

fn document_resolver(document: Json) -> Arc<dyn bigip_control::secret::SecretResolver> {
    use bigip_control::secret::SecretLookup;

    Arc::new(move |lookup: &SecretLookup| {
        assert_eq!(lookup.version.as_deref(), Some("v1"));
        Ok(Some(document.to_string().into()))
    })
}

fn deploy_fixture(
    replies: Vec<ScriptedReply>,
    lose_post_reply: bool,
    document: Json,
) -> (Device, Arc<DeploymentExchange>) {
    let exchange = deployment_exchange(replies, lose_post_reply, document.clone());
    let rest = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let adaptor = Adaptor::open(
        [("edge", Driver::from(rest))],
        Providers::in_memory().secrets(document_resolver(document)),
    )
    .unwrap();
    (adaptor.device("edge").unwrap(), exchange)
}

fn deployment_exchange(
    replies: Vec<ScriptedReply>,
    lose_post_reply: bool,
    document: Json,
) -> Arc<DeploymentExchange> {
    Arc::new(DeploymentExchange {
        reads: Exchange(Arc::new(Mutex::new(replies.into_iter().rev().collect()))),
        document,
        posts: std::sync::atomic::AtomicUsize::new(0),
        task_reads: std::sync::atomic::AtomicUsize::new(0),
        lose_post_reply,
        interrupt: true.into(),
        member: Mutex::new("local"),
    })
}

/// The reads of four baselines, of the task, and of the preview after it.
fn public_run_replies(document: &Json, observed: &Json) -> Vec<ScriptedReply> {
    let mut replies = (0..4).flat_map(|_| empty_baseline()).collect::<Vec<_>>();
    replies.extend([
        (
            TASK,
            200,
            json!({"id": ID, "result": {"status": "RUNNING", "code": 202}}),
        ),
        (
            TASK,
            200,
            json!({"id": ID, "result": {"status": "OK", "code": 200}}),
        ),
        (INSPECT, 200, observed.clone()),
        (
            LATEST,
            200,
            json!({
                "id": ID,
                "result": {"status": "OK", "code": 200},
                "declaration": document
            }),
        ),
        (INSPECT, 200, observed.clone()),
        (CONFIG, 200, json!([])),
    ]);
    replies.extend(empty_device());
    replies
}

#[test]
#[cfg_attr(not(fixture_do), ignore = "needs the DO deployment")]
fn qualified_deployment_settles_through_the_public_run_api_after_restart() {
    use bigip_execution::{FileStore, RunState, Store};

    let path = std::env::temp_dir().join(format!("bigip-do-public-run-{}", std::process::id()));
    let directory = FixtureDirectory(path);
    // Load the draft, qualify it, requalify at execution, and check again
    // after resolving the protected document.
    let mut document = deploy_document();
    document["Common"]["chunk3_ntp"] = json!({"class": "NTP", "timezone": "Etc/UTC"});
    document["Common"][STRINGS[2]] = json!({"class": "SnmpCommunity"});
    let observed = inspection(json!({
        "currentNTP": {"class": "NTP", "timezone": "Etc/UTC"},
        STRINGS[0]: {"class": "SnmpCommunity", "name": STRINGS[0]}
    }));
    let replies = public_run_replies(&document, &observed);
    let exchange = deployment_exchange(replies, false, document.clone());
    let open = |providers| {
        let driver = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
        Adaptor::open([("edge", Driver::from(driver))], providers).unwrap()
    };
    let adaptor = open(
        Providers::journal(&directory.0)
            .unwrap()
            .secrets(document_resolver(document.clone())),
    );
    let device = adaptor.device("edge").unwrap();
    let request = "do-public-run";
    let call = Call::new();
    let mut transaction = device
        .onboarding_deployment(&document, document_token(), Some(request))
        .unwrap();
    transaction.accept_irreversible();
    let run = transaction.submit(&call).unwrap();
    assert_eq!(exchange.posts.load(SeqCst), 0);
    let pending = run.outcome(&call).unwrap_err();
    assert_eq!(pending.problem().code, "bigip.commit.unknown");
    let call = Call::new();
    let id = run.id().to_owned();
    assert_eq!(exchange.posts.load(SeqCst), 1);
    drop((run, transaction, device, adaptor));

    let adaptor = open(Providers::journal(&directory.0).unwrap());
    let run = adaptor.run_for_request(request).unwrap();
    assert_eq!(run.id(), id);
    let store = FileStore::open(&directory.0).unwrap();
    let pending = store.get(&id).unwrap().unwrap();
    assert_eq!(pending.state, RunState::InDoubt);
    assert_eq!(
        pending.attempts[0].receipt.as_ref().unwrap()["onboarding"]["task"],
        ID
    );
    assert!(
        !serde_json::to_string(&pending)
            .unwrap()
            .contains("fixture-licence")
    );

    let outcome = run.outcome(&call).unwrap();
    assert!(outcome.is_committed());
    assert_eq!(outcome.audit().unwrap()["verdict"], "incomplete");
    assert_eq!(run.outcome(&call).unwrap().attempt(), outcome.attempt());
    let settled = store.get(&id).unwrap().unwrap();
    assert_eq!(settled.state, RunState::Committed);
    assert!(!serde_json::to_string(&settled).unwrap().contains("Etc/UTC"));
    directory.has_no_community();

    let device = adaptor.device("edge").unwrap();
    let preview = device
        .onboarding_preview(&call, &deploy_document())
        .unwrap();
    let History::Applied(owned) = preview.previous else {
        panic!("expected ownership from the stored DO declaration");
    };
    let ntp = entry("chunk3_ntp", "NTP");
    let timezone = std::collections::BTreeSet::from(["timezone".to_owned()]);
    assert_eq!(owned[&ntp], timezone);
    assert_eq!(
        preview.possible_restores.unwrap(),
        std::collections::BTreeMap::from([
            (ntp, timezone.clone()),
            (entry("hidden-1", "SnmpCommunity"), [].into())
        ])
    );
    let current = entry("currentNTP", "NTP");
    let observed = preview.observed.unwrap();
    assert_eq!(observed[&current], timezone);
    // Not the community of the earlier document.
    assert!(observed.contains_key(&entry("hidden-2", "SnmpCommunity")));
    assert_eq!(exchange.posts.load(SeqCst), 1);
    assert_eq!(exchange.reads.0.lock().unwrap().len(), 0);
}

/// A complete baseline after the later writer has settled its task.
fn settled_baseline(document: &Json, observed: &Json) -> Vec<ScriptedReply> {
    let mut replies = vec![
        (
            INFO,
            200,
            json!({"version": "1.49.0", "schemaMinimum": "1.0.0", "schemaCurrent": "1.49.0"}),
        ),
        (
            LATEST,
            200,
            json!({"id": ID, "result": {"status": "OK", "code": 200}, "declaration": document}),
        ),
        (INSPECT, 200, observed.clone()),
        (CONFIG, 200, json!([])),
    ];
    replies.extend(empty_device());
    replies
}

#[test]
#[cfg_attr(not(fixture_do), ignore = "needs the DO deployment")]
#[expect(
    clippy::too_many_lines,
    reason = "show both writers and the reopened journal in one trace"
)]
fn a_later_do_writer_settles_and_the_reopened_original_preview_is_stale() {
    use bigip_execution::{FileStore, RunState, Store, run_id};

    const ORIGINAL: &str = "do-original-writer";
    const LATER: &str = "do-later-writer";
    let directory = FixtureDirectory(
        std::env::temp_dir().join(format!("bigip-do-competing-{}", std::process::id())),
    );
    let document = |timezone: &str| {
        let mut document = declaration(json!({
            "chunk3_ntp": {"class": "NTP", "timezone": timezone}
        }));
        document["async"] = json!(true);
        document
    };
    let original = document("Europe/London");
    let later = document("Etc/UTC");
    let observed = inspection(json!({"currentNTP": {"class": "NTP", "timezone": "Etc/UTC"}}));
    let mut replies = empty_baseline();
    replies.extend(public_run_replies(&later, &observed));
    // Each restored submit loads and requalifies the saved preview.
    replies.extend((0..4).flat_map(|_| settled_baseline(&later, &observed)));
    let exchange = deployment_exchange(replies, false, later.clone());
    let open = |providers| {
        let driver = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
        Adaptor::open([("edge", Driver::from(driver))], providers).unwrap()
    };
    let call = Call::new();
    // Writer A saves its preview before writer B changes the device. Close its
    // adaptor to exercise the stored form across independent program owners.
    let stored = {
        let adaptor = open(Providers::journal(&directory.0).unwrap());
        let device = adaptor.device("edge").unwrap();
        let token = bigip_control::secret::SecretToken::new("do-original-document")
            .unwrap()
            .with_version("v1")
            .unwrap();
        let mut tx = device
            .onboarding_deployment(&original, token, Some(ORIGINAL))
            .unwrap();
        tx.load(&call).unwrap();
        tx.stored()
    };
    let stored: Json = serde_json::from_str(&stored.to_string()).unwrap();
    // The DO entry point binds an ownerless typed intent. The two writers
    // have distinct request IDs and immutable document references.
    assert!(stored["owner"].is_null());
    assert_eq!(stored["request_id"], ORIGINAL);
    assert!(!stored.to_string().contains("Europe/London"));
    assert_eq!(exchange.posts.load(SeqCst), 0);

    // Writer B opens the same durable journal and submits exactly once.
    let adaptor = open(
        Providers::journal(&directory.0)
            .unwrap()
            .secrets(document_resolver(later.clone())),
    );
    let device = adaptor.device("edge").unwrap();
    let mut tx = device
        .onboarding_deployment(&later, document_token(), Some(LATER))
        .unwrap();
    tx.accept_irreversible();
    let run = tx.submit(&call).unwrap();
    assert_eq!(exchange.posts.load(SeqCst), 0);
    assert_eq!(
        run.outcome(&call).unwrap_err().problem().code,
        "bigip.commit.unknown"
    );
    let later_id = run.id().to_owned();
    assert_eq!(later_id, run_id(LATER));
    assert_eq!(exchange.posts.load(SeqCst), 1);
    assert_eq!(exchange.task_reads.load(SeqCst), 1);
    drop((run, tx, device, adaptor));

    // Reopen without a document resolver: only the attributed task can settle.
    let adaptor = open(Providers::journal(&directory.0).unwrap());
    let store = FileStore::open(&directory.0).unwrap();
    let pending = store.get(&later_id).unwrap().unwrap();
    assert!(pending.owner.is_none());
    assert!(pending.typed_intent.is_some());
    assert_eq!(pending.request_id, LATER);
    assert_eq!(pending.authority, "edge");
    assert_eq!(pending.state, RunState::InDoubt);
    assert_eq!(pending.attempts.len(), 1);
    let receipt = &pending.attempts[0].receipt.as_ref().unwrap()["onboarding"];
    assert_eq!(receipt["task"], ID);
    assert_eq!(receipt["sent"], true);
    assert!(receipt["device"].is_object());
    assert!(receipt["before"].is_string());
    let run = adaptor.run_for_request(LATER).unwrap();
    assert_eq!(run.id(), later_id);
    let call = Call::new();
    assert!(run.outcome(&call).unwrap().is_committed());
    let settled = store.get(&later_id).unwrap().unwrap();
    assert_eq!(settled.state, RunState::Committed);
    assert_eq!(settled.owner, pending.owner);
    assert_eq!(settled.typed_intent, pending.typed_intent);
    assert_eq!(settled.attempts.len(), 1);
    assert_eq!(settled.attempts[0].id, pending.attempts[0].id);
    assert_eq!(settled.attempts[0].receipt, pending.attempts[0].receipt);
    assert!(!serde_json::to_string(&settled).unwrap().contains("Etc/UTC"));
    let preview = adaptor
        .device("edge")
        .unwrap()
        .onboarding_preview(&call, &original)
        .unwrap();
    let History::Applied(owned) = preview.previous else {
        panic!("expected the later writer's stored declaration");
    };
    assert_eq!(
        owned[&entry("chunk3_ntp", "NTP")],
        ["timezone".into()].into()
    );
    assert_eq!(exchange.task_reads.load(SeqCst), 2);
    drop((run, adaptor));

    // The old preview is refused on each reopen, before admission or a send.
    // Do not approve the fresh preview implicitly on a retry.
    for _ in 0..2 {
        // Qualification requires a protected-document resolver even when the
        // stale baseline will prevent its use.
        let resolver = Arc::new(|_: &bigip_control::secret::SecretLookup| {
            panic!("a stale preview must not resolve its document")
        });
        let adaptor = open(Providers::journal(&directory.0).unwrap().secrets(resolver));
        let device = adaptor.device("edge").unwrap();
        let mut tx = device.restore(&stored).unwrap();
        assert!(tx.owner().is_none());
        assert_eq!(tx.request_id(), ORIGINAL);
        tx.accept_irreversible();
        let error = tx.submit(&call).unwrap_err();
        assert_eq!(error.problem().class, Class::Stale, "{error:?}");
        assert_eq!(error.problem().code, "bigip.preview.changed");
        assert!(tx.run().is_none());
        assert!(store.get(&run_id(ORIGINAL)).unwrap().is_none());
        assert_eq!(exchange.posts.load(SeqCst), 1);
        assert_eq!(exchange.task_reads.load(SeqCst), 2);
    }
    assert_eq!(store.all().unwrap(), vec![settled]);
    assert!(exchange.reads.0.lock().unwrap().is_empty());
}

struct FixtureDirectory(std::path::PathBuf);

impl FixtureDirectory {
    fn has_no_community(&self) {
        for file in std::fs::read_dir(&self.0).unwrap() {
            let text = std::fs::read(file.unwrap().path()).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            assert!(!STRINGS.iter().any(|name| text.contains(name)), "{text}");
        }
    }
}

impl Drop for FixtureDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn deployment_preview_keeps_only_reviewed_scope_and_requires_live_evidence() {
    let document = deploy_document();
    let mut replies = empty_baseline();
    replies.push((
        "/mgmt/tm/sys/version",
        200,
        json!({
            "entries": { "version": { "nestedStats": { "entries": {
                "Version": { "description": "21.1.0.4" },
                "Build": { "description": "0.0.3" }
            }}}}
        }),
    ));
    let (device, exchange) = deploy_fixture(replies, false, document.clone());
    let call = Call::new();
    let mut transaction = device
        .onboarding_deployment(&document, document_token(), Some("baseline"))
        .unwrap();
    assert_eq!(transaction.preview().requirements.len(), 1);
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    unproven::check(&preview);
    let [unit] = preview.units_for_execution() else {
        panic!("wrong units: {preview:?}");
    };
    assert!(unit.device_wide());
    assert_eq!(preview.units[0].writes, ["device.DO.License"]);
    assert_eq!(preview.units[0].native, format!("POST {DEPLOY}"));
    assert_eq!(preview.irreversible.len(), 1);
    assert!(!transaction.stored().to_string().contains("fixture-licence"));
    transaction.accept_irreversible();
    if cfg!(not(fixture_do)) {
        let failure = transaction.submit(&call).unwrap_err();
        assert_eq!(failure.problem().code, "bigip.qualify.capability");
    }
    assert_eq!(exchange.posts.load(SeqCst), 0);
}

struct JournalReceipt<'a> {
    store: &'a dyn bigip_execution::Store,
    run: &'a str,
}

impl bigip_adaptor::port::Recorder for JournalReceipt<'_> {
    fn receipt(
        &self,
        attempt: &str,
        receipt: &bigip_adaptor::port::Receipt,
    ) -> Result<(), Problem> {
        let mut record = self.store.get(self.run)?.unwrap();
        assert_eq!(record.attempts[0].id, attempt);
        record.attempts[0].receipt = Some(receipt.to_json());
        self.store.put(&record)
    }
}

fn record_attempt(
    store: &dyn bigip_execution::Store,
    run: &str,
    unit: &bigip_adaptor::port::Unit,
) -> String {
    let mut record = store.get(run).unwrap().unwrap();
    let attempt = format!("{run}.1");
    record.attempts.push(bigip_execution::AttemptRecord {
        id: attempt.clone(),
        unit: unit.to_json(),
        receipt: None,
        revoked: false,
        index: 0,
    });
    store.put(&record).unwrap();
    attempt
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "show the complete journal trace for each recovery case"
)]
fn recovery_after_restart_uses_only_the_task_id_from_the_post_reply() {
    use bigip_adaptor::{
        Appliance, Bound, Writes,
        codec::rest::RestCodec,
        port::{Outcome, Transactions},
    };
    use bigip_execution::{Executor, FileStore, RunState, Store};

    #[derive(Debug, PartialEq, Eq)]
    enum Case {
        Waited,
        Success,
        LostPostReply,
        PeerChanged,
        LegacyReceipt,
        TaskFailed,
    }
    for case in [
        Case::Waited,
        Case::Success,
        Case::LostPostReply,
        Case::PeerChanged,
        Case::LegacyReceipt,
        Case::TaskFailed,
    ] {
        let lose_post_reply = case == Case::LostPostReply;
        let document = deploy_document();
        let mut replies = empty_baseline();
        replies.extend(empty_baseline());
        if !lose_post_reply {
            replies.push((
                TASK,
                200,
                json!({"id": ID, "result": {"status": "RUNNING", "code": 202}}),
            ));
            if case == Case::TaskFailed {
                replies.push((
                    TASK,
                    500,
                    json!({
                        "id": ID,
                        "result": {"status": "ERROR", "code": 500, "message": "fixture-licence"},
                    }),
                ));
                replies.push((LATEST, 200, json!([])));
            } else {
                replies.push((
                    TASK,
                    200,
                    json!({"id": ID, "result": {"status": "OK", "code": 200}}),
                ));
                replies.push((INSPECT, 200, inspection(json!({}))));
            }
        }
        let (device, exchange) = deploy_fixture(replies, lose_post_reply, document.clone());
        exchange.interrupt.store(case != Case::Waited, SeqCst);
        let call = Call::new();
        let mut transaction = device
            .onboarding_deployment(&document, document_token(), Some("recovery"))
            .unwrap();
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let unit = &preview.units_for_execution()[0];
        let codec = Arc::new(RestCodec::with_secrets(
            Arc::clone(&exchange),
            document_resolver(document),
        ));
        let appliance = Appliance::new(
            "edge",
            Bound::Codec(codec.clone()),
            Some(Writes {
                source: codec.clone(),
                transactions: codec.clone(),
            }),
        );
        let path = std::env::temp_dir().join(format!("bigip-do-{}-{case:?}", std::process::id()));
        let store = FileStore::open(&path).unwrap();
        let run = Executor::new(&store, &appliance)
            .admit(
                "recovery",
                &preview,
                &transaction.edits().cloned().collect::<Vec<_>>(),
            )
            .unwrap();
        let attempt = record_attempt(&store, &run.0, unit);
        // Exercise the actual codec without giving the fixture a live capability.
        let outcome = codec.submit(
            &call,
            unit,
            &run.0,
            &attempt,
            &JournalReceipt {
                store: &store,
                run: &run.0,
            },
        );
        assert_eq!(exchange.posts.load(SeqCst), 1);
        drop(store);
        if case == Case::Waited {
            assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
            assert_eq!(exchange.reads.0.lock().unwrap().len(), 0);
            std::fs::remove_dir_all(path).unwrap();
            continue;
        }
        assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");

        let reopened = FileStore::open(&path).unwrap();
        let mut record = reopened.get(&run.0).unwrap().unwrap();
        assert!(
            !serde_json::to_string(&record)
                .unwrap()
                .contains("fixture-licence")
        );
        let receipt = &record.attempts[0].receipt.as_ref().unwrap()["onboarding"];
        assert_eq!(receipt["sent"], true);
        assert_eq!(receipt["device"]["member"], "machineId:local");
        assert_eq!(receipt["device"]["version"], "21.1.0.4");
        assert_eq!(
            receipt["task"],
            if lose_post_reply {
                Json::Null
            } else {
                json!(ID)
            }
        );
        if case == Case::PeerChanged {
            *exchange.member.lock().unwrap() = "other";
        }
        if case == Case::LegacyReceipt {
            record.attempts[0].receipt.as_mut().unwrap()["onboarding"]
                .as_object_mut()
                .unwrap()
                .remove("device");
            reopened.put(&record).unwrap();
        }
        let recovered = Executor::new(&reopened, &appliance)
            .drive(&Call::new(), &run)
            .unwrap();
        if case == Case::Success {
            assert_eq!(recovered.state, RunState::Committed);
            assert_eq!(recovered.winner.as_deref(), Some(attempt.as_str()));
            assert_eq!(recovered.audit.unwrap()["verdict"], "incomplete");
        } else {
            assert_eq!(recovered.state, RunState::InDoubt);
            if case == Case::TaskFailed {
                let (code, message) = recovered.cause.unwrap();
                assert_eq!(code, "bigip.commit.unknown");
                assert_eq!(
                    message,
                    "the DO task failed and may have changed the device"
                );
            }
        }
        assert_eq!(exchange.posts.load(SeqCst), 1);
        assert_eq!(
            exchange.reads.0.lock().unwrap().len(),
            if matches!(case, Case::PeerChanged | Case::LegacyReceipt) {
                2
            } else {
                0
            }
        );
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn deployment_rechecks_scope_and_appliance_after_secret_resolution() {
    use bigip_adaptor::{
        codec::rest::RestCodec,
        port::{Outcome, Proof, Receipt, Recorder, Transactions},
    };

    struct Record;
    impl Recorder for Record {
        fn receipt(&self, _: &str, _: &Receipt) -> Result<(), Problem> {
            Ok(())
        }
    }

    for expected_code in [
        "bigip.preview.path",
        "bigip.device.identity-changed",
        "bigip.secret.invalid-value",
    ] {
        let mut document = deploy_document();
        if expected_code == "bigip.secret.invalid-value" {
            document["Common"]["probe"] = json!({"class": "User", "password": "hunter\\"});
        }
        let mut replacement = document.clone();
        if expected_code == "bigip.preview.path" {
            replacement["Common"]["vlan"] = json!({"class": "VLAN", "tag": 500});
        }
        let mut replies = empty_baseline();
        replies.extend(empty_baseline());
        let (device, exchange) = deploy_fixture(replies, false, replacement.clone());
        let call = Call::new();
        let mut transaction = device
            .onboarding_deployment(&document, document_token(), Some("changed-scope"))
            .unwrap();
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let unit = &preview.units_for_execution()[0];
        let read_document = document_resolver(replacement);
        let wire = Arc::clone(&exchange);
        let resolver = move |lookup: &bigip_control::secret::SecretLookup| {
            if expected_code == "bigip.device.identity-changed" {
                *wire.member.lock().unwrap() = "other";
            }
            read_document.resolve(lookup)
        };
        let codec = RestCodec::with_secrets(Arc::clone(&exchange), Arc::new(resolver));
        let outcome = codec.submit(&call, unit, "run", "attempt", &Record);
        let shown = format!("{outcome:?}");
        assert!(!shown.contains("hunter"));
        assert_eq!(
            shown.contains("/Common/probe/password"),
            expected_code == "bigip.secret.invalid-value"
        );
        assert!(matches!(
            outcome,
            Outcome::NotCommitted { proof: Proof::NotSent, cause }
                if cause.code == expected_code && cause.delivery == Delivery::NotSent
        ));
        assert_eq!(exchange.posts.load(SeqCst), 0);
        assert!(exchange.reads.0.lock().unwrap().is_empty());
    }
}

/// The case of LAB-07, in the form of DO 1.47.0. DO recorded the device
/// before another tool made a VLAN with a self IP and turned a module off.
fn recorded_device(vlans: Json) -> Vec<ScriptedReply> {
    let object = |name: &str, partition: &str| json!({"name": name, "partition": partition});
    let level = |name: &str, level: &str| json!({"name": name, "level": level});
    vec![
        (
            CONFIG,
            200,
            json!([{
                "id": "fixture-machine",
                "result": {"class": "Result", "code": 200, "status": "OK"},
                "parsed": true,
                "Common": {
                    "hostname": "fixture-host",
                    "Provision": {"ltm": "nominal", "pem": "minimum", "asm": "none"},
                    "VLAN": {"internal": {"tag": 10}, "removed": {"tag": 20}},
                    "SelfIp": {},
                    "Route": {}
                }
            }]),
        ),
        (VLANS, 200, vlans),
        (
            SELF_IPS,
            200,
            json!({"kind": "self", "items": [
                object("lab-self", "Common"), object("tenant-self", "tenant-a")
            ]}),
        ),
        (ROUTES, 200, json!({"kind": "route"})),
        (TUNNELS, 200, tunnels(&[])),
        (
            MODULES,
            200,
            json!({"items": [level("ltm", "nominal"), level("pem", "none"), level("asm", "none")]}),
        ),
    ]
}

const ADVISORY: &str = "/mgmt/tm/sys/db/ui.advisory.text";
const VLANS: &str = "/mgmt/tm/net/vlan";
const SELF_IPS: &str = "/mgmt/tm/net/self";
const TUNNELS: &str = "/mgmt/tm/net/tunnels/tunnel";
const ROUTES: &str = "/mgmt/tm/net/route";
const MODULES: &str = "/mgmt/tm/sys/provision";

/// BIG-IP has two tunnels of its own.
fn tunnels(names: &[&str]) -> Json {
    vlans(&[&["http-tunnel", "socks-tunnel"], names].concat())
}

fn vlans(names: &[&str]) -> Json {
    let items = names
        .iter()
        .map(|name| json!({"name": name, "partition": "Common"}))
        .collect::<Vec<_>>();
    json!({"items": items})
}

fn recorded_baseline(names: &[&str]) -> Vec<ScriptedReply> {
    let mut replies = empty_baseline();
    replies.truncate(4);
    replies.extend(recorded_device(vlans(names)));
    replies
}

fn advisory(objects: Json) -> Json {
    let mut document = declaration(objects);
    document["async"] = json!(true);
    document["Common"]["text"] = json!({"class": "DbVariables", "ui.advisory.text": "x"});
    document
}

/// The notes about effects outside the document.
fn notes(document: &Json, replies: Vec<ScriptedReply>) -> Vec<String> {
    let (device, exchange) = deploy_fixture(replies, false, document.clone());
    let mut transaction = device
        .onboarding_deployment(document, document_token(), None)
        .unwrap();
    transaction.load(&Call::new()).unwrap();
    let preview = transaction.preview();
    unproven::check(&preview);
    assert_eq!(exchange.reads.0.lock().unwrap().len(), 0);
    let notes = preview.irreversible[1..].iter();
    notes.map(|note| note.message.clone()).collect()
}

#[test]
fn the_preview_names_what_do_changes_outside_the_document() {
    let now = ["internal", "lab-vlan"];
    let [note] = &notes(&advisory(json!({})), recorded_baseline(&now))[..] else {
        panic!("expected one note");
    };
    assert_eq!(
        note,
        "DO deletes what the document leaves out of a class that it names, and puts back its \
         original configuration for the other classes, so it can \
         remove VLAN /Common/lab-vlan, create VLAN /Common/removed, \
         remove SelfIp /Common/lab-self, change module pem from none to minimum"
    );
    // The document names each object that is there.
    let named = advisory(json!({
        "lab-vlan": {"class": "VLAN", "tag": 30},
        "internal": {"class": "VLAN", "tag": 10},
        "removed": {"class": "VLAN", "tag": 20},
        "lab-self": {"class": "SelfIp", "vlan": "lab-vlan"},
        "modules": {"class": "Provision", "pem": "none", "ltm": "nominal"}
    }));
    assert_eq!(
        notes(&named, recorded_baseline(&now)),
        [""; 0].map(str::to_owned)
    );
}

/// The case of LAB-07 where DO tried to delete a recorded VLAN in use.
#[test]
fn a_document_with_one_vlan_can_remove_each_other_vlan() {
    let document = advisory(json!({"internal": {"class": "VLAN", "tag": 10}}));
    let now = ["internal", "in-use"];
    let mut first = empty_baseline();
    first[5] = (VLANS, 200, vlans(&now));
    let recorded = recorded_baseline(&["internal", "removed"]);
    let mut unknown = first.clone();
    unknown[4] = (CONFIG, 404, json!({"message": "not found"}));
    for (replies, effect) in [
        (first, "remove VLAN /Common/in-use"),
        // The record has this VLAN, and it does not count.
        (recorded, "remove VLAN /Common/removed, "),
        (unknown, "remove VLAN /Common/in-use"),
    ] {
        let notes = notes(&document, replies);
        let last = notes.last().unwrap();
        assert!(last.contains(effect), "{notes:?}");
        assert!(!last.contains("VLAN /Common/internal"), "{notes:?}");
        assert!(!last.contains("create"), "{notes:?}");
    }
}

#[test]
fn a_document_with_one_tunnel_or_trunk_names_the_others() {
    // The first deployment, so DO has no record.
    let base = |observed: Json| {
        let mut replies = empty_baseline();
        replies[3] = (INSPECT, 200, observed);
        replies[8] = (TUNNELS, 200, tunnels(&["old", "new"]));
        replies
    };
    let document = advisory(json!({
        "new": {"class": "Tunnel", "tunnelType": "vxlan"},
        "added": {"class": "Trunk"},
        "tenant": {"class": "RouteDomain", "id": 5}
    }));
    let trunk = inspection(json!({
        "uplink": {"class": "Trunk"},
        "rd0": {"class": "RouteDomain", "id": 0},
        "currentNTP": {"class": "NTP", "timezone": "Etc/UTC"}
    }));
    let [note] = &notes(&document, base(trunk))[..] else {
        panic!("expected one note");
    };
    assert!(
        note.ends_with("so it can remove Tunnel /Common/old, possibly remove Trunk /Common/uplink"),
        "{note}"
    );
    let notes = notes(&document, base(failed_inspection(412)));
    assert!(
        notes[0].contains("of the classes RouteDomain, Trunk, "),
        "{notes:?}"
    );
}

/// PEM has the level of the record, and DO turned it off in the lab.
#[test]
fn a_provision_class_turns_off_each_module_that_it_leaves_out() {
    let document = advisory(json!({"modules": {"class": "Provision", "ltm": "nominal"}}));
    let mut recorded = recorded_baseline(&["internal", "removed"]);
    let mut first = empty_baseline();
    for replies in [&mut recorded, &mut first] {
        let modules = json!({"items": [
            {"name": "ltm", "level": "nominal"}, {"name": "pem", "level": "minimum"},
            {"name": "asm", "level": "none"}
        ]});
        *replies.last_mut().unwrap() = (MODULES, 200, modules);
    }
    for replies in [recorded, first] {
        let notes = notes(&document, replies);
        let last = notes.last().unwrap();
        let change = "change module pem from minimum to none";
        assert!(last.ends_with(change), "{notes:?}");
        assert_eq!(last.matches("change module").count(), 1, "{notes:?}");
    }
}

/// The strings of the communities on the device, in the record and in the
/// document. Nothing that leaves the SDK has them.
const STRINGS: [&str; 3] = ["dummy-device", "dummy-record", "dummy-document"];

fn community_baseline() -> Vec<ScriptedReply> {
    let mut replies = recorded_baseline(&["internal", "removed"]);
    let community = json!({"class": "SnmpCommunity", "name": STRINGS[0]});
    replies[3] = (
        INSPECT,
        200,
        inspection(json!({STRINGS[0]: community, "both": community})),
    );
    replies[4].2[0]["Common"]["SnmpCommunity"] =
        json!({STRINGS[1]: {"name": STRINGS[1]}, "both": {}});
    replies
}

#[test]
fn communities_are_counted_and_their_strings_are_hidden() {
    let empty = advisory(json!({}));
    let named = advisory(json!({STRINGS[2]: {"class": "SnmpCommunity"}}));
    for (document, effects) in [
        (
            &empty,
            &[
                " remove 1 SnmpCommunity with a hidden name",
                " create 1 SnmpCommunity with a hidden name",
            ][..],
        ),
        (
            &named,
            &[
                " remove each SnmpCommunity that the document does not name (names are hidden; \
                 the device has 2, and the document names 1)",
            ],
        ),
    ] {
        let (device, _) = deploy_fixture(community_baseline(), false, document.clone());
        let mut transaction = device
            .onboarding_deployment(document, document_token(), None)
            .unwrap();
        transaction.load(&Call::new()).unwrap();
        let preview = transaction.preview();
        unproven::check(&preview);
        let note = &preview.irreversible[1].message;
        for effect in effects {
            assert!(note.contains(effect), "{note}");
        }
        assert!(!note.contains("possibly"), "{note}");
        let shown = format!("{preview:?}{}", transaction.stored());
        assert!(shown.contains("SnmpCommunity"));
        for text in STRINGS {
            assert!(!shown.contains(text), "{shown}");
        }
    }
}

#[test]
fn the_device_preview_hides_each_community() {
    use bigip_control::baseline::onboarding::SideEffect;

    let document = advisory(json!({STRINGS[2]: {"class": "SnmpCommunity"}}));
    let earlier = declaration(json!({STRINGS[1]: {"class": "SnmpCommunity"}}));
    let task = json!({"id": ID, "result": {"status": "OK", "code": 200}, "declaration": earlier});
    let mut replies = community_baseline();
    replies.drain(..2);
    replies[0] = (LATEST, 200, task);
    replies.push((ADVISORY, 200, json!({"name": "ui.advisory.text"})));
    let (device, _) = fixture(replies);
    let preview = device.onboarding_preview(&Call::new(), &document).unwrap();
    let other = SideEffect::OtherCommunities {
        device: 2,
        document: 1,
    };
    assert!(preview.side_effects.contains(&other), "{preview:?}");
    // The document leaves out the community of the earlier one.
    let restored = entry("hidden-2", "SnmpCommunity");
    assert!(
        preview
            .possible_restores
            .as_ref()
            .unwrap()
            .contains_key(&restored)
    );
    let shown = format!("{preview:?}");
    for text in STRINGS {
        assert!(!shown.contains(text), "{shown}");
    }
}

#[test]
fn an_unreadable_record_of_do_is_said_in_the_preview() {
    for (status, reply) in [
        (404, json!({"message": "not found"})),
        (200, json!([{"id": "a"}, {"id": "b"}])),
        (200, json!([{"id": "a", "Common": {"VLAN": {}}}])),
    ] {
        let mut replies = empty_baseline();
        replies[4] = (CONFIG, status, reply);
        let notes = notes(&advisory(json!({})), replies);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("is unknown"), "{notes:?}");
    }
}

#[test]
fn the_device_preview_gives_the_effects_as_values() {
    use bigip_control::baseline::onboarding::SideEffect;

    let mut replies = vec![
        (LATEST, 200, json!([])),
        (INSPECT, 200, failed_inspection(412)),
    ];
    replies.extend(recorded_device(vlans(&["internal", "removed", "lab-vlan"])));
    replies.push((ADVISORY, 200, json!({"name": "ui.advisory.text"})));
    let (device, _) = fixture(replies);
    let preview = device
        .onboarding_preview(&Call::new(), &advisory(json!({})))
        .unwrap();
    assert!(!format!("{preview:?}").contains("fixture-host"));
    assert!(preview.side_effects_known);
    let effects = preview.side_effects;
    assert_eq!(
        effects[0],
        SideEffect::Remove {
            class: "VLAN".into(),
            name: "lab-vlan".into()
        }
    );
    assert_eq!(effects.len(), 3);
}

#[test]
fn a_vlan_that_appears_after_the_preview_stops_the_deployment() {
    use bigip_adaptor::{
        codec::rest::RestCodec,
        port::{Outcome, Proof, Transactions},
    };

    let document = advisory(json!({}));
    let mut replies = recorded_baseline(&["internal", "removed"]);
    replies.extend(recorded_baseline(&["internal", "removed", "late"]));
    let (device, exchange) = deploy_fixture(replies, false, document.clone());
    let call = Call::new();
    let mut transaction = device
        .onboarding_deployment(&document, document_token(), None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let codec = RestCodec::with_secrets(Arc::clone(&exchange), document_resolver(document));
    let unit = &preview.units_for_execution()[0];
    let outcome = codec.submit(&call, unit, "run", "attempt", &NoJournal);
    assert!(
        matches!(
            outcome,
            Outcome::NotCommitted {
                proof: Proof::Stale,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(exchange.posts.load(SeqCst), 0);
}

#[test]
fn a_database_variable_with_a_wrong_value_stops_the_deployment() {
    use bigip_adaptor::{
        codec::rest::RestCodec,
        port::{Outcome, Proof, Transactions},
    };

    let color = "/mgmt/tm/sys/db/ui.advisory.color";
    let mut document = advisory(json!({}));
    document["Common"]["text"]["ui.advisory.color"] = json!("fixture-value");
    let checks = [
        (
            color,
            200,
            json!({"name": "ui.advisory.color", "valueRange": "blue green"}),
        ),
        (
            ADVISORY,
            200,
            json!({"name": "ui.advisory.text", "valueRange": "string"}),
        ),
    ];
    let mut replies = vec![
        (LATEST, 200, json!([])),
        (INSPECT, 200, inspection(json!({}))),
        (CONFIG, 200, json!([])),
    ];
    replies.extend(empty_device());
    replies.extend(checks.clone());
    let (device, _) = fixture(replies);
    let call = Call::new();
    let preview = device.onboarding_preview(&call, &document).unwrap();
    assert_eq!(preview.unknown_variables, [].into());
    let reason = "the device permits one of blue, green";
    let wrong = [("ui.advisory.color".into(), reason.into())];
    assert_eq!(preview.wrong_variables, wrong.into());

    let mut replies = empty_baseline();
    replies.extend(empty_baseline());
    replies.extend(checks);
    let (device, exchange) = deploy_fixture(replies, false, document.clone());
    let mut transaction = device
        .onboarding_deployment(&document, document_token(), None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let codec = RestCodec::with_secrets(Arc::clone(&exchange), document_resolver(document));
    let unit = &preview.units_for_execution()[0];
    let outcome = codec.submit(&call, unit, "run", "attempt", &NoJournal);
    let Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    } = outcome
    else {
        panic!("{outcome:?}");
    };
    assert!(cause.message.contains(reason), "{cause}");
    assert!(!cause.message.contains("fixture-value"));
    assert_eq!(exchange.posts.load(SeqCst), 0);
}

#[test]
fn a_database_variable_that_the_device_does_not_have_stops_the_deployment() {
    use bigip_adaptor::{
        codec::rest::RestCodec,
        port::{Outcome, Proof, Transactions},
    };

    let mut document = advisory(json!({}));
    document["Common"]["text"]["no.such/name"] = json!("fixture-value");
    let absent = "/mgmt/tm/sys/db/no.such%2Fname";
    let not_found = json!({"code": 404, "message": "01020036:3: was not found."});
    let checks = [
        (absent, 404, not_found),
        (ADVISORY, 200, json!({"name": "ui.advisory.text"})),
    ];
    let mut replies = vec![
        (LATEST, 200, json!([])),
        (INSPECT, 200, inspection(json!({}))),
        (CONFIG, 200, json!([])),
    ];
    replies.extend(empty_device());
    replies.extend(checks.clone());
    let (device, _) = fixture(replies);
    let call = Call::new();
    let preview = device.onboarding_preview(&call, &document).unwrap();
    assert_eq!(preview.unknown_variables, ["no.such/name".into()].into());

    let mut replies = empty_baseline();
    replies.extend(empty_baseline());
    replies.extend(checks);
    let (device, exchange) = deploy_fixture(replies, false, document.clone());
    let mut transaction = device
        .onboarding_deployment(&document, document_token(), None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let codec = RestCodec::with_secrets(Arc::clone(&exchange), document_resolver(document));
    let unit = &preview.units_for_execution()[0];
    let outcome = codec.submit(&call, unit, "run", "attempt", &NoJournal);
    let Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    } = outcome
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(cause.class, Class::Invalid);
    assert!(cause.message.contains("database variable no.such/name,"));
    assert_eq!(exchange.posts.load(SeqCst), 0);
    assert_eq!(exchange.reads.0.lock().unwrap().len(), 0);
}

/// While the REST service starts, its replies do not show that the device has no
/// such variable, or that DO has no history.
#[test]
fn a_service_that_starts_stops_the_preview() {
    let public = json!({"code": 404,
        "message": "Public URI path not registered: /tm/sys/db/ui.advisory.text"});
    let private = json!({"code": 404,
        "message": "URI path /mgmt/shared/x not registered.  Please verify URI is supported"});
    let call = Call::new().retry(bigip_call::RetryPolicy::default().attempts(1));
    let whole = || {
        let mut replies = vec![
            (LATEST, 200, json!([])),
            (INSPECT, 200, inspection(json!({}))),
            (CONFIG, 200, json!([])),
        ];
        replies.extend(empty_device());
        replies.push((ADVISORY, 200, json!({"name": "ui.advisory.text"})));
        replies
    };
    let last = whole().len() - 1;
    for (index, reply) in [(0, private.clone()), (2, private), (last, public)] {
        let mut replies = whole();
        replies.truncate(index + 1);
        replies[index].1 = 404;
        replies[index].2 = reply;
        let (device, exchange) = fixture(replies);
        let stopped = device.onboarding_preview(&call, &advisory(json!({})));
        let problem = stopped.unwrap_err();
        assert_eq!(problem.problem().class, Class::Unavailable, "{index}");
        assert_eq!(exchange.0.lock().unwrap().len(), 0, "{index}");
    }
}

/// The result of a task that DO refused, in the form of LAB-07.
fn failed_result(message: &str) -> Json {
    json!({
        "class": "Result", "code": 422, "status": "ERROR", "message": message,
        "errors": ["01070623:3: The vlan (/Common/secret-name) is referenced by one or more virtual servers."]
    })
}

const ROLLED_BACK: &str = "invalid config - rolled back";

/// The reads of a baseline whose last DO task has this result.
fn baseline_after(names: &[&str], result: &Json) -> Vec<ScriptedReply> {
    let mut replies = recorded_baseline(names);
    replies.remove(2);
    let declaration = advisory(json!({"failed": {"class": "NTP", "timezone": "Etc/UTC"}}));
    let task = json!({"id": ID, "result": result, "declaration": declaration});
    replies[1] = (LATEST, 200, task);
    replies
}

#[test]
fn a_deployment_that_do_rolled_back_is_refused_if_the_device_is_the_same() {
    use bigip_adaptor::{
        codec::rest::RestCodec,
        port::{Outcome, Transactions},
    };

    let before = ["internal", "removed"];
    let failed_rollback = "invalid config - rollback failed";
    for (message, after, refused, reads) in [
        (ROLLED_BACK, &before[..], true, true),
        (ROLLED_BACK, &before[..1], false, true),
        (failed_rollback, &before[..], false, false),
    ] {
        let document = advisory(json!({}));
        let result = failed_result(message);
        let mut replies = recorded_baseline(&before);
        replies.extend(recorded_baseline(&before));
        replies.push((ADVISORY, 200, json!({"name": "ui.advisory.text"})));
        // DO gives the code of the result as the HTTP status of the task.
        replies.push((TASK, 422, json!({"id": ID, "result": result})));
        if reads {
            replies.extend(baseline_after(after, &result));
        }
        if !refused {
            replies.push((LATEST, 200, json!({"id": ID, "result": result})));
        }
        let (device, exchange) = deploy_fixture(replies, false, document.clone());
        exchange.interrupt.store(false, SeqCst);
        let call = Call::new();
        let mut transaction = device
            .onboarding_deployment(&document, document_token(), None)
            .unwrap();
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let codec = RestCodec::with_secrets(Arc::clone(&exchange), document_resolver(document));
        let unit = &preview.units_for_execution()[0];
        let outcome = codec.submit(&call, unit, "run", "attempt", &NoJournal);
        assert!(!format!("{outcome:?}").contains("secret-name"));
        match outcome {
            Outcome::Refused { problem, .. } if refused => {
                assert_eq!(problem.code, "bigip.commit.failed");
                assert_eq!(problem.native.message_id.as_deref(), Some("01070623"));
                assert!(problem.message.contains("01070623"), "{problem:?}");
            }
            Outcome::InDoubt { receipt, .. } if !refused => {
                // A later check can still settle it.
                let stored = receipt.unwrap().to_json();
                assert!(stored["onboarding"]["before"].is_string());
            }
            other => panic!("{message}: {other:?}"),
        }
        assert_eq!(exchange.posts.load(SeqCst), 1);
        assert!(exchange.reads.0.lock().unwrap().is_empty());
    }
}

/// A run that an older version left in doubt after the refusal of LAB-07.
#[test]
fn a_later_success_settles_a_failed_deployment_and_frees_its_journal() {
    use bigip_adaptor::{Appliance, Bound, Writes, codec::rest::RestCodec, port::Transactions};
    use bigip_execution::{Executor, FileStore, RunState, Store};

    const LATER: &str = "7f0d6a52-93cb-4a0e-8f57-6a5b1c2d3e4f";
    let document = deploy_document();
    let failed = json!({"id": ID, "result": failed_result(ROLLED_BACK), "declaration": document});
    let later = json!({
        "id": LATER, "result": {"status": "OK", "code": 200}, "declaration": document
    });
    let mut replies = empty_baseline();
    replies.extend(empty_baseline());
    replies.push((
        TASK,
        200,
        json!({"id": ID, "result": {"status": "RUNNING", "code": 202}}),
    ));
    for latest in [&failed, &later] {
        replies.push((TASK, 422, failed.clone()));
        replies.push((LATEST, 200, latest.clone()));
    }
    replies.push((INFO, 404, json!({"message": "not found"})));
    let (device, exchange) = deploy_fixture(replies, false, document.clone());
    let call = Call::new();
    let mut transaction = device
        .onboarding_deployment(&document, document_token(), Some("older"))
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let codec = Arc::new(RestCodec::with_secrets(
        Arc::clone(&exchange),
        document_resolver(document),
    ));
    let writes = Writes {
        source: codec.clone(),
        transactions: codec.clone(),
    };
    let appliance = Appliance::new("edge", Bound::Codec(codec.clone()), Some(writes));
    let name = format!("bigip-do-superseded-{}", std::process::id());
    let directory = FixtureDirectory(std::env::temp_dir().join(name));
    let store = FileStore::open(&directory.0).unwrap();
    let executor = Executor::new(&store, &appliance);
    let edits = transaction.edits().cloned().collect::<Vec<_>>();
    let run = executor.admit("older", &preview, &edits).unwrap();
    let unit = &preview.units_for_execution()[0];
    let attempt = record_attempt(&store, &run.0, unit);
    let journal = JournalReceipt {
        store: &store,
        run: &run.0,
    };
    codec.submit(&call, unit, &run.0, &attempt, &journal);
    let mut record = store.get(&run.0).unwrap().unwrap();
    let receipt = &mut record.attempts[0].receipt.as_mut().unwrap()["onboarding"];
    assert_eq!(receipt["task"], ID);
    receipt.as_object_mut().unwrap().remove("before");
    store.put(&record).unwrap();

    let state = || executor.drive(&Call::new(), &run).unwrap();
    let doubtful = state();
    assert_eq!(doubtful.state, RunState::InDoubt);
    let next = executor.admit("next", &preview, &edits).unwrap();
    let held = executor.drive(&Call::new(), &next).unwrap_err();
    assert_eq!(held.code, "bigip.lock.held");

    let settled = state();
    assert_eq!(settled.state, RunState::LostRace);
    assert_eq!(settled.winner.as_deref(), Some(LATER));
    // The lock is free, so the next deployment goes on to read the device.
    let next = executor.drive(&Call::new(), &next).unwrap();
    assert_ne!(next.cause.unwrap().0, "bigip.lock.held");
    assert!(exchange.reads.0.lock().unwrap().is_empty());
    assert_eq!(exchange.posts.load(SeqCst), 1);
}

#[test]
fn a_failed_task_permits_the_next_preview_with_a_note() {
    let names = ["internal", "removed"];
    for (message, note) in [
        (ROLLED_BACK, "DO says that it rolled the change back"),
        ("failed", "DO does not say that it rolled the change back"),
    ] {
        let replies = baseline_after(&names, &failed_result(message));
        let notes = notes(&advisory(json!({})), replies);
        assert!(notes.iter().any(|text| text.contains(note)), "{notes:?}");
    }

    // A task that did not end can still change the device.
    let running =
        json!({"code": 202, "status": "ROLLING_BACK", "message": "invalid config - rolling back"});
    let mut replies = baseline_after(&names, &running);
    replies.truncate(2);
    let document = advisory(json!({}));
    let (device, _) = deploy_fixture(replies, false, document.clone());
    let mut transaction = device
        .onboarding_deployment(&document, document_token(), None)
        .unwrap();
    let refused = transaction.load(&Call::new()).unwrap_err();
    let refused = refused.problem();
    assert_eq!(refused.code, "bigip.preview.incomplete-baseline");
    assert!(refused.message.contains("still running"), "{refused:?}");
}

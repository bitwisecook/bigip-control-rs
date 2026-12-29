// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod unproven;

mod settled;

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::port::{Outcome, Receipt, Recorder, Transactions};
use bigip_control::application::iapps::{Name, ReviewedTemplate};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Change, Class, Problem, pool};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};
use settled::settle;

const SERVICE: &str = "/mgmt/tm/sys/application/service/~P~shop.app~shop";
const TEMPLATE: &str = "/mgmt/tm/sys/application/template/~P~web";

#[derive(Clone, Copy, PartialEq, Eq)]
enum WriteFault {
    None,
    LostReply,
    WrongAcknowledgement,
    MissingGeneration,
    InputsChanged,
    TemplateChanged,
    TemplateModified,
    PrerequisitesFailed,
    Refused,
    NoMessageId,
    /// The service goes on after a 400 without a reason.
    NoReason,
}

struct State {
    build: &'static str,
    script_limit: u64,
    exists: bool,
    lost_reply: bool,
    deletes: u32,
    creates: u32,
    patches: u32,
    revision: u64,
    template_revision: u64,
    input: &'static str,
    template_modified: bool,
    template_prerequisite_error: &'static str,
    patch_fault: WriteFault,
    create_fault: WriteFault,
}

impl State {
    fn service(&self) -> Json {
        json!({
            "fullPath": "/P/shop.app/shop",
            "generation": self.revision,
            "template": "/P/web",
            "strictUpdates": "enabled",
            "templateModified": if self.template_modified { "yes" } else { "no" },
            "templatePrerequisiteErrors": self.template_prerequisite_error,
            "variables": [{"name": "template_password", "value": self.input}],
        })
    }

    fn drift_after_acknowledgement(&mut self, fault: WriteFault) {
        match fault {
            WriteFault::InputsChanged => {
                self.revision += 1;
                self.input = "outside-writer-input";
            }
            WriteFault::TemplateChanged => self.template_revision += 1,
            WriteFault::TemplateModified => self.template_modified = true,
            WriteFault::PrerequisitesFailed => {
                self.template_prerequisite_error = "prerequisite echoed fixture-input";
            }
            _ => {}
        }
    }

    fn patch(&mut self, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert!(self.exists);
        let body: Json = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(
            body,
            json!({
                "executeAction": "definition",
                "variables": [{"name": "template_password", "value": "fixture-input"}],
            })
        );
        self.patches += 1;
        if let Some(refused) = refusal(self.patch_fault) {
            return Ok(refused);
        }
        self.revision += 1;
        self.input = "fixture-input";
        if self.patch_fault == WriteFault::LostReply {
            return Err(bigip_transport::lost_reply(
                "reply lost after updating template inputs",
            ));
        }
        let mut ack = self.service();
        if self.patch_fault == WriteFault::WrongAcknowledgement {
            ack["fullPath"] = json!("/P/other.app/other");
        }
        self.drift_after_acknowledgement(self.patch_fault);
        if self.patch_fault == WriteFault::NoReason {
            return Ok(no_reason());
        }
        Ok(reply(200, &ack))
    }
}

/// The device, and whether its REST service starts and has no paths yet.
struct Exchange(Mutex<State>, AtomicBool);

fn fixture(lost_reply: bool) -> (Device, Arc<Exchange>) {
    fixture_with(true, lost_reply)
}

fn fixture_with(exists: bool, lost_reply: bool) -> (Device, Arc<Exchange>) {
    let exchange = Arc::new(Exchange(
        Mutex::new(State {
            build: "0.0.3",
            script_limit: 300,
            exists,
            lost_reply,
            deletes: 0,
            creates: 0,
            patches: 0,
            revision: 7,
            template_revision: 5,
            input: "previous-input",
            template_modified: false,
            template_prerequisite_error: "",
            patch_fault: WriteFault::None,
            create_fault: WriteFault::None,
        }),
        AtomicBool::new(false),
    ));
    let driver = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let adaptor = Adaptor::open([("edge", Driver::from(driver))], Providers::in_memory()).unwrap();
    (adaptor.device("edge").unwrap(), exchange)
}

fn reply(status: u16, body: &Json) -> HttpReply {
    HttpReply {
        status,
        headers: vec![],
        body: serde_json::to_vec(body).unwrap(),
    }
}

/// A refusal that repeats an input, as a worst case.
fn refusal(fault: WriteFault) -> Option<HttpReply> {
    let message = match fault {
        WriteFault::Refused => {
            "01070734:3: Configuration error: the service (fixture-input) is not in the partition of its template\n    while executing fixture-script"
        }
        WriteFault::NoMessageId => "Found invalid content-type",
        _ => return None,
    };
    Some(reply(
        400,
        &json!({"code": 400, "message": message, "errorStack": []}),
    ))
}

fn no_reason() -> HttpReply {
    reply(
        400,
        &json!({
            "code": 400,
            "message": "remoteSender:192.0.2.1, method:POST ",
            "kind": ":resterrorresponse",
        }),
    )
}

impl HttpExchange for Exchange {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if let Some(reply) = bigip_transport_fixture::without_as3(request) {
            return Ok(reply);
        }
        let mut state = self.0.lock().unwrap();
        if self.1.load(SeqCst) {
            let path = request.path.trim_start_matches("/mgmt");
            let message = format!("Public URI path not registered: {path}");
            return Ok(reply(404, &json!({"code": 404, "message": message})));
        }
        let response = match (request.method.as_str(), request.path.as_str()) {
            ("GET", SERVICE) if !state.exists => reply(404, &json!({"message": "absent"})),
            ("GET", SERVICE) => reply(200, &state.service()),
            ("PATCH", SERVICE) => return state.patch(request),
            ("GET", TEMPLATE) => reply(
                200,
                &json!({
                    "fullPath": "/P/web",
                    "generation": state.template_revision,
                    "prerequisiteErrors": "",
                    "actions": [{"name": "definition", "implementation": "fixture-script"}],
                }),
            ),
            ("GET", path) if path.starts_with("/mgmt/tm/sys/scriptd") => reply(
                200,
                &json!({"kind": "tm:sys:scriptd:scriptdstate", "maxScriptRunTime": state.script_limit}),
            ),
            ("GET", "/mgmt/tm/sys/version") => reply(
                200,
                &json!({
                    "entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": state.build}
                    }}}}
                }),
            ),
            ("POST", "/mgmt/tm/sys/application/service") => {
                assert!(!state.exists);
                let body: Json = serde_json::from_slice(&request.body).unwrap();
                assert_eq!(body["name"], "shop");
                assert_eq!(body["partition"], "P");
                assert_eq!(body["template"], "/P/web");
                assert_eq!(body["strictUpdates"], "enabled");
                assert_eq!(body["variables"][0]["value"], "fixture-input");
                state.creates += 1;
                if let Some(refused) = refusal(state.create_fault) {
                    return Ok(refused);
                }
                state.exists = true;
                state.input = "fixture-input";
                if state.lost_reply {
                    return Err(bigip_transport::lost_reply(
                        "the reply went away after creation",
                    ));
                }
                let mut ack = state.service();
                if state.create_fault == WriteFault::WrongAcknowledgement {
                    ack["fullPath"] = json!("/P/other.app/other");
                }
                if state.create_fault == WriteFault::MissingGeneration {
                    ack.as_object_mut().unwrap().remove("generation");
                }
                let fault = state.create_fault;
                state.drift_after_acknowledgement(fault);
                if fault == WriteFault::NoReason {
                    return Ok(no_reason());
                }
                reply(200, &ack)
            }
            ("DELETE", SERVICE) => {
                assert!(state.exists);
                state.exists = false;
                state.deletes += 1;
                if state.lost_reply {
                    return Err(bigip_transport::lost_reply(
                        "the reply went away after deletion",
                    ));
                }
                reply(200, &json!({}))
            }
            ("GET", path) if path.starts_with("/mgmt/tm/ltm/pool/~P~shop.app~pool?") => reply(
                200,
                &json!({
                    "fullPath": "/P/shop.app/pool",
                    "generation": 8,
                    "appService": "/P/shop.app/shop",
                    "loadBalancingMode": "round-robin",
                    "membersReference": {"items": []}
                }),
            ),
            ("GET", "/mgmt/tm/sys/folder/~P") => reply(200, &json!({"fullPath": "/P"})),
            other => panic!("unexpected iApps request: {other:?}"),
        };
        Ok(response)
    }
    fn protects_secrets(&self) -> bool {
        true
    }
}

#[test]
fn service_and_template_inspection_expose_only_read_evidence() {
    let (device, _) = fixture(false);
    let call = Call::new();
    let service = device
        .iapp_service(&call, &Name::parse("/P/shop").unwrap())
        .unwrap()
        .unwrap();
    let template = device
        .iapp_template(&call, &Name::parse("/P/web").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(service.folder, "/P/shop.app");
    assert_eq!(service.strict_updates, Some(true));
    assert_eq!(service.template, template.path);
    assert_eq!(template.generation, Some(5));
    assert!(!service.coverage_complete());
    assert_protected_inputs_redacted(&format!("{service:?} {template:?}"));
    assert!(!format!("{template:?}").contains("fixture-script"));
    assert!(Name::parse("/P/../x").is_err());
}

#[test]
fn ordinary_native_edits_respect_the_engine_ownership_marker() {
    let (device, exchange) = fixture(false);
    let call = Call::new();
    let mut transaction = device.transaction(None);
    transaction.set(
        &pool("/P/shop.app/pool"),
        &["load-balancing-mode"],
        "ratio-member".into(),
    );
    transaction.load(&call).unwrap();
    let error = transaction.submit(&call).unwrap_err();
    assert_eq!(error.problem().class, Class::Conflict);
    assert_eq!(error.problem().code, "bigip.ownership.other");
    assert_eq!(exchange.0.lock().unwrap().deletes, 0);
}

#[test]
fn retirement_preview_names_the_folder_and_declines_live_qualification_without_evidence() {
    let (device, exchange) = fixture(false);
    exchange.0.lock().unwrap().build = "0.0.9";
    let call = Call::new();
    let mut transaction = device
        .iapp_retirement(&Name::parse("/P/shop").unwrap(), "payments", Some("retire"))
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    assert_eq!(preview.warnings, [], "a retirement has no inputs");
    unproven::check(&preview);
    assert_eq!(preview.units[0].writes, ["/P/shop.app", "/P/shop.app/shop"]);
    assert_eq!(preview.inverse()[0].change, Change::Irreversible);
    assert_protected_inputs_redacted(&transaction.stored().to_string());
    transaction.accept_irreversible();
    let failure = transaction.submit(&call).unwrap_err();
    assert_eq!(failure.problem().code, "bigip.qualify.capability");
    assert_eq!(exchange.0.lock().unwrap().deletes, 0);
}

#[derive(Default)]
struct Receipts(Mutex<Vec<Receipt>>);

impl Recorder for Receipts {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.0.lock().unwrap().push(receipt.clone());
        Ok(())
    }
}

#[test]
fn absence_cannot_attribute_a_lost_retirement_reply() {
    for lost_reply in [false, true] {
        let call = Call::new();
        let (device, exchange) = fixture(lost_reply);
        let name = Name::parse("/P/shop").unwrap();
        let mut transaction = device.iapp_retirement(&name, "payments", None).unwrap();
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        let submitted = codec.submit(&call, unit, "run", "attempt", &receipts);
        let receipt = receipts.0.lock().unwrap().last().cloned().unwrap();
        let receipt = Receipt::from_json(&receipt.to_json()).unwrap();
        let reopened = RestCodec::new(Arc::clone(&exchange));
        // The reply of a service that starts does not show the retirement.
        exchange.1.store(true, SeqCst);
        let early = reopened.resolve(&call, unit, "run", "attempt", Some(&receipt));
        assert!(matches!(early, Outcome::InDoubt { .. }), "{early:?}");
        let read = device.iapp_service(&call, &name).unwrap_err();
        assert_eq!(read.problem().class, Class::Unavailable);
        exchange.1.store(false, SeqCst);
        let recovered = reopened.resolve(&call, unit, "run", "attempt", Some(&receipt));
        for outcome in [submitted, recovered] {
            if lost_reply {
                assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
            } else {
                let Outcome::Committed { readback, .. } = outcome else {
                    panic!("unexpected outcome {outcome:?}");
                };
                assert_eq!(readback.audit.unwrap().verdict.as_str(), "incomplete");
            }
        }
        assert!(device.iapp_service(&call, &name).unwrap().is_none());
        assert_eq!(exchange.0.lock().unwrap().deletes, 1);
    }
}

fn assert_protected_inputs_redacted(evidence: &str) {
    for protected in [
        "fixture-input",
        "previous-input",
        "outside-writer-input",
        "template_password",
    ] {
        assert!(
            !evidence.contains(protected),
            "protected inputs appeared in iApp evidence"
        );
    }
}

fn parameter_resolver() -> Arc<dyn bigip_control::secret::SecretResolver> {
    use bigip_control::secret::SecretLookup;
    Arc::new(|lookup: &SecretLookup| {
        assert_eq!(lookup.version.as_deref(), Some("v1"));
        Ok(Some(
            json!({"variables": [{"name": "template_password", "value": "fixture-input"}]})
                .to_string()
                .into(),
        ))
    })
}

fn create(device: &Device, template_generation: u64) -> bigip_control::blocking::Transaction {
    create_from(device, "/P/web", template_generation)
}

fn create_from(
    device: &Device,
    template: &str,
    template_generation: u64,
) -> bigip_control::blocking::Transaction {
    let parameters = bigip_control::secret::SecretToken::new("iapp-input")
        .unwrap()
        .with_version("v1")
        .unwrap();
    device
        .iapp_creation(
            &Name::parse("/P/shop").unwrap(),
            &ReviewedTemplate {
                path: template.into(),
                generation: template_generation,
            },
            parameters,
            "payments",
            Some("create-iapp"),
        )
        .unwrap()
}

#[test]
fn protected_creation_checks_the_reviewed_template_and_persists_acknowledgement() {
    let call = Call::new();
    for (generation, fault) in [
        (5, WriteFault::None),
        (5, WriteFault::LostReply),
        (5, WriteFault::WrongAcknowledgement),
        (5, WriteFault::MissingGeneration),
        (5, WriteFault::InputsChanged),
        (5, WriteFault::TemplateChanged),
        (5, WriteFault::TemplateModified),
        (5, WriteFault::PrerequisitesFailed),
        (4, WriteFault::None),
    ] {
        let (device, exchange) = fixture_with(false, fault == WriteFault::LostReply);
        exchange.0.lock().unwrap().create_fault = fault;
        let mut transaction = create(&device, generation);
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        unproven::check(&preview);
        assert_eq!(preview.units[0].writes, ["/P/shop.app", "/P/shop.app/shop"]);
        assert_eq!(preview.warnings.len(), 1);
        assert!(
            preview.warnings[0]
                .message
                .contains("a double quote or a backslash")
        );
        assert_protected_inputs_redacted(&transaction.stored().to_string());
        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::with_secrets(Arc::clone(&exchange), parameter_resolver());
        let outcome = codec.submit(&call, unit, "run", "attempt", &receipts);
        if generation != 5 {
            assert!(
                matches!(outcome, Outcome::NotCommitted { cause, .. } if cause.class == Class::Stale)
            );
            assert_eq!(exchange.0.lock().unwrap().creates, 0);
            continue;
        }
        let receipt = receipts.0.lock().unwrap().last().cloned().unwrap();
        let restarted = RestCodec::new(Arc::clone(&exchange));
        let stored_receipt = receipt.to_json();
        assert_protected_inputs_redacted(&stored_receipt.to_string());
        let decoded = Receipt::from_json(&stored_receipt).unwrap();
        let recovered = restarted.resolve(&call, unit, "run", "attempt", Some(&decoded));
        for outcome in [outcome, recovered] {
            assert_protected_inputs_redacted(&format!("{outcome:?}"));
            if fault == WriteFault::None {
                let Outcome::Committed { readback, .. } = outcome else {
                    panic!("unexpected outcome {outcome:?}");
                };
                assert_eq!(readback.revision, Some(7));
                assert_eq!(readback.audit.unwrap().verdict.as_str(), "incomplete");
            } else {
                assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
            }
        }
        let legacy = Receipt::Iapp {
            sent: true,
            acknowledged: true,
        };
        let outcome = restarted.resolve(&call, unit, "run", "attempt", Some(&legacy));
        assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
        assert_eq!(exchange.0.lock().unwrap().creates, 1);
        let mut second = create(&device, generation);
        second.load(&call).unwrap();
        assert_eq!(second.preview().blockers[0].code, "bigip.preview.exists");
    }
}

#[test]
fn a_change_that_big_ip_refuses_is_not_applied_and_shows_why() {
    let call = Call::new();
    for (is_new, fault) in [
        (true, WriteFault::Refused),
        (true, WriteFault::NoMessageId),
        (false, WriteFault::Refused),
        (false, WriteFault::NoMessageId),
        (true, WriteFault::NoReason),
        (false, WriteFault::NoReason),
    ] {
        let (device, exchange) = fixture_with(!is_new, false);
        let mut transaction = if is_new {
            exchange.0.lock().unwrap().create_fault = fault;
            create(&device, 5)
        } else {
            exchange.0.lock().unwrap().patch_fault = fault;
            reconfigure(&device, 5)
        };
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let unit = &preview.units_for_execution()[0];
        let codec = RestCodec::with_secrets(Arc::clone(&exchange), parameter_resolver());
        let outcome = codec.submit(&call, unit, "run", "attempt", &Receipts::default());
        assert_protected_inputs_redacted(&format!("{outcome:?}"));
        if fault != WriteFault::Refused {
            assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
            continue;
        }
        let Outcome::Refused { problem, .. } = outcome else {
            panic!("unexpected outcome {outcome:?}");
        };
        assert_eq!(problem.native.message_id.as_deref(), Some("01070734"));
        let shown = problem.to_string();
        assert!(
            shown.contains("the service (<secret>) is not in the partition of its template"),
            "{shown}"
        );
        assert!(!shown.contains("fixture-script"), "{shown}");
    }
}

#[test]
fn a_service_outside_the_partition_of_its_template_stops_in_the_preview() {
    let (device, exchange) = fixture_with(false, false);
    for (template, is_refused) in [
        ("/Other/web", true),
        ("/Common/web", false),
        ("/P/web", false),
    ] {
        let mut transaction = create_from(&device, template, 5);
        transaction.load(&Call::new()).unwrap();
        let blockers = transaction.preview().blockers;
        let codes: Vec<_> = blockers.iter().map(|blocker| &*blocker.code).collect();
        assert_eq!(
            codes.contains(&"bigip.preview.path"),
            is_refused,
            "{template} {blockers:?}"
        );
    }
    assert_eq!(exchange.0.lock().unwrap().creates, 0);
}

fn reconfigure(device: &Device, template_generation: u64) -> bigip_control::blocking::Transaction {
    let parameters = bigip_control::secret::SecretToken::new("iapp-input")
        .unwrap()
        .with_version("v1")
        .unwrap();
    device
        .iapp_reconfiguration(
            &Name::parse("/P/shop").unwrap(),
            &ReviewedTemplate {
                path: "/P/web".into(),
                generation: template_generation,
            },
            parameters,
            "payments",
            Some("reconfigure-iapp"),
        )
        .unwrap()
}

#[test]
fn reconfiguration_needs_the_exact_acknowledged_generation_and_does_not_replay() {
    let call = Call::new();
    for fault in [
        WriteFault::None,
        WriteFault::LostReply,
        WriteFault::WrongAcknowledgement,
        WriteFault::InputsChanged,
        WriteFault::TemplateChanged,
        WriteFault::TemplateModified,
        WriteFault::PrerequisitesFailed,
    ] {
        let (device, exchange) = fixture(false);
        exchange.0.lock().unwrap().patch_fault = fault;
        let mut tx = reconfigure(&device, 5);
        tx.load(&call).unwrap();
        let stored = tx.stored().to_string();
        assert_protected_inputs_redacted(&stored);
        let preview = tx.preview();
        let [unit] = preview.units_for_execution() else {
            panic!("{preview:?}")
        };
        assert_eq!(unit.needs[0].operation, "reconfigure");
        assert_eq!(preview.inverse()[0].change, Change::Irreversible);
        let receipts = Receipts::default();
        let codec = RestCodec::with_secrets(Arc::clone(&exchange), parameter_resolver());
        let outcome = codec.submit(&call, unit, "run", "attempt", &receipts);
        let stored = receipts.0.lock().unwrap().last().unwrap().to_json();
        assert_protected_inputs_redacted(&stored.to_string());
        let receipt = Receipt::from_json(&stored).unwrap();
        let reopened = RestCodec::new(Arc::clone(&exchange));
        let recovered = reopened.resolve(&call, unit, "run", "attempt", Some(&receipt));
        for outcome in [outcome, recovered] {
            assert_protected_inputs_redacted(&format!("{outcome:?}"));
            if fault == WriteFault::None {
                let Outcome::Committed { readback, .. } = outcome else {
                    panic!("{outcome:?}")
                };
                assert_eq!(readback.revision, Some(8));
                assert_eq!(readback.audit.unwrap().verdict.as_str(), "incomplete");
            } else {
                assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
            }
        }
        assert_eq!(exchange.0.lock().unwrap().patches, 1);
    }
}

#[test]
fn reconfiguration_stops_before_patching_a_changed_service_or_template() {
    let call = Call::new();
    for service_changed in [true, false] {
        let (device, exchange) = fixture(false);
        let mut tx = reconfigure(&device, 5);
        tx.load(&call).unwrap();
        let preview = tx.preview();
        {
            let mut state = exchange.0.lock().unwrap();
            if service_changed {
                state.revision += 1;
                state.input = "outside-writer-input";
            } else {
                state.template_revision += 1;
            }
        }
        let receipts = Receipts::default();
        let codec = RestCodec::with_secrets(Arc::clone(&exchange), parameter_resolver());
        let outcome = codec.submit(
            &call,
            &preview.units_for_execution()[0],
            "run",
            "attempt",
            &receipts,
        );
        assert!(
            matches!(outcome, Outcome::NotCommitted { ref cause, .. } if cause.class == Class::Stale),
            "{outcome:?}"
        );
        assert_eq!(exchange.0.lock().unwrap().patches, 0);
        assert!(receipts.0.lock().unwrap().is_empty());
    }
    let (absent, exchange) = fixture_with(false, false);
    let mut tx = reconfigure(&absent, 5);
    tx.load(&call).unwrap();
    assert!(!tx.preview().is_ready());
    assert_eq!(exchange.0.lock().unwrap().patches, 0);
}

#[test]
fn tmsh_ownership_markers_also_block_native_changes() {
    use bigip_adaptor::{ReadPlan, codec::tmsh::read_text, normalise};
    use bigip_planner::{Edit, FieldPath, plan};

    let key = pool("/P/shop.app/pool");
    let read = ReadPlan {
        names: vec![key.clone()],
        ..ReadPlan::default()
    };
    let batch = read_text(
        "ltm pool /P/shop.app/pool {\n app-service /P/shop.app/shop\n load-balancing-mode round-robin\n}\n",
        "/",
        &read,
        "tmsh",
    );
    let observations = normalise("edge", &batch)
        .into_iter()
        .map(|object| (object.key.clone(), object))
        .collect();
    let edit = Edit::Set {
        key: key.clone(),
        path: FieldPath::new(["load-balancing-mode"]),
        value: "ratio-member".into(),
    };
    assert_eq!(
        plan(&observations, &[edit]).blockers[0].code,
        "bigip.ownership.other"
    );
    assert_eq!(
        plan(&observations, &[Edit::RequirePresent { key }]).blockers,
        []
    );
}

fn codec(exchange: &Arc<Exchange>) -> RestCodec<Arc<Exchange>> {
    RestCodec::with_secrets(Arc::clone(exchange), parameter_resolver())
}

#[test]
fn a_created_service_has_an_owner_until_it_is_retired() {
    use bigip_control::journal::{FileStore, LastWriter, RunState, Unproven};

    let call = Call::new();
    let name = Name::parse("/P/shop").unwrap();
    let key = bigip_control::ObjectRef::new("sys/application/service", &name.service());
    let path = std::env::temp_dir().join(format!("bigip-iapp-owner-{}", std::process::id()));
    let (_, exchange) = fixture_with(false, false);
    let store = FileStore::open(&path).unwrap();
    let driver = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let device = Adaptor::open(
        [("edge", Driver::from(driver))],
        Providers::journal(&path).unwrap(),
    )
    .unwrap()
    .device("edge")
    .unwrap();
    let writer = || device.iapp_last_writer(&call, &name).unwrap();
    assert_eq!(writer(), None);

    let mut tx = create(&device, 5);
    tx.load(&call).unwrap();
    assert_eq!(device.claims(std::slice::from_ref(&key)).unwrap(), [None]);
    let made = settle(&store, codec(&exchange), &tx, "payments", "create-iapp");
    assert_eq!(made.state, RunState::Committed);
    let claim = device.claims(std::slice::from_ref(&key)).unwrap()[0]
        .clone()
        .unwrap();
    assert_eq!(
        (claim.owner.as_str(), claim.revision),
        ("payments", Some(7))
    );
    assert_eq!(claim.creation.unwrap().run, made.id);
    let Some(LastWriter::Run { run, owner, inputs }) = writer() else {
        panic!("{:?}", writer())
    };
    assert_eq!((run, owner.as_deref()), (made.id.clone(), Some("payments")));
    assert_eq!(inputs.unwrap().version(), Some("v1"));

    // Another owner is refused before a send.
    let mut other = device
        .iapp_retirement(&name, "search", Some("retire-other"))
        .unwrap();
    other.load(&call).unwrap();
    other.accept_irreversible();
    let edits: Vec<_> = other.edits().cloned().collect();
    let refused =
        bigip_execution::claims_against(&store, "edge", &edits, Some("search"), None).unwrap();
    assert_eq!(refused[0].code, "bigip.ownership.other");

    exchange.0.lock().unwrap().revision += 1;
    assert_eq!(
        writer(),
        Some(LastWriter::Outside {
            after: made.id.clone()
        })
    );
    exchange.0.lock().unwrap().revision = 3;
    let earlier = Unproven::Earlier(made.id);
    assert_eq!(writer(), Some(LastWriter::Unknown(earlier)));

    let mut retire = device
        .iapp_retirement(&name, "payments", Some("retire-iapp"))
        .unwrap();
    retire.load(&call).unwrap();
    let gone = settle(&store, codec(&exchange), &retire, "payments", "retire-iapp");
    assert_eq!(gone.state, RunState::Committed);
    assert_eq!(device.claims(&[key]).unwrap(), [None]);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_service_made_under_a_list_keeps_the_list() {
    use bigip_control::journal::{FileStore, RunState, Store};

    let path = std::env::temp_dir().join(format!("bigip-iapp-list-{}", std::process::id()));
    let (device, exchange) = fixture_with(false, false);
    let store = FileStore::open(&path).unwrap();
    let mut tx = create(&device, 5);
    tx.load(&Call::new()).unwrap();
    let key = tx.edits().next().unwrap().key();
    let adopted = bigip_execution::Claim {
        authority: "edge".into(),
        key: bigip_adaptor::port::key_json(key),
        owner: "payments".into(),
        managed: vec!["parameters".into(), "review".into()],
        revision: None,
        digest: String::new(),
        actor: "engineer".into(),
        approval: "fixture".into(),
        at: 1,
        creation: None,
    };
    store.put_claim(&adopted, None).unwrap();
    let made = settle(&store, codec(&exchange), &tx, "payments", "create-iapp");
    assert_eq!(made.state, RunState::Committed);
    assert_eq!(store.claims().unwrap(), [adopted]);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_create_in_doubt_records_no_owner() {
    use bigip_control::journal::{FileStore, RunState, Store};

    let path = std::env::temp_dir().join(format!("bigip-iapp-doubt-{}", std::process::id()));
    let (device, exchange) = fixture_with(false, true);
    exchange.0.lock().unwrap().create_fault = WriteFault::LostReply;
    let store = FileStore::open(&path).unwrap();
    let mut tx = create(&device, 5);
    tx.load(&Call::new()).unwrap();
    let run = settle(&store, codec(&exchange), &tx, "payments", "create-iapp");
    assert_eq!(run.state, RunState::InDoubt);
    assert!(exchange.0.lock().unwrap().exists);
    assert_eq!(store.claims().unwrap(), []);
    std::fs::remove_dir_all(path).unwrap();
}

/// A journal with a create whose answer was lost, and its program.
struct Doubt {
    path: std::path::PathBuf,
    store: bigip_control::journal::FileStore,
    adaptor: Adaptor,
    device: Device,
    exchange: Arc<Exchange>,
    run: String,
}

fn doubt(name: &str) -> Doubt {
    use bigip_control::journal::{FileStore, RunState};

    let path = std::env::temp_dir().join(format!("bigip-iapp-{name}-{}", std::process::id()));
    let (_, exchange) = fixture_with(false, true);
    let store = FileStore::open(&path).unwrap();
    let driver = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let adaptor = Adaptor::open(
        [("edge", Driver::from(driver))],
        Providers::journal(&path).unwrap(),
    )
    .unwrap();
    let device = adaptor.device("edge").unwrap();
    let mut tx = create(&device, 5);
    tx.load(&Call::new()).unwrap();
    let run = settle(&store, codec(&exchange), &tx, "payments", "create-iapp");
    assert_eq!(run.state, RunState::InDoubt);
    Doubt {
        path,
        store,
        adaptor,
        device,
        exchange,
        run: run.id,
    }
}

impl Doubt {
    fn run(&self) -> bigip_control::blocking::Run {
        self.adaptor.run(&self.run).unwrap()
    }

    /// Moves the start of the doubt back by the limit of a late request.
    fn wait(&self) {
        use bigip_control::journal::Store;

        let mut record = self.store.get(&self.run).unwrap().unwrap();
        *record.doubt_since.as_mut().unwrap() -= record.late_request.unwrap();
        self.store.put(&record).unwrap();
    }

    fn close(&self, digest: &str) -> Result<bigip_control::blocking::RunStatus, String> {
        self.run()
            .close(&Call::new(), digest, "engineer", "the service is there")
            .map_err(|error| error.problem().code.clone())
    }
}

#[test]
fn a_person_ends_a_create_in_doubt_after_a_review() {
    use bigip_adaptor::{Appliance, Bound, Writes};
    use bigip_control::blocking::Adoption;

    let call = Call::new();
    let case = doubt("close");
    let name = Name::parse("/P/shop").unwrap();
    let key = bigip_control::ObjectRef::new("sys/application/service", &name.service());
    let keys = std::slice::from_ref(&key);

    let review = case.run().review(&call).unwrap();
    assert_eq!(review.target, key);
    assert_eq!(review.present.len(), 1);
    assert_eq!(review.present[0].generation, Some(7));

    // Another change of the device waits for the run.
    let source = Arc::new(codec(&case.exchange));
    let writes = Writes {
        source: source.clone(),
        transactions: source.clone(),
    };
    let appliance = Appliance::new("edge", Bound::Codec(source), Some(writes));
    let mut retire = case
        .device
        .iapp_retirement(&name, "payments", Some("retire"))
        .unwrap();
    retire.load(&call).unwrap();
    let edits: Vec<_> = retire.edits().cloned().collect();
    let next = bigip_execution::Executor::new(&case.store, &appliance)
        .for_owner(Some("payments"))
        .admit("retire", &retire.preview(), &edits)
        .unwrap();
    let next = case.adaptor.run(&next.0).unwrap();
    assert_eq!(
        next.outcome(&call).unwrap_err().problem().code,
        "bigip.lock.held"
    );

    let blank = case.run().close(&call, &review.digest, "engineer", " ");
    assert_eq!(blank.unwrap_err().problem().code, "bigip.run.closure");
    assert_eq!(case.close(&review.digest).unwrap_err(), "bigip.lock.held");
    case.wait();
    let status = case.close(&review.digest).unwrap();
    assert_eq!(status.state, "in-doubt");
    assert_eq!(status.closed.unwrap().digest, review.digest);
    let again = case.run().review(&Call::new()).unwrap_err();
    assert!(again.problem().message.contains("was closed already"));

    // The result is still not known, and the request is not sent again.
    let outcome = case.run().outcome(&call).unwrap_err();
    assert_eq!(outcome.problem().code, "bigip.commit.unknown");
    assert_eq!(
        case.close(&review.digest).unwrap_err(),
        "bigip.run.not-closable"
    );
    assert_eq!(case.exchange.0.lock().unwrap().creates, 1);
    assert_eq!(case.device.claims(keys).unwrap(), [None]);

    let adoption = Adoption {
        owner: "payments".into(),
        managed: vec![],
        actor: "engineer".into(),
        approval: "fixture".into(),
    };
    case.device.adopt(&call, keys, &adoption, None).unwrap();
    case.exchange.0.lock().unwrap().lost_reply = false;
    // The next change no longer waits.
    assert!(next.outcome(&call).unwrap().is_committed());
    assert_eq!(case.exchange.0.lock().unwrap().deletes, 1);
    case.device.relinquish(keys, &adoption).unwrap();
    std::fs::remove_dir_all(&case.path).unwrap();
}

#[test]
fn a_close_needs_the_same_device_as_its_review() {
    use bigip_control::journal::{LastWriter, Unproven};

    let call = Call::new();
    let case = doubt("review");
    let present = case.run().review(&call).unwrap();
    case.wait();
    case.exchange.0.lock().unwrap().revision += 1;
    assert_eq!(
        case.close(&present.digest).unwrap_err(),
        "bigip.preview.changed"
    );
    case.exchange.0.lock().unwrap().exists = false;
    assert_eq!(
        case.close(&present.digest).unwrap_err(),
        "bigip.preview.changed"
    );
    assert_eq!(case.run().status().unwrap().closed, None);

    let absent = case.run().review(&call).unwrap();
    assert_eq!(absent.present, []);
    assert!(case.close(&absent.digest).is_ok());

    case.exchange.0.lock().unwrap().exists = true;
    let name = Name::parse("/P/shop").unwrap();
    assert_eq!(
        case.device.iapp_last_writer(&call, &name).unwrap(),
        Some(LastWriter::Unknown(Unproven::NotCommitted(
            case.run.clone()
        )))
    );
    std::fs::remove_dir_all(&case.path).unwrap();
}

#[test]
fn the_wait_of_an_older_journal_starts_at_its_first_review() {
    use bigip_control::journal::Store;

    let case = doubt("older");
    let mut record = case.store.get(&case.run).unwrap().unwrap();
    record.doubt_since = None;
    case.store.put(&record).unwrap();
    let review = case.run().review(&Call::new()).unwrap();
    assert_eq!(case.close(&review.digest).unwrap_err(), "bigip.lock.held");
    case.wait();
    assert!(case.close(&review.digest).is_ok());
    std::fs::remove_dir_all(&case.path).unwrap();
}

/// An operator can raise the limit, and can lower it while the template runs.
#[test]
fn the_wait_follows_the_highest_script_limit_of_the_device() {
    use bigip_control::journal::Store;

    let case = doubt("limit");
    let wait = |limit| {
        case.exchange.0.lock().unwrap().script_limit = limit;
        let review = case.run().review(&Call::new()).unwrap();
        let since = case.store.get(&case.run).unwrap().unwrap().doubt_since;
        review.close_after - since.unwrap()
    };
    assert_eq!([wait(300), wait(700), wait(60)], [390, 790, 790]);
    std::fs::remove_dir_all(&case.path).unwrap();
}

#[test]
fn an_acknowledged_change_is_not_closed() {
    use bigip_control::journal::Store;

    let case = doubt("acknowledged");
    let mut record = case.store.get(&case.run).unwrap().unwrap();
    let known = Receipt::IappCreation {
        sent: true,
        generation: Some(7),
    };
    record.attempts[0].receipt = Some(known.to_json());
    case.store.put(&record).unwrap();
    let refused = case.run().review(&Call::new()).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.run.not-closable");
    record.attempts[0].receipt = Some(json!({"later-version": {}}));
    case.store.put(&record).unwrap();
    let refused = case.run().review(&Call::new()).unwrap_err();
    assert_eq!(refused.problem().code, "bigip.run.not-closable");
    std::fs::remove_dir_all(&case.path).unwrap();
}

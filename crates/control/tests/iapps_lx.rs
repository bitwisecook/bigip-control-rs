// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod unproven;

mod settled;

use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions};
use bigip_control::application::iapps_lx::{BlockId, Lifecycle, Retirement, State};
use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::secret::{SecretLookup, SecretToken};
use bigip_control::transport::Connection;
use bigip_control::{Call, Change, Class, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const TEMPLATE: &str = "91f50c46-cbc2-45cc-a086-e9ef9383eb3c";
const WORKLOAD: &str = "9ec8ded9-3d05-4822-92df-ae6b104a1854";
const BLOCKS: &str = "/mgmt/shared/iapp/blocks";
const BLOCK: &str = "/mgmt/shared/iapp/blocks/9ec8ded9-3d05-4822-92df-ae6b104a1854";

#[derive(Clone, Copy)]
struct Exchange {
    wrong_id: bool,
    truncated: bool,
}

impl HttpExchange for Exchange {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        assert_eq!(request.method, "GET");
        let block = json!({
            "id": if self.wrong_id { TEMPLATE } else { WORKLOAD },
            "name": "shop",
            "state": "BOUND",
            "generation": 9,
            "baseReference": { "link": format!("https://localhost{BLOCKS}/{TEMPLATE}?ver=14.0") },
            "selfLink": "https://outside.invalid/workload",
            "configurationProcessorReference": { "link": "https://outside.invalid/processor" },
            "inputProperties": [{"id": "password", "type": "STRING", "value": "fixture-secret-input"}],
            "outputProperties": [{"id": "result", "value": "fixture-secret-output"}]
        });
        let body = match request.path.as_str() {
            BLOCK => block,
            BLOCKS => {
                let template =
                    json!({"id": TEMPLATE, "state": "TEMPLATE", "name": "web", "generation": 4});
                json!({"items": [template, block], "totalItems": if self.truncated { 3 } else { 2 }})
            }
            "/mgmt/shared/iapp/blocks/91f50c46-cbc2-45cc-a086-e9ef9383eb3c" => {
                return Ok(HttpReply {
                    status: 404,
                    headers: vec![],
                    body: br#"{"code":404}"#.to_vec(),
                });
            }
            other => panic!("unexpected LX workload request: {other}"),
        };
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

fn device(wrong_id: bool, truncated: bool) -> Device {
    let driver = RestDriver::new(Connection::exchange(Exchange {
        wrong_id,
        truncated,
    }));
    Adaptor::open([("edge", driver)], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

#[test]
fn block_catalogue_indicates_lifecycle_and_lineage_without_values_or_links() {
    let appliance = device(false, false);
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    let block = appliance.iapps_lx_block(&call, &id).unwrap().unwrap();
    assert_eq!(block.id, id);
    assert_eq!(block.state, State::Bound);
    assert_eq!(block.base, Some(BlockId::parse(TEMPLATE).unwrap()));
    assert_eq!(block.inputs, ["password"]);
    assert!(!block.coverage_complete());
    let redacted = format!("{:?}", appliance.iapps_lx_blocks(&call).unwrap());
    assert!(!redacted.contains("fixture-secret"));
    assert!(!redacted.contains("outside.invalid"));
    assert!(
        appliance
            .iapps_lx_block(&call, &BlockId::parse(TEMPLATE).unwrap())
            .unwrap()
            .is_none()
    );
}

#[test]
fn mismatch_and_incomplete_catalogue_fail_closed() {
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    let error = device(true, false).iapps_lx_block(&call, &id).unwrap_err();
    assert_eq!(error.problem().class, Class::Integrity);
    let error = device(false, true).iapps_lx_blocks(&call).unwrap_err();
    assert_eq!(error.problem().class, Class::Integrity);
    assert!(BlockId::parse("https://outside.invalid/workload").is_err());
}

struct FixtureState {
    build: &'static str,
    state: Option<&'static str>,
    generation: u64,
    writes: Vec<String>,
    response: MutationResponse,
    /// The reads of a block in transition before its processor finishes.
    settles_after: Option<u32>,
    processor_fails: bool,
}

#[derive(Clone, Copy)]
enum MutationResponse {
    Acknowledged,
    Lost,
    WrongBlock,
    Refused,
    /// The refusal of a request while another writer changes the block.
    RefusedAfterChange,
}

/// A call that ends soon, for a block that stays in transition.
fn brief() -> Call {
    Call::within(std::time::Duration::from_millis(500))
}

impl FixtureState {
    /// One read of a block in transition.
    fn advance(&mut self) {
        let steady = match self.state {
            Some("BINDING") => Some("BOUND"),
            Some("UNBINDING") => Some("UNBOUND"),
            _ => None,
        };
        match (steady, self.settles_after) {
            (Some(_), Some(reads @ 1..)) => self.settles_after = Some(reads - 1),
            (Some(state), Some(0)) => {
                self.state = Some(if self.processor_fails { "ERROR" } else { state });
                self.generation += 1;
            }
            _ => {}
        }
    }

    fn refuses(&mut self) -> bool {
        if matches!(self.response, MutationResponse::RefusedAfterChange) {
            self.generation += 1;
            return true;
        }
        matches!(self.response, MutationResponse::Refused)
    }
}

struct WorkloadExchange(Mutex<FixtureState>);

impl HttpExchange for WorkloadExchange {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let mut lifecycle = self.0.lock().unwrap();
        let reply = |status, body: Json| HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        };
        if request.method == "GET" && request.path == BLOCK {
            lifecycle.advance();
        }
        if request.method != "GET" && lifecycle.refuses() {
            return Ok(reply(400, json!({"code": 400, "message": "refused"})));
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", BLOCK) => match lifecycle.state {
                Some(state) => Ok(reply(
                    200,
                    json!({
                        "id": WORKLOAD,
                        "name": "shop",
                        "state": state,
                        "generation": lifecycle.generation,
                        "error": "HTTP 400 for {\"value\": \"fixture-secret-input\"}",
                        "configurationProcessorReference": {"link": "https://outside.invalid/processor"},
                        "inputProperties": [{"id": "password", "type": "STRING", "value": "fixture-secret-input"}],
                    }),
                )),
                None => Ok(reply(404, json!({}))),
            },
            ("GET", "/mgmt/tm/sys/version") => Ok(reply(
                200,
                json!({
                    "entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": lifecycle.build}
                    }}}}
                }),
            )),
            (method @ ("PATCH" | "DELETE"), BLOCK) => {
                let mut status = 200;
                if method == "PATCH" {
                    let body = serde_json::from_slice::<Json>(&request.body).unwrap();
                    if body.get("inputProperties").is_some() {
                        assert!(matches!(lifecycle.state, Some("BOUND" | "UNBOUND")));
                        let mut expected = json!({"inputProperties": [
                            {"id": "password", "type": "STRING", "value": "replacement-parameter"}
                        ]});
                        if lifecycle.state == Some("BOUND") {
                            if body.get("state").is_none() {
                                return Ok(reply(
                                    400,
                                    json!({"code": 400, "message": "Unable to PATCH block from BOUND to BOUND state"}),
                                ));
                            }
                            expected["state"] = json!("BINDING");
                            lifecycle.state = Some("BINDING");
                            status = 202;
                        }
                        assert_eq!(body, expected);
                    } else {
                        let transition = match lifecycle.state {
                            Some("UNBOUND") => "BINDING",
                            Some("BOUND" | "ERROR") => "UNBINDING",
                            state => panic!("unexpected starting state {state:?}"),
                        };
                        assert_eq!(body, json!({"state": transition}));
                        lifecycle.state = Some(transition);
                        status = 202;
                    }
                    lifecycle.generation += 1;
                } else {
                    assert!(matches!(lifecycle.state, Some("UNBOUND" | "ERROR")));
                    assert_eq!(request.body, Vec::<u8>::new());
                    lifecycle.state = None;
                }
                lifecycle.writes.push(method.into());
                let id = match lifecycle.response {
                    MutationResponse::Lost => {
                        return Err(bigip_transport::lost_reply("fixture lost response"));
                    }
                    MutationResponse::WrongBlock => TEMPLATE,
                    _ => WORKLOAD,
                };
                Ok(reply(
                    status,
                    json!({
                        "id": id, "inputProperties": [{"id": "password", "type": "STRING", "value": "fixture-secret-ack"}],
                        "generation": lifecycle.generation,
                        "name": "shop", "state": lifecycle.state,
                    }),
                ))
            }
            other => panic!("unexpected iApps LX request: {other:?}"),
        }
    }
    fn protects_secrets(&self) -> bool {
        true
    }
}

fn workload(state: &'static str, response: MutationResponse) -> (Device, Arc<WorkloadExchange>) {
    let exchange = Arc::new(WorkloadExchange(Mutex::new(FixtureState {
        build: "0.0.3",
        state: Some(state),
        generation: 9,
        writes: vec![],
        response,
        settles_after: None,
        processor_fails: false,
    })));
    let rest = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let providers = Providers::in_memory().secrets(Arc::new(|_: &SecretLookup| {
        panic!("unqualified iApps LX operation resolved inputs")
    }));
    let adaptor = Adaptor::open([("edge", rest)], providers).unwrap();
    (adaptor.device("edge").unwrap(), exchange)
}

#[derive(Default)]
struct Receipts(Mutex<Vec<Receipt>>);

impl Recorder for Receipts {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.0.lock().unwrap().push(receipt.clone());
        Ok(())
    }
}

impl Receipts {
    fn reopen(&self) -> Receipt {
        Receipt::from_json(&self.0.lock().unwrap().last().unwrap().to_json()).unwrap()
    }
}

#[test]
fn bound_and_transitional_blocks_cannot_be_deleted_and_unqualified_writes_are_refused() {
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    for state in ["BOUND", "BINDING", "UNBINDING", "TEMPLATE", "UNKNOWN"] {
        let (device, exchange) = workload(state, MutationResponse::Acknowledged);
        let mut tx = device
            .iapps_lx_retirement(&id, Retirement::Delete, "payments", None)
            .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        assert!(!preview.is_ready(), "{state}");
        assert!(preview.units.is_empty(), "{state}");
        assert_eq!(exchange.0.lock().unwrap().writes, Vec::<String>::new());
    }
    let (device, exchange) = workload("BOUND", MutationResponse::Acknowledged);
    exchange.0.lock().unwrap().build = "0.0.9";
    let mut tx = device
        .iapps_lx_retirement(&id, Retirement::Deactivate, "payments", None)
        .unwrap();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    assert_eq!(preview.units[0].writes, [BLOCK]);
    assert_eq!(preview.inverse()[0].change, Change::Irreversible);
    assert!(!tx.stored().to_string().contains("fixture-secret"));
    tx.accept_irreversible();
    assert_eq!(
        tx.submit(&call).unwrap_err().problem().code,
        "bigip.qualify.capability"
    );
    assert_eq!(exchange.0.lock().unwrap().writes, Vec::<String>::new());
}

#[test]
fn retirement_checks_the_latest_generation_and_waits_for_unbound_before_delete() {
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    let (device, exchange) = workload("BOUND", MutationResponse::Acknowledged);
    let codec = RestCodec::new(Arc::clone(&exchange));
    let mut tx = device
        .iapps_lx_retirement(&id, Retirement::Deactivate, "payments", None)
        .unwrap();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    let unit = &preview.units_for_execution()[0];
    let receipts = Receipts::default();
    exchange.0.lock().unwrap().generation += 1;
    assert!(matches!(
        codec.submit(&call, unit, "run", "stale", &receipts),
        Outcome::NotCommitted {
            proof: Proof::Stale,
            ..
        }
    ));
    assert!(receipts.0.lock().unwrap().is_empty());
    tx.load(&call).unwrap();
    let preview = tx.preview();
    let unit = &preview.units_for_execution()[0];
    assert!(matches!(
        codec.submit(&brief(), unit, "run", "unbind", &receipts),
        Outcome::InDoubt { .. }
    ));
    let restarted = RestCodec::new(Arc::clone(&exchange));
    assert!(matches!(
        restarted.resolve(&call, unit, "run", "unbind", Some(&receipts.reopen())),
        Outcome::InDoubt { .. }
    ));
    exchange.0.lock().unwrap().state = Some("UNBOUND");
    let outcome = restarted.resolve(&call, unit, "run", "unbind", Some(&receipts.reopen()));
    let Outcome::Committed { readback, .. } = outcome else {
        panic!("unexpected outcome: {outcome:?}");
    };
    assert_eq!(readback.audit.unwrap().verdict.as_str(), "incomplete");

    let mut remove = device
        .iapps_lx_retirement(&id, Retirement::Delete, "payments", None)
        .unwrap();
    remove.load(&call).unwrap();
    let preview = remove.preview();
    let unit = &preview.units_for_execution()[0];
    assert!(matches!(
        codec.submit(&call, unit, "run", "delete", &receipts),
        Outcome::Committed { .. }
    ));
    assert!(device.iapps_lx_block(&call, &id).unwrap().is_none());
    assert_eq!(exchange.0.lock().unwrap().writes, ["PATCH", "DELETE"]);
}

#[test]
fn activation_requires_a_bound_generation_and_an_attributed_acknowledgement() {
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    for (response, committed) in [
        (MutationResponse::Acknowledged, true),
        (MutationResponse::Lost, false),
        (MutationResponse::WrongBlock, false),
    ] {
        let (device, exchange) = workload("UNBOUND", response);
        let mut tx = device
            .iapps_lx_lifecycle(&id, Lifecycle::Activate, "payments", None)
            .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        unproven::check(&preview);
        assert_eq!(preview.units[0].writes, [BLOCK]);
        assert_eq!(preview.inverse()[0].change, Change::Irreversible);
        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        assert!(matches!(
            codec.submit(&brief(), unit, "run", "activate", &receipts),
            Outcome::InDoubt { .. }
        ));

        let restarted = RestCodec::new(Arc::clone(&exchange));
        let resolve =
            || restarted.resolve(&call, unit, "run", "activate", Some(&receipts.reopen()));
        {
            let mut live = exchange.0.lock().unwrap();
            live.state = Some("BOUND");
            live.generation = 9;
        }
        assert!(matches!(resolve(), Outcome::InDoubt { .. }));
        exchange.0.lock().unwrap().generation = 10;
        let outcome = resolve();
        assert_eq!(matches!(outcome, Outcome::Committed { .. }), committed);
        assert_eq!(exchange.0.lock().unwrap().writes, ["PATCH"]);
        tx.load(&call).unwrap();
        assert_eq!(tx.preview().units.len(), 0);
    }
}

#[test]
fn unacknowledged_delete_remains_in_doubt_even_after_absence() {
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    for response in [MutationResponse::Lost, MutationResponse::WrongBlock] {
        let (device, exchange) = workload("UNBOUND", response);
        let mut tx = device
            .iapps_lx_retirement(&id, Retirement::Delete, "payments", None)
            .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        assert!(matches!(
            codec.submit(&call, unit, "run", "delete", &receipts),
            Outcome::InDoubt { .. }
        ));
        assert!(device.iapps_lx_block(&call, &id).unwrap().is_none());
        let restarted = RestCodec::new(Arc::clone(&exchange));
        assert!(matches!(
            restarted.resolve(&call, unit, "run", "delete", Some(&receipts.reopen())),
            Outcome::InDoubt { .. }
        ));
        assert_eq!(exchange.0.lock().unwrap().writes, ["DELETE"]);
    }
}

#[test]
fn input_update_requires_the_acknowledged_generation_in_steady_state() {
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    for (response, generation_advanced, committed) in [
        (MutationResponse::Acknowledged, false, true),
        (MutationResponse::Acknowledged, true, true),
        (MutationResponse::Lost, false, false),
        (MutationResponse::WrongBlock, false, false),
    ] {
        let (device, exchange) = workload("BOUND", response);
        exchange.0.lock().unwrap().build = "0.0.9";
        let token = SecretToken::new("lx-inputs")
            .unwrap()
            .with_version("v2")
            .unwrap();
        let mut tx = device
            .iapps_lx_input_update(&id, token, "payments", None)
            .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        unproven::check(&preview);
        assert_eq!(preview.units[0].writes, [BLOCK]);
        assert_eq!(preview.inverse()[0].change, Change::Irreversible);
        tx.accept_irreversible();
        assert_eq!(
            tx.submit(&call).unwrap_err().problem().code,
            "bigip.qualify.capability"
        );
        assert_eq!(exchange.0.lock().unwrap().writes.len(), 0);
        assert!(!tx.stored().to_string().contains("fixture-secret-input"));

        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::with_secrets(
            Arc::clone(&exchange),
            Arc::new(|lookup: &SecretLookup| {
                assert_eq!(lookup.location.as_str(), "lx-inputs");
                assert_eq!(lookup.version.as_deref(), Some("v2"));
                Ok(Some(
                    json!({"password": "replacement-parameter"})
                        .to_string()
                        .into(),
                ))
            }),
        );
        assert!(matches!(
            codec.submit(&brief(), unit, "run", "update", &receipts),
            Outcome::InDoubt { .. }
        ));
        let restarted = RestCodec::new(Arc::clone(&exchange));
        let resolve = || restarted.resolve(&call, unit, "run", "update", Some(&receipts.reopen()));
        assert!(matches!(resolve(), Outcome::InDoubt { .. }));
        {
            let mut live = exchange.0.lock().unwrap();
            live.state = Some("BOUND");
            if generation_advanced {
                live.generation += 1;
            }
        }
        let outcome = resolve();
        assert!(!format!("{outcome:?}").contains("replacement-parameter"));
        assert!(
            !receipts
                .reopen()
                .to_json()
                .to_string()
                .contains("fixture-secret-ack")
        );
        if committed {
            let Outcome::Committed { readback, .. } = outcome else {
                panic!("unexpected outcome {outcome:?}");
            };
            assert_eq!(readback.revision, Some(10 + u64::from(generation_advanced)));
            assert_eq!(readback.audit.unwrap().verdict.as_str(), "incomplete");
        } else {
            assert!(matches!(outcome, Outcome::InDoubt { .. }), "{outcome:?}");
        }
        assert_eq!(exchange.0.lock().unwrap().writes, ["PATCH"]);
    }
}

#[test]
fn input_update_requires_the_reviewed_generation_and_complete_input_ids() {
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    let (device, exchange) = workload("UNBOUND", MutationResponse::Acknowledged);
    let token = SecretToken::new("lx-inputs")
        .unwrap()
        .with_version("v2")
        .unwrap();
    let mut tx = device
        .iapps_lx_input_update(&id, token, "payments", None)
        .unwrap();
    tx.load(&call).unwrap();
    let first = tx.preview();
    exchange.0.lock().unwrap().generation += 1;
    let wrong = RestCodec::with_secrets(
        Arc::clone(&exchange),
        Arc::new(|_: &SecretLookup| {
            Ok(Some(json!({"unknown": "invalid-input"}).to_string().into()))
        }),
    );
    let receipts = Receipts::default();
    assert!(matches!(
        wrong.submit(
            &call,
            &first.units_for_execution()[0],
            "run",
            "stale",
            &receipts
        ),
        Outcome::NotCommitted {
            proof: Proof::Stale,
            ..
        }
    ));
    tx.load(&call).unwrap();
    let reviewed = tx.preview();
    let unit = &reviewed.units_for_execution()[0];
    assert!(matches!(
        wrong.submit(&call, unit, "run", "wrong", &receipts),
        Outcome::NotCommitted { proof: Proof::NotSent, cause } if cause.class == Class::Invalid
    ));
    assert_eq!(exchange.0.lock().unwrap().writes.len(), 0);
    let valid = RestCodec::with_secrets(
        Arc::clone(&exchange),
        Arc::new(|_: &SecretLookup| {
            Ok(Some(
                json!({"password": "replacement-parameter"})
                    .to_string()
                    .into(),
            ))
        }),
    );
    assert!(matches!(
        valid.submit(&call, unit, "run", "update", &receipts),
        Outcome::Committed { .. }
    ));
    assert_eq!(exchange.0.lock().unwrap().writes, ["PATCH"]);
}

fn lifecycle_unit(device: &Device, action: Lifecycle) -> bigip_adaptor::port::Unit {
    let id = BlockId::parse(WORKLOAD).unwrap();
    let mut tx = device
        .iapps_lx_lifecycle(&id, action, "payments", None)
        .unwrap();
    tx.load(&Call::new()).unwrap();
    tx.preview().units_for_execution()[0].clone()
}

#[test]
fn an_accepted_change_commits_when_the_block_is_steady() {
    for (before, action, after) in [
        ("UNBOUND", Lifecycle::Activate, "BOUND"),
        ("BOUND", Lifecycle::Deactivate, "UNBOUND"),
    ] {
        let (device, exchange) = workload(before, MutationResponse::Acknowledged);
        exchange.0.lock().unwrap().settles_after = Some(1);
        let unit = lifecycle_unit(&device, action);
        let codec = RestCodec::new(Arc::clone(&exchange));
        let outcome = codec.submit(&Call::new(), &unit, "run", "one", &Receipts::default());
        let Outcome::Committed { readback, .. } = outcome else {
            panic!("unexpected outcome {outcome:?}");
        };
        assert_eq!(readback.revision, Some(11));
        let live = exchange.0.lock().unwrap();
        assert_eq!(live.state, Some(after));
        assert_eq!(live.writes, ["PATCH"]);
    }
}

#[test]
fn a_refused_change_is_not_in_doubt_unless_the_block_changed() {
    for (response, refused) in [
        (MutationResponse::Refused, true),
        (MutationResponse::RefusedAfterChange, false),
    ] {
        for (before, action) in [
            ("UNBOUND", Lifecycle::Activate),
            ("BOUND", Lifecycle::Deactivate),
            ("UNBOUND", Lifecycle::Delete),
        ] {
            let (device, exchange) = workload(before, response);
            let unit = lifecycle_unit(&device, action);
            let codec = RestCodec::new(Arc::clone(&exchange));
            let outcome = codec.submit(&Call::new(), &unit, "run", "one", &Receipts::default());
            assert_eq!(
                matches!(outcome, Outcome::Refused { .. }),
                refused,
                "{outcome:?}"
            );
            assert_eq!(matches!(outcome, Outcome::InDoubt { .. }), !refused);
        }
    }
}

#[test]
fn a_refused_input_update_shows_no_value() {
    let id = BlockId::parse(WORKLOAD).unwrap();
    let (device, exchange) = workload("BOUND", MutationResponse::Refused);
    let token = SecretToken::new("lx-inputs")
        .unwrap()
        .with_version("v2")
        .unwrap();
    let mut tx = device
        .iapps_lx_input_update(&id, token, "payments", None)
        .unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    let codec = RestCodec::with_secrets(
        Arc::clone(&exchange),
        Arc::new(|_: &SecretLookup| {
            Ok(Some(
                json!({"password": "replacement-parameter"})
                    .to_string()
                    .into(),
            ))
        }),
    );
    let unit = &preview.units_for_execution()[0];
    let outcome = codec.submit(&Call::new(), unit, "run", "update", &Receipts::default());
    let Outcome::Refused { problem, .. } = outcome else {
        panic!("unexpected outcome {outcome:?}");
    };
    assert_eq!(problem.native.status, Some(400));
    assert_eq!(problem.native.text, None);
}

#[test]
fn the_journal_names_the_inputs_that_a_block_still_has() {
    use bigip_control::journal::{FileStore, LastWriter, RunState, Unproven};

    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    let path = std::env::temp_dir().join(format!("bigip-lx-writer-{}", std::process::id()));
    let (_, exchange) = workload("UNBOUND", MutationResponse::Acknowledged);
    exchange.0.lock().unwrap().settles_after = Some(0);
    let store = FileStore::open(&path).unwrap();
    let rest = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let device = Adaptor::open([("edge", rest)], Providers::journal(&path).unwrap())
        .unwrap()
        .device("edge")
        .unwrap();
    let writer = || device.iapps_lx_last_writer(&call, &id).unwrap().unwrap();
    assert_eq!(writer(), LastWriter::Unknown(Unproven::NoRun));

    let codec = || {
        RestCodec::with_secrets(
            Arc::clone(&exchange),
            Arc::new(|_: &SecretLookup| {
                Ok(Some(
                    json!({"password": "replacement-parameter"})
                        .to_string()
                        .into(),
                ))
            }),
        )
    };
    let token = SecretToken::new("lx-inputs")
        .unwrap()
        .with_version("v2")
        .unwrap();
    let mut tx = device
        .iapps_lx_input_update(&id, token.clone(), "payments", None)
        .unwrap();
    tx.load(&call).unwrap();
    let run = settled::settle(&store, codec(), &tx, "payments", "inputs");
    assert_eq!(run.state, RunState::Committed);
    let activate = |request: &str, action| {
        let mut tx = device
            .iapps_lx_lifecycle(&id, action, "payments", None)
            .unwrap();
        tx.load(&call).unwrap();
        settled::settle(&store, codec(), &tx, "payments", request)
    };
    let bound = activate("activate", Lifecycle::Activate);
    assert_eq!(bound.state, RunState::Committed);
    let LastWriter::Run { run, inputs, .. } = writer() else {
        panic!("{:?}", writer())
    };
    assert_eq!((run, inputs), (bound.id.clone(), Some(token)));

    // A write between two runs hides the inputs, and a later one the writer.
    exchange.0.lock().unwrap().generation += 1;
    assert_eq!(writer(), LastWriter::Outside { after: bound.id });
    let unbound = activate("deactivate", Lifecycle::Deactivate);
    let LastWriter::Run { run, inputs, .. } = writer() else {
        panic!("{:?}", writer())
    };
    assert_eq!((run, inputs), (unbound.id, None));
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_failed_processor_ends_the_run_and_the_block_can_be_repaired() {
    use bigip_control::journal::{FileStore, LastWriter, RunState, Store, Unproven};

    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    let path = std::env::temp_dir().join(format!("bigip-lx-failed-{}", std::process::id()));
    let (device, exchange) = workload("UNBOUND", MutationResponse::Acknowledged);
    {
        let mut live = exchange.0.lock().unwrap();
        live.settles_after = Some(1);
        live.processor_fails = true;
    }
    let store = FileStore::open(&path).unwrap();
    let run = |request: &str, action| {
        let mut tx = device
            .iapps_lx_lifecycle(&id, action, "payments", None)
            .unwrap();
        tx.load(&call).unwrap();
        unproven::check(&tx.preview());
        let codec = RestCodec::new(Arc::clone(&exchange));
        settled::settle(&store, codec, &tx, "payments", request)
    };
    let failed = run("activate", Lifecycle::Activate);
    assert_eq!(failed.state, RunState::Refused);
    assert_eq!(failed.cause.as_ref().unwrap().0, "bigip.commit.failed");
    let kept = serde_json::to_string(&store.all().unwrap()).unwrap();
    assert!(!kept.contains("fixture-secret"));
    let key = bigip_control::ObjectRef::new("sys/iapps-lx-block", &format!("/{WORKLOAD}"));
    assert_eq!(
        bigip_execution::last_writer(&store, "edge", &key, Some(11)).unwrap(),
        LastWriter::Unknown(Unproven::NotCommitted(failed.id))
    );

    exchange.0.lock().unwrap().processor_fails = false;
    let repaired = run("deactivate", Lifecycle::Deactivate);
    assert_eq!(repaired.state, RunState::Committed);
    assert_eq!(exchange.0.lock().unwrap().state, Some("UNBOUND"));
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_state_that_does_not_accept_the_step_names_the_way_out() {
    let call = Call::new();
    let id = BlockId::parse(WORKLOAD).unwrap();
    let inputs = || {
        SecretToken::new("lx-inputs")
            .unwrap()
            .with_version("v2")
            .unwrap()
    };
    for (state, action, way) in [
        ("ERROR", None, "Deactivate the block, update its inputs"),
        ("BINDING", None, "its processor still works"),
        (
            "BOUND",
            Some(Lifecycle::Delete),
            "deactivate the block first",
        ),
        (
            "UNBINDING",
            Some(Lifecycle::Activate),
            "its processor still works",
        ),
    ] {
        let (device, exchange) = workload(state, MutationResponse::Acknowledged);
        let mut tx = match action {
            None => device.iapps_lx_input_update(&id, inputs(), "payments", None),
            Some(action) => device.iapps_lx_lifecycle(&id, action, "payments", None),
        }
        .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        let [blocker] = preview.blockers.as_slice() else {
            panic!("{state}: {:?}", preview.blockers);
        };
        assert_eq!(blocker.code, "bigip.preview.state", "{state}");
        assert!(blocker.message.contains(state), "{}", blocker.message);
        assert!(blocker.message.contains(way), "{}", blocker.message);
        assert_eq!(exchange.0.lock().unwrap().writes.len(), 0);
    }
}

/// A block service that answers each write with this status and body.
struct Echo(Arc<WorkloadExchange>, u16, String);

impl HttpExchange for Echo {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if request.method == "GET" {
            return self.0.exchange(call, request);
        }
        if self.1 == 202 {
            self.0.0.lock().unwrap().generation += 1;
        }
        Ok(HttpReply {
            status: self.1,
            headers: vec![],
            body: self.2.clone().into_bytes(),
        })
    }

    fn protects_secrets(&self) -> bool {
        true
    }
}

#[test]
fn no_reply_of_the_block_service_shows_an_input_value() {
    const SECRET: &str = "replacement-parameter";
    let id = BlockId::parse(WORKLOAD).unwrap();
    let block = |id: &str, generation: u64| {
        json!({
            "id": id, "name": "shop", "state": "BINDING", "generation": generation,
            "inputProperties": [{"id": "password", "type": "STRING", "value": SECRET}],
        })
        .to_string()
    };
    let refusal = json!({"code": 400, "message": format!("refused {SECRET}")}).to_string();
    for (status, body) in [
        (202, block(WORKLOAD, 10)),
        (202, block(WORKLOAD, 9)),
        (202, block(TEMPLATE, 10)),
        (202, format!("not JSON {SECRET}")),
        (202, format!("\"{SECRET}\"")),
        (400, refusal.clone()),
        (404, refusal.clone()),
        (500, refusal),
        (502, SECRET.to_owned()),
    ] {
        let (device, exchange) = workload("BOUND", MutationResponse::Acknowledged);
        let token = SecretToken::new("lx-inputs")
            .unwrap()
            .with_version("v2")
            .unwrap();
        let mut update = device
            .iapps_lx_input_update(&id, token, "payments", None)
            .unwrap();
        update.load(&Call::new()).unwrap();
        let units = [
            update.preview().units_for_execution()[0].clone(),
            lifecycle_unit(&device, Lifecycle::Deactivate),
        ];
        for unit in units {
            exchange.0.lock().unwrap().generation = 9;
            let echo = Arc::new(Echo(Arc::clone(&exchange), status, body.clone()));
            let secret = json!({"password": SECRET}).to_string();
            let codec = RestCodec::with_secrets(
                echo,
                Arc::new(move |_: &SecretLookup| Ok(Some(secret.clone().into()))),
            );
            let receipts = Receipts::default();
            let outcome = codec.submit(&Call::new(), &unit, "run", "one", &receipts);
            let shown = format!("{outcome:?} {}", receipts.reopen().to_json());
            assert!(!shown.contains(SECRET), "{status}: {shown}");
            assert!(!shown.contains("fixture-secret"), "{status}: {shown}");
        }
    }
}

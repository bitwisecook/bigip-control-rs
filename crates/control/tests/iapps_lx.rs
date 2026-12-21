// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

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
                    body: vec![],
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
    state: Option<&'static str>,
    generation: u64,
    writes: Vec<String>,
    response: MutationResponse,
}

#[derive(Clone, Copy)]
enum MutationResponse {
    Acknowledged,
    Lost,
    WrongBlock,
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
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", BLOCK) => match lifecycle.state {
                Some(state) => Ok(reply(
                    200,
                    json!({
                        "id": WORKLOAD,
                        "name": "shop",
                        "state": state,
                        "generation": lifecycle.generation,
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
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}
                    }}}}
                }),
            )),
            (method @ ("PATCH" | "DELETE"), BLOCK) => {
                if method == "PATCH" {
                    let body = serde_json::from_slice::<Json>(&request.body).unwrap();
                    if body.get("inputProperties").is_some() {
                        assert!(matches!(lifecycle.state, Some("BOUND" | "UNBOUND")));
                        assert_eq!(
                            body,
                            json!({"inputProperties": [
                                {"id": "password", "type": "STRING", "value": "replacement-parameter"}
                            ]})
                        );
                        if lifecycle.state == Some("BOUND") {
                            lifecycle.state = Some("BINDING");
                        }
                    } else {
                        let transition = match lifecycle.state {
                            Some("UNBOUND") => "BINDING",
                            Some("BOUND") => "UNBINDING",
                            state => panic!("unexpected starting state {state:?}"),
                        };
                        assert_eq!(body, json!({"state": transition}));
                        lifecycle.state = Some(transition);
                    }
                    lifecycle.generation += 1;
                } else {
                    assert_eq!(lifecycle.state, Some("UNBOUND"));
                    assert_eq!(request.body, Vec::<u8>::new());
                    lifecycle.state = None;
                }
                lifecycle.writes.push(method.into());
                let id = match lifecycle.response {
                    MutationResponse::Acknowledged => WORKLOAD,
                    MutationResponse::Lost => {
                        return Err(bigip_transport::lost_reply("fixture lost response"));
                    }
                    MutationResponse::WrongBlock => TEMPLATE,
                };
                Ok(reply(
                    200,
                    json!({
                        "id": id, "value": "fixture-secret-ack", "generation": lifecycle.generation,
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
        state: Some(state),
        generation: 9,
        writes: vec![],
        response,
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
    let mut tx = device
        .iapps_lx_retirement(&id, Retirement::Deactivate, "payments", None)
        .unwrap();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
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
        codec.submit(&call, unit, "run", "unbind", &receipts),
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
        assert!(preview.is_ready(), "{:?}", preview.blockers);
        assert_eq!(preview.units[0].writes, [BLOCK]);
        assert_eq!(preview.inverse()[0].change, Change::Irreversible);
        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        assert!(matches!(
            codec.submit(&call, unit, "run", "activate", &receipts),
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
        (MutationResponse::Acknowledged, true, false),
        (MutationResponse::Lost, false, false),
        (MutationResponse::WrongBlock, false, false),
    ] {
        let (device, exchange) = workload("BOUND", response);
        let token = SecretToken::new("lx-inputs")
            .unwrap()
            .with_version("v2")
            .unwrap();
        let mut tx = device
            .iapps_lx_input_update(&id, token, "payments", None)
            .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        assert!(preview.is_ready(), "{:?}", preview.blockers);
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
            codec.submit(&call, unit, "run", "update", &receipts),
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
            assert_eq!(readback.revision, Some(10));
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

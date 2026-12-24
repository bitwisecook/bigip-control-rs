// SPDX-License-Identifier: MIT

mod unproven;

mod settled;

use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions};
use bigip_control::application::iapps_lx::{BlockId, ReviewedTemplate};
use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::secret::{SecretLookup, SecretResolver, SecretToken};
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const COLLECTION: &str = "/mgmt/shared/iapp/blocks";
const TEMPLATE: &str = "91f50c46-cbc2-45cc-a086-e9ef9383eb3e";
const ID: &str = "9ec8ded9-3d05-4822-92df-ae6b104a1854";
const PROCESSOR: &str = "https://localhost/mgmt/shared/iapp/processors/shop";
const INPUT: &str = "fixture-private-parameter";

struct State {
    /// The one input of the template, or `None` when it is not installed.
    input: Option<&'static str>,
    build: &'static str,
    created: bool,
    visible: bool,
    lose_reply: bool,
    generation: u64,
    processor: &'static str,
    posts: u32,
}

struct Exchange(Mutex<State>);

fn fixture(lose_reply: bool) -> (Device, Arc<Exchange>) {
    let exchange = Arc::new(Exchange(Mutex::new(State {
        input: Some("token"),
        build: "0.0.3",
        created: false,
        visible: false,
        lose_reply,
        generation: 6,
        processor: PROCESSOR,
        posts: 0,
    })));
    let rest = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let providers = Providers::in_memory().secrets(Arc::new(|_: &SecretLookup| {
        panic!("refused creation resolved its protected inputs")
    }));
    let adaptor = Adaptor::open([("edge", rest)], providers).unwrap();
    (adaptor.device("edge").unwrap(), exchange)
}

fn block() -> Json {
    json!({
        "id": ID, "name": "shop", "generation": 1, "state": "UNBOUND",
        "baseReference": {"link": format!("https://localhost{COLLECTION}/{TEMPLATE}")},
        "inputProperties": [{"id": "token", "type": "STRING", "value": INPUT}],
    })
}

impl HttpExchange for Exchange {
    fn exchange(&self, _: &Call, req: &HttpRequest) -> Result<HttpReply, Problem> {
        if let Some(reply) = bigip_transport_fixture::without_as3(req) {
            return Ok(reply);
        }
        let mut state = self.0.lock().unwrap();
        let reply = |status, body: Json| HttpReply {
            status,
            headers: vec![],
            body: serde_json::to_vec(&body).unwrap(),
        };
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/mgmt/tm/sys/version") => Ok(reply(
                200,
                json!({"entries":{"version":{"nestedStats":{"entries":{
                    "Version":{"description":"21.1.0.4"},"Build":{"description":state.build}
                }}}}}),
            )),
            ("GET", COLLECTION) => {
                let items = if state.created { vec![block()] } else { vec![] };
                Ok(reply(
                    200,
                    json!({"totalItems": items.len(), "items": items}),
                ))
            }
            ("GET", path)
                if path == format!("{COLLECTION}/{TEMPLATE}") && state.input.is_none() =>
            {
                Ok(reply(404, json!({"code": 404})))
            }
            ("GET", path) if path == format!("{COLLECTION}/{TEMPLATE}") => Ok(reply(
                200,
                json!({
                    "id": TEMPLATE, "name": "shop template", "state": "TEMPLATE", "generation": state.generation,
                    "configurationProcessorReference": {"link": state.processor},
                    "inputProperties": [{"id": state.input, "type": "STRING", "value": "never-copy-default"}],
                }),
            )),
            ("GET", path) if path == format!("{COLLECTION}/{ID}") => {
                if state.created && state.visible {
                    Ok(reply(200, block()))
                } else {
                    Ok(reply(404, json!({"code":404})))
                }
            }
            ("POST", COLLECTION) => {
                assert!(!state.created);
                let body: Json = serde_json::from_slice(&req.body).unwrap();
                assert_eq!(
                    body,
                    json!({
                        "name": "shop", "state": "UNBOUND",
                        "baseReference": {"link": format!("https://localhost{COLLECTION}/{TEMPLATE}")},
                        "configurationProcessorReference": {"link": PROCESSOR},
                        "inputProperties": [{"id": "token", "type": "STRING", "value": INPUT}],
                    })
                );
                state.posts += 1;
                state.created = true;
                if state.lose_reply {
                    return Err(bigip_transport::lost_reply(
                        "fixture lost the create acknowledgement",
                    ));
                }
                Ok(reply(200, block()))
            }
            other => panic!("unexpected block request {other:?}"),
        }
    }

    fn protects_secrets(&self) -> bool {
        true
    }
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

fn draft(device: &Device) -> bigip_control::blocking::Transaction {
    let parameters = SecretToken::new("lx-inputs")
        .unwrap()
        .with_version("v1")
        .unwrap();
    let template = ReviewedTemplate {
        id: BlockId::parse(TEMPLATE).unwrap(),
        generation: 6,
    };
    device
        .iapps_lx_creation(
            "shop",
            &template,
            parameters,
            "payments",
            Some("create-shop"),
        )
        .unwrap()
}

fn resolver(values: Json) -> Arc<dyn SecretResolver> {
    Arc::new(move |lookup: &SecretLookup| {
        assert_eq!(lookup.location.as_str(), "lx-inputs");
        assert_eq!(lookup.version.as_deref(), Some("v1"));
        Ok(Some(values.to_string().into()))
    })
}

#[test]
fn the_checked_transaction_refuses_creation_before_resolving_inputs() {
    let (device, exchange) = fixture(false);
    exchange.0.lock().unwrap().build = "0.0.9";
    let call = Call::new();
    let mut tx = draft(&device);
    tx.load(&call).unwrap();
    let preview = tx.preview();
    let [warning] = preview.warnings.as_slice() else {
        panic!("one warning: {:?}", preview.warnings)
    };
    assert!(warning.message.contains("a double quote or a backslash"));
    assert!(warning.message.contains("iApps LX template"));
    assert_eq!(preview.to_json()["warnings"][0]["reason"], warning.message);
    tx.accept_irreversible();
    let problem = tx.submit(&call).unwrap_err();
    assert_eq!(problem.problem().code, "bigip.qualify.capability");
    assert_eq!(exchange.0.lock().unwrap().posts, 0);
}

#[test]
fn creation_records_the_allocated_uuid_and_recovers_only_acknowledged_instances() {
    let call = Call::new();
    for lose_reply in [false, true] {
        let (device, exchange) = fixture(lose_reply);
        let mut tx = draft(&device);
        tx.load(&call).unwrap();
        let preview = tx.preview();
        unproven::check(&preview);
        assert_eq!(preview.units[0].writes, [COLLECTION]);
        assert!(!tx.stored().to_string().contains(INPUT));

        let [unit] = preview.units_for_execution() else {
            panic!("expected one creation")
        };
        let receipts = Receipts::default();
        let codec =
            RestCodec::with_secrets(Arc::clone(&exchange), resolver(json!({"token": INPUT})));
        let outcome = codec.submit(&call, unit, "run", "create", &receipts);
        assert!(matches!(outcome, Outcome::InDoubt { .. }));
        let receipt = receipts.reopen();
        assert!(!receipt.to_json().to_string().contains(INPUT));
        exchange.0.lock().unwrap().visible = true;
        let recovered = RestCodec::new(Arc::clone(&exchange)).resolve(
            &call,
            unit,
            "run",
            "create",
            Some(&receipt),
        );
        if lose_reply {
            assert!(matches!(recovered, Outcome::InDoubt { .. }));
        } else {
            let Outcome::Committed { readback, .. } = recovered else {
                panic!("{recovered:?}")
            };
            assert_eq!(
                readback.audit.unwrap().key.name.as_deref(),
                Some(format!("/{ID}").as_str())
            );
        }
        assert_eq!(exchange.0.lock().unwrap().posts, 1);

        let mut duplicate = draft(&device);
        duplicate.load(&call).unwrap();
        assert_eq!(duplicate.preview().blockers[0].code, "bigip.preview.exists");
    }
}

#[test]
fn changed_template_invalid_inputs_and_nonlocal_processor_send_nothing() {
    let call = Call::new();
    for (generation, processor, values, class) in [
        (7, PROCESSOR, json!({"token": INPUT}), Class::Stale),
        (6, PROCESSOR, json!({"different": INPUT}), Class::Invalid),
        (
            6,
            "https://outside.invalid/mgmt/shared/iapp/processors/shop",
            json!({"token": INPUT}),
            Class::Invalid,
        ),
    ] {
        let (device, exchange) = fixture(false);
        let mut tx = draft(&device);
        tx.load(&call).unwrap();
        let preview = tx.preview();
        {
            let mut state = exchange.0.lock().unwrap();
            state.generation = generation;
            state.processor = processor;
        }
        let codec = RestCodec::with_secrets(Arc::clone(&exchange), resolver(values));
        let outcome = codec.submit(
            &call,
            &preview.units_for_execution()[0],
            "run",
            "create",
            &Receipts::default(),
        );
        assert!(
            matches!(outcome, Outcome::NotCommitted { proof: Proof::NotSent, cause } if cause.class == class)
        );
        assert_eq!(exchange.0.lock().unwrap().posts, 0);
    }
}

#[test]
fn a_created_block_has_an_owner_under_its_allocated_uuid() {
    use bigip_control::journal::{FileStore, RunState, Store};

    let path = std::env::temp_dir().join(format!("bigip-lx-owner-{}", std::process::id()));
    let (device, exchange) = fixture(false);
    let store = FileStore::open(&path).unwrap();
    let mut tx = draft(&device);
    tx.load(&Call::new()).unwrap();
    exchange.0.lock().unwrap().visible = true;
    let codec = RestCodec::with_secrets(Arc::clone(&exchange), resolver(json!({"token": INPUT})));
    let run = settled::settle(&store, codec, &tx, "payments", "create-shop");
    assert_eq!(run.state, RunState::Committed);
    let [claim] = store.claims().unwrap().try_into().unwrap();
    assert_eq!(claim.owner, "payments");
    let key = claim.object().unwrap();
    assert_eq!(key.name.as_deref(), Some(format!("/{ID}").as_str()));
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn a_creation_warns_only_for_an_input_with_the_name_of_a_secret() {
    for (input, count) in [("token", 1), ("adminPassword", 1), ("hostname", 0)] {
        let (device, exchange) = fixture(false);
        exchange.0.lock().unwrap().input = Some(input);
        let mut tx = draft(&device);
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.blockers, [], "{input}");
        assert_eq!(preview.warnings.len(), count, "{input}");
    }
}

#[test]
fn a_creation_from_another_template_stops_in_the_preview() {
    for (input, generation, code) in [
        (Some("token"), 7, "bigip.preview.changed"),
        (None, 6, "bigip.preview.absent"),
    ] {
        let (device, exchange) = fixture(false);
        {
            let mut state = exchange.0.lock().unwrap();
            state.input = input;
            state.generation = generation;
        }
        let mut tx = draft(&device);
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.blockers.len(), 1, "{:?}", preview.blockers);
        assert_eq!(preview.blockers[0].code, code);
        assert_eq!(preview.units.len(), 0);
    }
}

#[test]
fn the_review_of_a_create_in_doubt_names_the_new_block() {
    use bigip_control::journal::{FileStore, RunState};

    let path = std::env::temp_dir().join(format!("bigip-lx-doubt-{}", std::process::id()));
    let (_, exchange) = fixture(true);
    let store = FileStore::open(&path).unwrap();
    let rest = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let adaptor = Adaptor::open([("edge", rest)], Providers::journal(&path).unwrap()).unwrap();
    let mut tx = draft(&adaptor.device("edge").unwrap());
    tx.load(&Call::new()).unwrap();
    let codec = RestCodec::with_secrets(Arc::clone(&exchange), resolver(json!({"token": INPUT})));
    let run = settled::settle(&store, codec, &tx, "payments", "create-shop");
    assert_eq!(run.state, RunState::InDoubt);
    let run = adaptor.run(&run.id).unwrap();
    let review = run.review(&Call::new()).unwrap();
    let [block] = review.present.as_slice() else {
        panic!("{review:?}")
    };
    assert_eq!(block.key.name.as_deref(), Some(format!("/{ID}").as_str()));
    assert_eq!(block.generation, Some(1));
    exchange.0.lock().unwrap().created = false;
    let absent = run.review(&Call::new()).unwrap();
    assert_eq!(absent.present, []);
    assert_ne!(absent.digest, review.digest);
    std::fs::remove_dir_all(path).unwrap();
}

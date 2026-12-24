// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Resets of counters against one fixture device.

mod unproven;

use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions as _, Unit};
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_control::baseline::counters::{Counted, CounterReset};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_execution::{AttemptRecord, Executor, FileStore, RunState, Store as _};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest};
use serde_json::json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Acknowledge,
    LoseAfterEffect,
    LoseBeforeEffect,
    Deny,
}

struct State {
    connections: u64,
    exists: bool,
    member: &'static str,
    /// False for an account of one partition: tmsh lists no device to it.
    lists_devices: bool,
    sent: Vec<String>,
    receipts: Vec<Receipt>,
}

struct Fixture {
    reply: Reply,
    /// New connections before the first read after the reset.
    traffic: u64,
    state: Mutex<State>,
}

fn fixture(reply: Reply, traffic: u64) -> Arc<Fixture> {
    Arc::new(Fixture {
        reply,
        traffic,
        state: Mutex::new(State {
            connections: 152_214,
            exists: true,
            member: "02:00:00:00:00:01",
            lists_devices: true,
            sent: vec![],
            receipts: vec![],
        }),
    })
}

fn row(command: &str, connections: u64) -> Option<String> {
    Some(match command {
        "cd / ; show ltm virtual /Tenant/web raw field-fmt" => format!(
            "ltm virtual Tenant/web {{\n clientside.cur-conns 9\n clientside.tot-conns {connections}\n tm-name /Tenant/web\n}}\n"
        ),
        "cd / ; show ltm pool /Tenant/web raw field-fmt members" => format!(
            "ltm pool Tenant/web {{\n members {{\n  Tenant/n1:80 {{\n   addr 192.0.2.10\n   pool-name /Tenant/web\n   port 80\n   serverside.tot-conns {connections}\n  }}\n }}\n tm-name /Tenant/web\n}}\n"
        ),
        "cd / ; show ltm rule /Tenant/web raw field-fmt" => format!(
            "ltm rule Tenant/web:HTTP_REQUEST:500 {{\n event-type HTTP_REQUEST\n priority 500\n tm-name /Tenant/web\n total-executions {connections}\n}}\n"
        ),
        _ => return None,
    })
}

fn answer(stdout: String) -> TmshReply {
    TmshReply {
        stdout,
        exit: Some(0),
        ..TmshReply::default()
    }
}

fn refused(stderr: &str) -> TmshReply {
    TmshReply {
        stderr: stderr.into(),
        exit: Some(1),
        ..TmshReply::default()
    }
}

impl TmshCarrier for Fixture {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let as3 = bigip_transport_fixture::without_as3_tmsh;
        if let Some(reply) = request.command.as_deref().and_then(as3) {
            return Ok(reply);
        }
        let mut state = self.state.lock().unwrap();
        let command = request.command.as_deref().unwrap();
        if let Some(text) = row(command, state.connections) {
            return Ok(if state.exists {
                // Traffic never stops, so no two reads agree.
                state.connections += 1;
                answer(text)
            } else {
                refused("01020036:3: The requested object (/Tenant/web) was not found.")
            });
        }
        match command {
            "show sys version" => {
                return Ok(answer(
                    "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n".into(),
                ));
            }
            "list /cm device recursive self-device base-mac" if !state.lists_devices => {
                return Ok(answer(String::new()));
            }
            "list /cm device recursive self-device base-mac" => {
                return Ok(answer(format!(
                    "cm device /Common/a.example {{\n self-device true\n base-mac {}\n}}\n",
                    state.member
                )));
            }
            "cd / ; list sys folder /Tenant all-properties" => {
                return Ok(answer("sys folder /Tenant { }\n".into()));
            }
            _ => {}
        }
        assert!(command.starts_with("reset-stats "), "{command}");
        state.sent.push(command.into());
        if matches!(self.reply, Reply::Acknowledge | Reply::LoseAfterEffect) {
            state.connections = self.traffic;
        }
        match self.reply {
            Reply::Acknowledge => Ok(answer(String::new())),
            Reply::Deny => Ok(refused(
                "01070822:3: Access Denied: the user cannot run this command",
            )),
            Reply::LoseAfterEffect | Reply::LoseBeforeEffect => {
                Err(
                    Problem::new(Class::Unavailable, "fixture.lost-reply", "lost reply")
                        .delivered(Delivery::MaybeDelivered),
                )
            }
        }
    }

    fn protects_replies(&self) -> bool {
        true
    }
}

impl Recorder for Fixture {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.state.lock().unwrap().receipts.push(receipt.clone());
        Ok(())
    }
}

/// The REST answers of 21.1.0.4 to a manager of one partition.
struct Rest(Arc<Fixture>);

impl HttpExchange for Rest {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if let Some(reply) = bigip_transport_fixture::without_as3(request) {
            return Ok(reply);
        }
        assert_eq!(request.method, "GET", "{}", request.path);
        let member = self.0.state.lock().unwrap().member;
        let body = match &*request.path {
            "/mgmt/tm/cm/device?$select=selfDevice,baseMac" => {
                json!({"items": [{"selfDevice": "true", "baseMac": member}]})
            }
            path => panic!("unexpected GET {path}"),
        };
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

fn device(fixture: &Arc<Fixture>) -> Device {
    let driver = TmshDriver::new(Connection::tmsh(fixture.clone()));
    Adaptor::open([("edge", Driver::from(driver))], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

fn reset(kind: Counted) -> CounterReset {
    CounterReset {
        kind,
        name: "/Tenant/web".into(),
    }
}

fn unit(fixture: &Arc<Fixture>, kind: Counted) -> Unit {
    let mut tx = device(fixture).reset_counters(&reset(kind), None).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    unproven::check(&preview);
    preview.units_for_execution()[0].clone()
}

fn submit(fixture: &Arc<Fixture>, unit: &Unit) -> Outcome {
    TmshCodec::new(fixture.clone()).submit(&Call::new(), unit, "run", "attempt", &**fixture)
}

const KINDS: [(Counted, &str); 3] = [
    (Counted::Virtual, "reset-stats ltm virtual /Tenant/web"),
    (Counted::Pool, "reset-stats ltm pool /Tenant/web"),
    (Counted::Rule, "reset-stats ltm rule /Tenant/web"),
];

#[test]
fn a_reset_needs_consent_and_a_capability_record() {
    let call = Call::new();
    for (kind, command) in KINDS {
        let fixture = fixture(Reply::Acknowledge, 0);
        let mut tx = device(&fixture).reset_counters(&reset(kind), None).unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.units[0].native, command);
        assert!(
            preview.irreversible[0]
                .message
                .contains("nothing brings the old values back")
        );
        let forbids = call.clone().forbid_irreversible();
        for (accepted, call, code) in [
            (false, &call, "bigip.qualify.irreversible"),
            (true, &forbids, "bigip.call.irreversible"),
        ] {
            let refused = preview.admit_irreversible(accepted, call).unwrap_err();
            assert_eq!(refused.code, code);
        }
        preview.admit_irreversible(true, &call).unwrap();
        tx.accept_irreversible();
        assert_eq!(
            tx.submit(&call).unwrap_err().problem().code,
            "bigip.qualify.capability"
        );
        assert_eq!(fixture.state.lock().unwrap().sent, [] as [String; 0]);
    }
}

#[test]
fn a_manager_of_one_partition_gets_the_local_device_over_rest() {
    let call = Call::new();
    let fixture = fixture(Reply::Acknowledge, 0);
    let listed = unit(&fixture, Counted::Virtual);
    fixture.state.lock().unwrap().lists_devices = false;

    let Outcome::NotCommitted { cause, .. } = submit(&fixture, &listed) else {
        panic!("an empty list is no answer");
    };
    assert!(cause.message.contains("add a REST driver"), "{cause}");
    assert_eq!(fixture.state.lock().unwrap().sent, [] as [String; 0]);

    let codec = TmshCodec::new(fixture.clone()).with_rest(Arc::new(Rest(fixture.clone())));
    let outcome = codec.submit(&call, &listed, "run", "attempt", &*fixture);
    assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
    let state = fixture.state.lock().unwrap();
    assert_eq!(state.sent, [KINDS[0].1]);
    let receipt = state.receipts[0].to_json();
    assert!(
        receipt.to_string().contains("baseMac:02:00:00:00:00:01"),
        "{receipt}"
    );
}

#[test]
fn live_traffic_does_not_stop_or_hide_a_reset() {
    for (kind, command) in KINDS {
        for traffic in [0, 900_000] {
            let fixture = fixture(Reply::Acknowledge, traffic);
            let unit = unit(&fixture, kind);
            let outcome = submit(&fixture, &unit);
            assert!(matches!(outcome, Outcome::Committed { .. }), "{outcome:?}");
            let state = fixture.state.lock().unwrap();
            assert_eq!(state.sent, [command]);
            for receipt in &state.receipts {
                assert_eq!(
                    Receipt::from_json(&receipt.to_json()).as_ref(),
                    Some(receipt)
                );
            }
        }
    }
}

#[test]
fn an_object_that_is_absent_is_never_reset() {
    let call = Call::new();
    let fixture = fixture(Reply::Acknowledge, 0);
    let reviewed = unit(&fixture, Counted::Virtual);
    fixture.state.lock().unwrap().exists = false;
    assert!(matches!(
        submit(&fixture, &reviewed),
        Outcome::NotCommitted {
            proof: Proof::Stale,
            ..
        }
    ));
    let mut tx = device(&fixture)
        .reset_counters(&reset(Counted::Virtual), None)
        .unwrap();
    tx.load(&call).unwrap();
    assert_eq!(
        tx.preview().blockers[0].code,
        "bigip.preview.incomplete-baseline"
    );
    assert_eq!(fixture.state.lock().unwrap().sent, [] as [String; 0]);
}

#[test]
fn a_pattern_is_not_an_object() {
    for name in ["/Tenant/*", "web", "/Tenant/web*"] {
        let reset = CounterReset {
            kind: Counted::Virtual,
            name: name.into(),
        };
        let error = device(&fixture(Reply::Acknowledge, 0))
            .reset_counters(&reset, None)
            .err()
            .unwrap();
        assert_eq!(error.problem().class, Class::Invalid, "{name}");
    }
}

#[test]
fn a_role_without_rights_is_refused() {
    let fixture = fixture(Reply::Deny, 0);
    let unit = unit(&fixture, Counted::Virtual);
    assert!(matches!(submit(&fixture, &unit), Outcome::Refused { .. }));
}

struct JournalReceipt<'a> {
    store: &'a FileStore,
    run: &'a str,
}

impl Recorder for JournalReceipt<'_> {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        let mut record = self.store.get(self.run)?.unwrap();
        record.attempts[0].receipt = Some(receipt.to_json());
        self.store.put(&record)
    }
}

/// Submits once, then opens the journal again and recovers.
fn recover(name: &str, fixture: &Arc<Fixture>, kind: Counted, member: &'static str) -> RunState {
    let call = Call::new();
    let mut tx = device(fixture)
        .reset_counters(&reset(kind), Some("reset"))
        .unwrap();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    let edits: Vec<_> = tx.edits().cloned().collect();
    let codec = Arc::new(TmshCodec::new(fixture.clone()));
    let appliance = Appliance::new(
        "edge",
        Bound::Codec(codec.clone()),
        Some(Writes {
            source: codec.clone(),
            transactions: codec.clone(),
        }),
    );
    let path = std::env::temp_dir().join(format!("bigip-reset-{}-{name}", std::process::id()));
    let run = {
        let store = FileStore::open(&path).unwrap();
        let run = Executor::new(&store, &appliance)
            .admit("reset", &preview, &edits)
            .unwrap();
        let unit = &preview.units_for_execution()[0];
        let attempt = format!("{}.1", run.0);
        let mut record = store.get(&run.0).unwrap().unwrap();
        record.attempts.push(AttemptRecord {
            id: attempt.clone(),
            unit: unit.to_json(),
            receipt: None,
            revoked: false,
            index: 0,
        });
        store.put(&record).unwrap();
        let recorder = JournalReceipt {
            store: &store,
            run: &run.0,
        };
        codec.submit(&call, unit, &run.0, &attempt, &recorder);
        run
    };
    fixture.state.lock().unwrap().member = member;
    let store = FileStore::open(&path).unwrap();
    let state = Executor::new(&store, &appliance)
        .drive(&call, &run)
        .unwrap()
        .state;
    std::fs::remove_dir_all(path).unwrap();
    state
}

#[test]
fn a_lost_reset_settles_only_from_a_lower_counter_and_never_goes_again() {
    let (this, other) = ("02:00:00:00:00:01", "02:00:00:00:00:02");
    for (index, (reply, traffic, member, expected)) in [
        (Reply::Acknowledge, 900_000, this, RunState::Committed),
        (Reply::LoseAfterEffect, 7, this, RunState::Satisfied),
        (Reply::LoseAfterEffect, 900_000, this, RunState::InDoubt),
        (Reply::LoseBeforeEffect, 0, this, RunState::InDoubt),
        (Reply::LoseAfterEffect, 7, other, RunState::InDoubt),
    ]
    .into_iter()
    .enumerate()
    {
        for (kind, command) in KINDS {
            let fixture = fixture(reply, traffic);
            let state = recover(&format!("{index}-{kind:?}"), &fixture, kind, member);
            assert_eq!(state, expected, "{reply:?} {traffic} {kind:?}");
            assert_eq!(fixture.state.lock().unwrap().sent, [command]);
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions, Unit};
use bigip_control::baseline::network::{Service, Settings};
use bigip_control::blocking::{Adaptor, Device, Drivers, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Problem};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

const DNS: &str = "list /sys dns all-properties";
const NTP: &str = "list /sys ntp all-properties";
const CHANGE: &str = "modify /sys dns search replace-all-with { b.example a.example }";

#[derive(Clone, Copy)]
enum Reply {
    Acknowledge,
    LoseAfterChange,
    LoseBeforeChange,
}

struct Fixture {
    state: AtomicU8,
    sends: AtomicU8,
    reply: Reply,
    receipt: Mutex<Option<Receipt>>,
}

impl Fixture {
    fn new(reply: Reply) -> Arc<Self> {
        Arc::new(Self {
            state: AtomicU8::new(0),
            sends: AtomicU8::new(0),
            reply,
            receipt: Mutex::new(None),
        })
    }
}

impl Recorder for Fixture {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        *self.receipt.lock().unwrap() = Some(receipt.clone());
        Ok(())
    }
}

impl TmshCarrier for Fixture {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let stdout = match request.command.as_deref() {
            Some(DNS) => {
                let search = match self.state.load(SeqCst) {
                    0 => "search none",
                    1 => "search { b.example a.example }",
                    2 => "search { unrelated.example }",
                    3 => "",
                    4 => "search none\n search { other.example }",
                    _ => panic!("unexpected DNS state"),
                };
                format!(
                    "sys dns {{\n include \"sensitive-system-text\"\n name-servers {{ 192.0.2.2 192.0.2.1 }}\n number-of-dots 0\n {search}\n}}\n"
                )
            }
            Some(NTP) => "sys ntp {\n servers none\n timezone America/Los_Angeles\n}\n".into(),
            Some("show sys version") => {
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n".into()
            }
            Some(CHANGE) => {
                assert_eq!(
                    *self.receipt.lock().unwrap(),
                    Some(Receipt::Single {
                        step: 1,
                        sent: true
                    })
                );
                assert_eq!(self.sends.fetch_add(1, SeqCst), 0);
                if !matches!(self.reply, Reply::LoseBeforeChange) {
                    self.state.store(1, SeqCst);
                }
                if !matches!(self.reply, Reply::Acknowledge) {
                    return Err(Problem::new(
                        Class::Unavailable,
                        "fixture.lost-reply",
                        "lost reply",
                    )
                    .delivered(Delivery::MaybeDelivered));
                }
                String::new()
            }
            command => panic!("unexpected tmsh command {command:?}"),
        };
        Ok(TmshReply {
            stdout,
            exit: Some(0),
            ..TmshReply::default()
        })
    }

    fn protects_replies(&self) -> bool {
        true
    }
}

fn device(fixture: &Arc<Fixture>) -> Device {
    let driver = TmshDriver::new(Connection::tmsh(fixture.clone()));
    Adaptor::open([("edge", Drivers::from(driver))], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

fn settings() -> Settings {
    Settings::Dns {
        name_servers: None,
        search: Some(vec!["B.example.".into(), "a.example".into()]),
    }
}

fn draft_unit(fixture: &Arc<Fixture>) -> Unit {
    let mut tx = device(fixture).network_baseline(&settings(), None).unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    preview.units_for_execution()[0].clone()
}

#[test]
fn the_preview_manages_only_selected_lists_and_reports_effects() {
    let fixture = Fixture::new(Reply::Acknowledge);
    let device = device(&fixture);
    let call = Call::new();
    assert_eq!(
        device.network_settings(&call, Service::Dns).unwrap(),
        Settings::Dns {
            name_servers: Some(vec!["192.0.2.2".into(), "192.0.2.1".into()]),
            search: Some(vec![])
        }
    );
    let reported = device.network_settings(&call, Service::Ntp).unwrap();
    assert_eq!(
        reported,
        Settings::Ntp {
            servers: Some(vec![])
        }
    );
    let mut noop = device.network_baseline(&reported, None).unwrap();
    noop.load(&call).unwrap();
    assert_eq!(noop.preview().units, [] as [bigip_adaptor::UnitPreview; 0]);

    let mut tx = device.network_baseline(&settings(), None).unwrap();
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    assert_eq!(preview.units[0].native, CHANGE);
    assert_eq!(preview.units[0].writes, ["device.management.dns.search"]);
    assert!(preview.units_for_execution()[0].device_wide());
    assert_eq!(preview.irreversible.len(), 1);
    tx.accept_irreversible();
    assert_eq!(
        tx.submit(&call).unwrap_err().problem().code,
        "bigip.qualify.capability"
    );
    assert_eq!(fixture.sends.load(SeqCst), 0);
}

#[test]
fn missing_and_ambiguous_baselines_block_an_edit() {
    let call = Call::new();
    for state in [3, 4] {
        let fixture = Fixture::new(Reply::Acknowledge);
        fixture.state.store(state, SeqCst);
        let mut tx = device(&fixture)
            .network_baseline(&settings(), None)
            .unwrap();
        tx.load(&call).unwrap();
        assert_eq!(
            tx.preview().blockers[0].code,
            "bigip.preview.incomplete-baseline"
        );
    }
    let fixture = Fixture::new(Reply::Acknowledge);
    let device = device(&fixture);
    for value in ["x.example }", "-q", "x.example;quit"] {
        assert!(
            device
                .network_baseline(
                    &Settings::Ntp {
                        servers: Some(vec![value.into()])
                    },
                    None
                )
                .is_err()
        );
    }
    assert!(
        device
            .network_baseline(
                &Settings::Dns {
                    name_servers: Some(vec!["host.example".into()]),
                    search: None
                },
                None
            )
            .is_err()
    );
}

#[test]
fn stale_and_lost_changes_cannot_send_twice() {
    let call = Call::new();
    let stale = Fixture::new(Reply::Acknowledge);
    let unit = draft_unit(&stale);
    stale.state.store(2, SeqCst);
    assert!(matches!(
        TmshCodec::new(stale.clone()).submit(&call, &unit, "run", "attempt", &*stale),
        Outcome::NotCommitted {
            proof: Proof::Stale,
            ..
        }
    ));
    assert_eq!(stale.sends.load(SeqCst), 0);
    assert!(stale.receipt.lock().unwrap().is_none());

    for reply in [
        Reply::Acknowledge,
        Reply::LoseAfterChange,
        Reply::LoseBeforeChange,
    ] {
        let fixture = Fixture::new(reply);
        let unit = draft_unit(&fixture);
        let first =
            TmshCodec::new(fixture.clone()).submit(&call, &unit, "run", "attempt", &*fixture);
        let saved = fixture.receipt.lock().unwrap().clone().unwrap().to_json();
        let receipt = Receipt::from_json(&saved).unwrap();
        let fresh =
            TmshCodec::new(fixture.clone()).resolve(&call, &unit, "run", "attempt", Some(&receipt));
        match reply {
            Reply::Acknowledge => {
                assert!(matches!(first, Outcome::Committed { .. }));
                assert!(matches!(fresh, Outcome::Committed { .. }));
            }
            Reply::LoseAfterChange => {
                assert!(matches!(first, Outcome::InDoubt { .. }));
                assert!(matches!(fresh, Outcome::Satisfied { .. }));
            }
            Reply::LoseBeforeChange => {
                assert!(matches!(first, Outcome::InDoubt { .. }));
                assert!(matches!(fresh, Outcome::InDoubt { .. }));
            }
        }
        assert_eq!(fixture.sends.load(SeqCst), 1);
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    net::IpAddr,
    num::NonZeroU16,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use bigip_call::clock::wall_time;
use bigip_control::{
    Call, Class, Delivery, Problem,
    blocking::{Adaptor, CacheOptions, Device, Driver, ListDriver, ListRule, Providers},
    driver::tmsh::TmshDriver,
    stats::persistence::{PersistenceAddress, PersistenceQuery},
    transport::Connection,
};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

const CLIENT: &str = "cd / ; show ltm persistence persist-records client-addr 192.0.2.10%0";
const NODE: &str = "cd / ; show ltm persistence persist-records node-addr 2001:db8::1%12";
const MEMBER: &str = "cd / ; show ltm persistence persist-records pool /Tenant/App/web node-addr 2001:db8::1%12 node-port 8443";
const EMPTY: &str = "\nSys::Persistent Connections\nTotal records returned: 0\n";
const MEMBERS: &str = "list /cm device recursive self-device base-mac";
const VERSION: &str = "show sys version";

struct Fixture {
    protected: bool,
    changes: bool,
    result: Result<TmshReply, Problem>,
    reads: AtomicUsize,
    commands: Mutex<Vec<String>>,
}

impl Fixture {
    fn new(text: &str) -> Self {
        Self {
            protected: true,
            changes: false,
            result: Ok(reply(text)),
            reads: AtomicUsize::new(0),
            commands: Mutex::default(),
        }
    }
}

fn reply(text: &str) -> TmshReply {
    TmshReply {
        stdout: text.into(),
        stderr: String::new(),
        exit: Some(0),
    }
}

impl TmshCarrier for Fixture {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        assert!(!request.secret && request.input.is_none());
        let command = request.command.as_deref().unwrap();
        if let Some(reply) = bigip_transport_fixture::without_as3_tmsh(command) {
            return Ok(reply);
        }
        self.commands.lock().unwrap().push(command.into());
        match command {
            MEMBERS => {
                let member = if self.changes && self.reads.load(Ordering::Relaxed) != 0 {
                    "02:00:00:00:00:02"
                } else {
                    "02:00:00:00:00:01"
                };
                Ok(reply(&format!(
                    "cm device /Common/a.example {{\n self-device true\n base-mac {member}\n}}\n"
                )))
            }
            VERSION => Ok(reply(
                "Sys::Version\nMain Package\n  Version  21.1.0.4\n  Build    0.0.3\n",
            )),
            CLIENT | NODE | MEMBER => {
                self.reads.fetch_add(1, Ordering::Relaxed);
                self.result.clone()
            }
            _ => panic!("unexpected command: {command}"),
        }
    }

    fn protects_replies(&self) -> bool {
        self.protected
    }
}

fn device(fixture: &Arc<Fixture>) -> Device {
    let source = Driver::from(TmshDriver::new(Connection::tmsh(fixture.clone())));
    let secondary_fixture = Arc::new(Fixture {
        protected: fixture.protected,
        ..Fixture::new(EMPTY)
    });
    let secondary =
        Driver::from(TmshDriver::new(Connection::tmsh(secondary_fixture))).named("secondary");
    let source = Driver::from(ListDriver::new([source, secondary], ListRule::Ordered))
        .cached(CacheOptions::new(Duration::from_secs(60)));
    let device = Adaptor::open([("edge", source)], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap();
    fixture.commands.lock().unwrap().clear();
    device
}

fn address(ip: &str, domain: u32) -> PersistenceAddress {
    PersistenceAddress {
        ip: ip.parse::<IpAddr>().unwrap(),
        route_domain: Some(domain),
    }
}

#[test]
fn scoped_counts_are_fresh_and_attributed_through_the_driver_tree() {
    let fixture = Arc::new(Fixture::new(EMPTY));
    let device = device(&fixture);
    let begun = wall_time();
    for query in [
        PersistenceQuery::Client {
            address: address("192.0.2.10", 0),
        },
        PersistenceQuery::Node {
            address: address("2001:db8::1", 12),
        },
        PersistenceQuery::PoolMember {
            pool: "/Tenant/App/web".into(),
            address: address("2001:db8::1", 12),
            port: NonZeroU16::new(8443).unwrap(),
        },
        PersistenceQuery::Client {
            address: address("192.0.2.10", 0),
        },
    ] {
        let sample = device.persistence_count(&Call::new(), &query).unwrap();
        assert_eq!(sample.records, 0);
        assert_eq!(sample.query, query);
        assert_eq!(sample.device.member, "baseMac:02:00:00:00:00:01");
        assert_eq!(sample.device.version, "21.1.0.4");
        assert_eq!(sample.device.build, "0.0.3");
        assert!(sample.read_started_at >= begun && sample.read_started_at <= wall_time());
    }
    let commands = fixture.commands.lock().unwrap();
    let expected: Vec<_> = [CLIENT, NODE, MEMBER, CLIENT]
        .into_iter()
        .flat_map(|query| [MEMBERS, VERSION, query, MEMBERS, VERSION])
        .collect();
    assert_eq!(*commands, expected);
}

#[test]
fn incomplete_refused_or_foreign_evidence_never_becomes_zero() {
    let query = PersistenceQuery::Client {
        address: address("192.0.2.10", 0),
    };
    for (answer, code) in [
        (String::new(), "bigip.persistence.reply"),
        (
            "Total records returned: 0".into(),
            "bigip.persistence.reply",
        ),
        (
            format!("{EMPTY}Total records returned: 0"),
            "bigip.persistence.reply",
        ),
        (
            "Sys::Persistent Connections\nopaque-row\nTotal records returned: 0".into(),
            "bigip.persistence.reply",
        ),
        (
            "Sys::Persistent Connections\nTotal records returned: 3".into(),
            "bigip.persistence.reply",
        ),
        ("x".repeat(65_537), "bigip.persistence.byte-limit"),
    ] {
        let fixture = Arc::new(Fixture::new(&answer));
        let error = device(&fixture)
            .persistence_count(&Call::new(), &query)
            .unwrap_err();
        assert_eq!(error.problem().code, code);
        assert_eq!(fixture.reads.load(Ordering::Relaxed), 1);
    }
    let fixture = Arc::new(Fixture {
        changes: true,
        ..Fixture::new(EMPTY)
    });
    let error = device(&fixture)
        .persistence_count(&Call::new(), &query)
        .unwrap_err();
    assert_eq!(error.problem().code, "bigip.device.identity-changed");

    let fixture = Arc::new(Fixture {
        result: Err(
            Problem::new(Class::Unavailable, "bigip.transport.test", "fixture-key")
                .delivered(Delivery::MaybeDelivered),
        ),
        ..Fixture::new(EMPTY)
    });
    let error = device(&fixture)
        .persistence_count(&Call::new(), &query)
        .unwrap_err();
    assert_eq!(error.problem().delivery, Delivery::MaybeDelivered);
    assert!(!format!("{error:?}").contains("fixture-key"));
    assert_eq!(fixture.reads.load(Ordering::Relaxed), 1);
}

#[test]
fn native_rows_are_counted_and_never_exposed() {
    let fixture = Arc::new(Fixture::new(
        "Sys::Persistent Connections\nsource-address fixture-key 192.0.2.3:443 192.0.2.4:443\nTotal records returned: 1\n",
    ));
    let query = PersistenceQuery::Client {
        address: address("192.0.2.10", 0),
    };
    let sample = device(&fixture)
        .persistence_count(&Call::new(), &query)
        .unwrap();
    assert_eq!(sample.records, 1);
    assert!(
        !serde_json::to_string(&sample)
            .unwrap()
            .contains("fixture-key")
    );

    let fixture = Arc::new(Fixture {
        protected: false,
        ..Fixture::new(EMPTY)
    });
    let device = device(&fixture);
    let error = device.persistence_count(&Call::new(), &query).unwrap_err();
    assert_eq!(error.problem().class, Class::Denied);
    let invalid = PersistenceQuery::PoolMember {
        pool: "/Tenant/web\nrecord".into(),
        address: address("192.0.2.10", 0),
        port: NonZeroU16::new(443).unwrap(),
    };
    assert_eq!(
        device
            .persistence_count(&Call::new(), &invalid)
            .unwrap_err()
            .problem()
            .class,
        Class::Invalid
    );
    assert!(fixture.commands.lock().unwrap().is_empty());
}

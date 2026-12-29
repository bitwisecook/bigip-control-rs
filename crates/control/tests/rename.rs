// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A rename of a pool that a virtual server uses, as one native transaction:
//! the pool with its new name, the new link, and the delete of the old pool.

use bigip_control::blocking::{Adaptor, Device, Providers, Transaction};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, pool};
use bigip_transport_fixture::{Device as Fixture, Point};

const OLD: &str = "/P/blue";
const NEW: &str = "/P/azure";
const SERVER: &str = "/P/web";
/// Each driver, and the exchange that commits.
const DRIVERS: [(&str, &str, &str); 2] = [
    ("rest", "PATCH", "/mgmt/tm/transaction/"),
    ("tmsh", "TMSH", "submit cli transaction"),
];
const MEMBERS: [(&str, i64); 2] = [("/P/a:80", 1), ("/P/b:443", 7)];

fn lab(driver: &str) -> (Fixture, Adaptor, Device) {
    let fixture = Fixture::with_pool(OLD, &MEMBERS);
    fixture.add_listener(SERVER, "192.0.2.9:80");
    let providers = Providers::in_memory();
    let adaptor = if driver == "rest" {
        let rest = RestDriver::new(Connection::exchange(fixture.clone()));
        Adaptor::open([("east-a", rest)], providers)
    } else {
        let tmsh = TmshDriver::new(Connection::tmsh(fixture.clone()));
        Adaptor::open([("east-a", tmsh)], providers)
    };
    let adaptor = adaptor.unwrap();
    let device = adaptor.device("east-a").unwrap();
    let mut tx = device.transaction(None);
    tx.set(&pool(OLD), &["load-balancing-mode"], "ratio-member".into());
    tx.set(&server(), &["default-pool"], OLD.into());
    assert!(tx.commit(&Call::new()).unwrap().is_committed());
    (fixture, adaptor, device)
}

fn server() -> ObjectRef {
    ObjectRef::new("ltm/virtual", SERVER)
}

fn renamed(device: &Device) -> Transaction {
    let (old, new) = (pool(OLD), pool(NEW));
    let mut tx = device.transaction(Some("rename"));
    tx.add(
        &new,
        [("load-balancing-mode".into(), "ratio-member".into())],
    );
    for (member, ratio) in MEMBERS {
        tx.add(
            &new.clone().part("ltm/pool/members", member),
            [("ratio".into(), ratio.into())],
        );
    }
    tx.set(&server(), &["default-pool"], NEW.into());
    tx.delete(&old);
    tx
}

/// Whether only the pool with this name is there, with its mode and members,
/// and the virtual server uses it.
fn assert_only(fixture: &Fixture, name: &str, other: &str, what: &str) {
    let state = fixture.state();
    assert!(!state.pools.contains_key(other), "{what}");
    let pool = &state.pools[name];
    assert_eq!(pool.mode, "ratio-member", "{what}");
    let members = pool
        .members
        .iter()
        .map(|(name, m)| (name.as_str(), m.ratio));
    assert_eq!(members.collect::<Vec<_>>(), MEMBERS, "{what}");
    assert_eq!(state.virtual_fields[SERVER]["pool"], name, "{what}");
}

#[test]
fn a_rename_and_its_revert_are_one_commit_each() {
    let call = Call::new();
    for (driver, ..) in DRIVERS {
        let (fixture, _, device) = lab(driver);
        let before = fixture.state().commits;
        let outcome = renamed(&device).commit(&call).unwrap();
        assert!(outcome.is_committed(), "{driver}");
        assert_eq!(fixture.state().commits, before + 1, "{driver}");
        assert_only(&fixture, NEW, OLD, driver);

        assert!(outcome.revert(&call).unwrap().is_committed(), "{driver}");
        assert_eq!(fixture.state().commits, before + 2, "{driver}");
        assert_only(&fixture, OLD, NEW, driver);
    }
}

#[test]
fn a_delete_without_the_new_link_changes_nothing() {
    for (driver, ..) in DRIVERS {
        let (fixture, _, device) = lab(driver);
        let mut tx = device.transaction(None);
        tx.delete(&pool(OLD));
        let error = tx.commit(&Call::new()).unwrap_err();
        assert_eq!(
            error.problem().native.message_id.as_deref(),
            Some("01070265"),
            "{driver}"
        );
        assert_only(&fixture, OLD, NEW, driver);
    }
}

#[test]
fn a_rename_with_a_lost_reply_is_settled_and_not_sent_again() {
    let call = Call::new();
    for (driver, method, part) in DRIVERS {
        let (fixture, adaptor, device) = lab(driver);
        let before = fixture.state().commits;
        let mut tx = renamed(&device);
        tx.load(&call).unwrap();
        fixture.fault_at(method, part, Point::AfterApply);
        // tmsh settles by the fence at once, and REST at the recovery.
        let run = match tx.commit(&call) {
            Ok(outcome) => outcome.run().clone(),
            Err(Error::InDoubt(doubt)) if driver == "rest" => {
                adaptor.recover(&call).unwrap();
                adaptor.run(&doubt.run.to_string()).unwrap()
            }
            Err(error) => panic!("{driver}: {error:?}"),
        };
        assert!(run.outcome(&call).unwrap().is_committed(), "{driver}");
        assert_eq!(fixture.state().commits, before + 1, "{driver}");
        assert_only(&fixture, NEW, OLD, driver);
    }
}

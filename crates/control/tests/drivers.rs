// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One device through more than one driver, as layers.md "One object across
//! drivers" specifies: a read uses the next driver only after `NotSent`, and
//! a change that one driver cannot carry runs as ordered groups, each with
//! its readback.

use std::sync::Arc;

use bigip_control::blocking::{self, Driver, Drivers, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Error, ObjectRef, pool};
use bigip_transport_fixture::{Device, Point};
use serde_json::Value;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const PROBE: &str = "/P/probe";

fn device() -> Device {
    let device = Device::with_pool(POOL, &[(WEB1, 2), ("/P/web2:8443", 1)]).verified();
    device.add_monitor(PROBE, 5);
    device
}

fn resolver() -> Arc<dyn bigip_control::secret::SecretResolver> {
    Arc::new(|lookup: &bigip_control::secret::SecretLookup| {
        Ok((lookup.location == "probe-v1").then(|| "dummy-one".to_owned().into()))
    })
}

fn open(drivers: Drivers) -> Result<blocking::Adaptor, Error> {
    blocking::Adaptor::open(
        [("east-a", drivers)],
        Providers::in_memory().secrets(resolver()),
    )
}

fn tmsh_then_rest(device: &Device) -> Drivers {
    Drivers::from([
        Driver::from(TmshDriver::new(Connection::tmsh(device.clone()))),
        Driver::from(RestDriver::new(Connection::exchange(device.clone()))),
    ])
}

/// The routes of the units of a preview, in order.
fn routes(preview: &Value) -> Vec<String> {
    preview["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["route"].as_str().unwrap().to_owned())
        .collect()
}

fn change(adaptor: &blocking::Adaptor) -> Result<blocking::Transaction, Error> {
    let probe = ObjectRef::new("ltm/monitor/http", PROBE);
    let mut tx = adaptor.device("east-a")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    let token = bigip_control::secret::SecretToken::new("probe-v1").expect("a valid token");
    tx.secret(&probe, &["password"], token);
    tx.accept_irreversible();
    Ok(tx)
}

#[test]
fn a_change_that_one_driver_carries_whole_stays_one_switch() -> Result<(), Error> {
    let device = device();
    let adaptor = open(tmsh_then_rest(&device))?;
    let call = Call::new();
    let mut tx = change(&adaptor)?;
    tx.load(&call)?;
    // tmsh is first, but only REST carries the secret of the monitor. REST
    // also carries the pool, so the whole change is one switch through
    // REST, with no groups.
    let preview = tx.preview().to_json();
    assert!(
        routes(&preview)
            .iter()
            .all(|r| r != "route:tmsh-transaction:1"),
        "{preview}"
    );
    assert_eq!(preview["groups"], serde_json::json!([]));
    let commits = device.state().commits;
    let outcome = tx.commit(&call)?;
    assert!(outcome.is_committed(), "{outcome:?}");
    assert_eq!(device.ratio(POOL, WEB1), Some(7));
    assert_eq!(
        device.state().monitors[PROBE].password.as_deref(),
        Some("dummy-one")
    );
    assert_eq!(
        device.state().commits,
        commits + 1,
        "one native transaction"
    );
    Ok(())
}

#[test]
fn a_change_that_the_first_driver_carries_stays_in_one_group() -> Result<(), Error> {
    let device = device();
    let adaptor = open(Drivers::from([
        Driver::from(RestDriver::new(Connection::exchange(device.clone()))),
        Driver::from(TmshDriver::new(Connection::tmsh(device.clone()))),
    ]))?;
    let call = Call::new();
    let mut tx = change(&adaptor)?;
    tx.load(&call)?;
    let preview = tx.preview().to_json();
    assert!(
        routes(&preview)
            .iter()
            .all(|r| r != "route:tmsh-transaction:1"),
        "{preview}"
    );
    assert!(tx.commit(&call)?.is_committed());
    // tmsh reads the identity, and changes nothing.
    assert!(
        !device
            .state()
            .log
            .iter()
            .any(|(m, c)| m == "TMSH" && c.contains("cli transaction"))
    );
    Ok(())
}

#[test]
fn a_read_uses_the_next_driver_only_after_not_sent() -> Result<(), Error> {
    let device = device();
    let adaptor = open(Drivers::from([
        Driver::from(RestDriver::new(Connection::exchange(device.clone()))),
        Driver::from(TmshDriver::new(Connection::tmsh(device.clone()))),
    ]))?;
    // Each try of the REST read fails before the request.
    for _ in 0..3 {
        device.fault_at("GET", "/mgmt/tm/ltm/pool", Point::BeforeSend);
    }
    let call = Call::new();
    let view = adaptor.device("east-a")?.load(&call, vec![pool(POOL)])?;
    assert!(view.observation(&pool(POOL)).is_some());
    // The three tries of REST were not sent, so tmsh read the pool.
    let log = device.state().log.clone();
    let tmsh = log
        .iter()
        .position(|(m, c)| m == "TMSH" && c.contains("list ltm pool"))
        .expect("tmsh read the pool");
    assert_eq!(
        log[..tmsh].iter().filter(|(m, _)| m == "GET").count(),
        3,
        "{log:?}"
    );

    // A reply that may have come is not `NotSent`: no fallback.
    let device = self::device();
    let adaptor = open(Drivers::from([
        Driver::from(RestDriver::new(Connection::exchange(device.clone()))),
        Driver::from(TmshDriver::new(Connection::tmsh(device.clone()))),
    ]))?;
    for _ in 0..3 {
        device.fault_at("GET", "/mgmt/tm/ltm/pool", Point::AfterSend);
    }
    let error = adaptor
        .device("east-a")?
        .load(&call, vec![pool(POOL)])
        .expect_err("no fallback after a request");
    assert_eq!(error.problem().class, Class::Unavailable);
    assert!(!device.state().log.iter().any(|(m, _)| m == "TMSH"));
    Ok(())
}

#[test]
fn a_lost_reply_resolves_through_the_driver_that_sent_the_unit() -> Result<(), Error> {
    let device = device();
    let adaptor = open(tmsh_then_rest(&device))?;
    let call = Call::new();
    // The REST commit applies, and its reply is lost.
    device.fault_at("PATCH", "/mgmt/tm/transaction/", Point::AfterApply);
    let error = change(&adaptor)?
        .commit(&call)
        .expect_err("the reply is lost");
    let Error::InDoubt(doubt) = error else {
        panic!("{error:?}");
    };
    adaptor.recover(&call)?;
    let outcome = adaptor.run(&doubt.run.0)?.outcome(&call)?;
    assert!(outcome.is_committed(), "{outcome:?}");
    assert_eq!(device.ratio(POOL, WEB1), Some(7));
    // The REST transaction went one time.
    let commits = device
        .state()
        .log
        .iter()
        .filter(|(m, p)| m == "PATCH" && p.contains("/mgmt/tm/transaction/"))
        .count();
    assert_eq!(commits, 1);
    Ok(())
}

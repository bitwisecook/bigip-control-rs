// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The transport faults of errors.md "Tests": the fixture closes, delays or
//! loses each exchange at each point. A `once` step is never sent two times,
//! a read succeeds after a fault in its budget, and a create that finds an
//! equal object owns nothing and reverts nothing.

use std::time::Duration;

use bigip_control::blocking::{self, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Error, ObjectRef, Value, pool};
use bigip_transport_fixture::{Device, Point};
use serde_json::json;

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const COMMIT: &str = "/mgmt/tm/transaction/";

fn fixture() -> Device {
    Device::with_pool(POOL, &[(WEB1, 2), ("/P/web2:8443", 1)])
}

fn open(device: &Device) -> Result<blocking::Adaptor, Error> {
    blocking::Adaptor::open(
        [(
            "east-a",
            RestDriver::new(Connection::exchange(device.clone())),
        )],
        Providers::in_memory(),
    )
}

fn sent(device: &Device, method: &str, path: &str) -> usize {
    device
        .state()
        .log
        .iter()
        .filter(|(m, p)| m == method && p.contains(path))
        .count()
}

fn change(adaptor: &blocking::Adaptor, ratio: i64) -> Result<blocking::Transaction, Error> {
    let mut tx = adaptor.device("east-a")?.transaction(None);
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(ratio);
    });
    Ok(tx)
}

#[test]
fn a_read_succeeds_after_faults_in_its_budget() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device)?;
    let call = Call::new();
    let mut tx = change(&adaptor, 5)?;
    tx.load(&call)?;
    let reads = sent(&device, "GET", "/mgmt/tm/ltm/pool");
    // A read goes again after each delivery: not sent, and closed after
    // the request.
    let device = fixture();
    let adaptor = open(&device)?;
    device.fault_at("GET", "/mgmt/tm/ltm/pool", Point::BeforeSend);
    device.fault_at("GET", "/mgmt/tm/ltm/pool", Point::AfterSend);
    let mut tx = change(&adaptor, 5)?;
    tx.load(&call)?;
    assert_eq!(sent(&device, "GET", "/mgmt/tm/ltm/pool"), reads + 2);
    assert!(tx.commit(&call)?.is_committed());
    assert_eq!(device.ratio(POOL, WEB1), Some(5));
    Ok(())
}

#[test]
fn a_read_after_its_budget_fails_with_each_try() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device)?;
    for _ in 0..3 {
        device.fault_at("GET", "/mgmt/tm/ltm/pool", Point::BeforeSend);
    }
    let mut tx = change(&adaptor, 5)?;
    let error = tx.load(&Call::new()).expect_err("three faults");
    let problem = error.problem();
    assert_eq!(problem.class, Class::Unavailable, "{problem:?}");
    assert_eq!(problem.native.attempts.len(), 3, "{problem:?}");
    assert!(
        problem
            .native
            .attempts
            .iter()
            .all(|t| t.delivery == Delivery::NotSent)
    );
    assert_eq!(problem.native.source.as_deref(), Some("driver:rest"));
    Ok(())
}

#[test]
fn a_slow_reply_within_the_deadline_is_a_reply_and_after_it_none() -> Result<(), Error> {
    let device = fixture();
    let adaptor = open(&device)?;
    device.fault_at(
        "GET",
        "/mgmt/tm/ltm/pool",
        Point::Delay(Duration::from_millis(30)),
    );
    let mut tx = change(&adaptor, 5)?;
    tx.load(&Call::within(Duration::from_secs(10)))?;

    let device = fixture();
    let adaptor = open(&device)?;
    device.fault_at(
        "GET",
        "/mgmt/tm/ltm/pool",
        Point::Delay(Duration::from_secs(5)),
    );
    let mut tx = change(&adaptor, 5)?;
    let error = tx
        .load(&Call::within(Duration::from_millis(100)))
        .expect_err("the deadline comes first");
    assert!(
        matches!(error.problem().class, Class::Deadline | Class::Unavailable),
        "{error:?}"
    );
    assert!(!error.retryable() || error.problem().class == Class::Unavailable);
    Ok(())
}

#[test]
fn a_commit_is_never_sent_two_times_at_any_point() -> Result<(), Error> {
    for (point, committed) in [
        (Point::BeforeSend, false),
        (Point::AfterSend, false),
        (Point::AfterApply, true),
    ] {
        let device = fixture();
        let adaptor = open(&device)?;
        let call = Call::new();
        let mut tx = change(&adaptor, 5)?;
        tx.load(&call)?;
        let before = sent(&device, "PATCH", COMMIT);
        device.fault_at("PATCH", COMMIT, point);
        let result = tx.commit(&call);
        assert_eq!(
            sent(&device, "PATCH", COMMIT),
            before + 1,
            "{point:?}: the commit went one time"
        );
        let ratio = if committed { 5 } else { 2 };
        assert_eq!(device.ratio(POOL, WEB1), Some(ratio), "{point:?}");
        match result {
            Ok(outcome) => assert_eq!(outcome.is_committed(), committed, "{point:?}"),
            // A commit that was possibly sent and not answered is in doubt
            // and not retryable. The recovery proves what became of it, and
            // nothing sends it again.
            Err(Error::InDoubt(doubt)) => {
                assert_ne!(point, Point::BeforeSend);
                assert!(!Error::InDoubt(doubt.clone()).retryable());
                adaptor.recover(&call)?;
                let outcome = adaptor.run(&doubt.run.0)?.outcome(&call);
                if committed {
                    // The transaction completed: the fence proves it.
                    assert!(outcome?.is_committed(), "{point:?}");
                } else {
                    // The recovery deleted the open transaction.
                    let error = outcome.unwrap_err();
                    assert_eq!(&*error.problem().code, "bigip.commit.lost");
                    assert!(error.retryable(), "{error:?}");
                }
            }
            Err(error) => {
                assert!(!committed, "{point:?}: {error:?}");
                // The run has the proof that nothing changed.
                assert_eq!(error.problem().delivery, Delivery::NotSent, "{point:?}");
                assert!(error.retryable(), "{point:?}");
            }
        }
        assert_eq!(sent(&device, "PATCH", COMMIT), before + 1, "{point:?}");
    }
    Ok(())
}

#[test]
fn a_create_that_finds_an_equal_object_owns_nothing_and_reverts_nothing() -> Result<(), Error> {
    const WAF: &str = "/P/waf1";
    const BULK: &str = "/mgmt/tm/asm/tasks/bulk";
    let device = Device::default();
    device.add_waf_policy_at("wpid", WAF, &json!({"enforcementMode": "blocking"}));
    let adaptor = open(&device)?;
    let call = Call::new();
    let policy = ObjectRef::new("asm/policy", WAF);
    let mut tx = adaptor.device("east-a")?.transaction(None);
    tx.add(
        &policy.part("asm/policy/url", "https:/new"),
        [("is-allowed".to_owned(), Value::Flag(true))],
    );
    // The task goes, and the connection closes before the service runs it.
    device.fault_at("POST", BULK, Point::AfterSend);
    let error = tx.commit(&call).expect_err("in doubt");
    let Error::InDoubt(doubt) = error else {
        panic!("{error:?}");
    };
    // An other program then makes an equal URL.
    device
        .state()
        .waf
        .by_id
        .get_mut("wpid")
        .unwrap()
        .parts
        .insert(
            "urls".into(),
            vec![json!({"id": "u9", "name": "/new", "protocol": "https", "isAllowed": true})],
        );
    // No task has the mark of the attempt, so the run stays in doubt and
    // has no revert. The URL that is there does not make the run its owner:
    // nothing reverts or deletes it, and the task does not go again.
    adaptor.recover(&call)?;
    let outcome = adaptor.run(&doubt.run.0)?.outcome(&call);
    assert!(matches!(outcome, Err(Error::InDoubt(_))), "{outcome:?}");
    assert_eq!(sent(&device, "POST", BULK), 1, "the task went one time");
    let state = device.state();
    assert_eq!(
        state.waf.by_id["wpid"].parts["urls"].len(),
        1,
        "not deleted"
    );
    Ok(())
}

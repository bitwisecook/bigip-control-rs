// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The error and fault matrix (errors.md "Tests"): each route, with each
//! failure of the exchange that commits, and each failure of a read. For each
//! case the test checks the rules that hold on every route, and keeps what the
//! program gets in `fixtures/errors/matrix.json`, for the bindings.
//!
//! With `BIGIP_WRITE_FIXTURES=1`, the test writes the table.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bigip_call::RetryPolicy;
use bigip_control::blocking::{self, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::record::record;
use bigip_control::secret::{SecretLookup, SecretToken};
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, Error, ObjectRef, Value, pool};
use bigip_transport_fixture::{Device, Point};
use serde_json::{Value as Json, json};

const POOL: &str = "/P/checkout";
const WEB1: &str = "/P/web1:8443";
const WAF: &str = "/P/wp";
const PROFILE: &str = "/P/portal";
const ITEM: &str = "/P/portal_ent";

/// One way to change the device, and the exchange that commits it.
struct Route {
    name: &'static str,
    /// The method and a part of the path of the exchange that commits.
    commit: (&'static str, &'static str),
    open: fn(&Device) -> Driver,
    edit: fn(&mut blocking::Transaction),
    /// Whether the device holds the change.
    applied: fn(&Device) -> bool,
}

fn rest(device: &Device) -> Driver {
    RestDriver::new(Connection::exchange(device.clone())).into()
}

fn tmsh(device: &Device) -> Driver {
    let tmsh = TmshDriver::new(Connection::tmsh(device.clone()));
    Driver::from(tmsh).with_asm(Connection::exchange(device.clone()))
}

fn edit_pool(tx: &mut blocking::Transaction) {
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
}

fn edit_waf(tx: &mut blocking::Transaction) {
    let mode = Value::Text("transparent".into());
    tx.set(
        &ObjectRef::new("asm/policy", WAF),
        &["enforcement-mode"],
        mode,
    );
}

fn pool_applied(device: &Device) -> bool {
    device.ratio(POOL, WEB1) == Some(5)
}

fn waf_applied(device: &Device) -> bool {
    device.state().waf.by_id["wpid"].fields["enforcementMode"] == "transparent"
}

const BULK: (&str, &str) = ("POST", "/mgmt/tm/asm/tasks/bulk");

const ROUTES: [Route; 5] = [
    Route {
        name: "rest-transaction",
        commit: ("PATCH", "/mgmt/tm/transaction/"),
        open: rest,
        edit: edit_pool,
        applied: pool_applied,
    },
    Route {
        name: "tmsh-transaction",
        commit: ("TMSH", "submit cli transaction"),
        open: tmsh,
        edit: edit_pool,
        applied: pool_applied,
    },
    Route {
        name: "waf-bulk",
        commit: BULK,
        open: rest,
        edit: edit_waf,
        applied: waf_applied,
    },
    Route {
        name: "waf-bulk-under-tmsh",
        commit: BULK,
        open: tmsh,
        edit: edit_waf,
        applied: waf_applied,
    },
    Route {
        name: "access-apply",
        // The second transaction: the first one stores the change.
        commit: ("PATCH", "/mgmt/tm/transaction/1700000002"),
        open: rest,
        edit: |tx| {
            let item = ObjectRef::new("apm/policy/policy-item", ITEM);
            tx.set(&item, &["caption"], Value::Text("Begin".into()));
        },
        applied: |device| device.state().access[PROFILE] == 5,
    },
];

/// The message of a 400 to a write that takes longer than the REST service waits.
const SLOW: &str = "remoteSender:192.0.2.1, method:PATCH ";

/// The failures of one exchange.
const FAILURES: [(&str, Point); 16] = [
    ("not-sent", Point::BeforeSend),
    ("lost-before-apply", Point::AfterSend),
    ("lost-after-apply", Point::AfterApply),
    ("deadline", Point::Delay(Duration::from_secs(5))),
    ("status-400", Point::Reply(400, "01070734:3: not valid")),
    ("status-400-no-reason", Point::Reply(400, SLOW)),
    (
        "status-400-no-reason-after-apply",
        Point::ReplyAfterApply(400, SLOW),
    ),
    ("status-401", Point::Reply(401, "Authentication required!")),
    ("status-403", Point::Reply(403, "Operation is not allowed")),
    ("status-404", Point::Reply(404, "01020036:3: not found")),
    (
        "status-409",
        Point::Reply(409, "01020066:3: already exists"),
    ),
    ("status-429", Point::Reply(429, "too many requests")),
    ("status-500", Point::Reply(500, "internal error")),
    (
        "status-500-after-apply",
        Point::ReplyAfterApply(500, "internal error"),
    ),
    (
        // A stop of the REST service during the commit (LAB-46).
        "status-502-after-apply",
        Point::ReplyAfterApply(502, "Proxy Error"),
    ),
    ("status-503", Point::Reply(503, "the service is not ready")),
];

fn device() -> Device {
    let device = Device::with_pool(POOL, &[(WEB1, 2)]);
    device.add_waf_policy_at("wpid", WAF, &json!({"enforcementMode": "blocking"}));
    device.add_access_profile(PROFILE, 4);
    device.add_access_policy(PROFILE, "/P/portal_ap", &[(ITEM, "Start")]);
    device
}

fn sent(device: &Device, (method, part): (&str, &str)) -> usize {
    let state = device.state();
    let log = state.log.iter();
    log.filter(|(m, p)| m == method && p.contains(part)).count()
}

/// The parts of an error that every program can use.
fn shown(error: &Error) -> Json {
    let record = record(error);
    json!({
        "kind": record["kind"], "code": record["code"], "class": record["class"],
        "delivery": record["delivery"], "retry": record["retry"]["advice"],
        "retry_class": record["retry_class"], "retryable": record["retryable"],
    })
}

fn result(outcome: &Result<blocking::CommitOutcome, Error>) -> Json {
    match outcome {
        Ok(outcome) if outcome.is_committed() => json!({"kind": "committed"}),
        Ok(outcome) => panic!("not an end: {:?}", outcome.run().status()),
        Err(error) => shown(error),
    }
}

/// Runs one change with one failure of its commit, then a recovery.
fn write_case(route: &Route, failure: &str, point: Point) -> Json {
    let name = format!("{}/{failure}", route.name);
    let device = device();
    let adaptor =
        blocking::Adaptor::open([("east-a", (route.open)(&device))], Providers::in_memory())
            .unwrap();
    let mut tx = adaptor.device("east-a").unwrap().transaction(Some("case"));
    (route.edit)(&mut tx);
    let call = Call::new();
    tx.load(&call).unwrap();
    let before = sent(&device, route.commit);
    device.fault_at(route.commit.0, route.commit.1, point);
    let limited = match point {
        Point::Delay(_) => Call::within(Duration::from_millis(400)),
        _ => call.clone(),
    };
    let first = tx.commit(&limited);
    let sends = sent(&device, route.commit) - before;
    let applied = (route.applied)(&device);
    let state = |run: &blocking::Run| run.status().unwrap().state;
    let run = tx.run().cloned().expect("a run");
    let first_state = state(&run);

    // The rules of every route.
    assert_eq!(sends, 1, "{name}: the commit goes one time");
    let mut row = json!({
        "case": name, "applied": applied, "result": result(&first), "state": first_state,
    });
    match &first {
        Ok(_) => assert!(applied, "{name}"),
        Err(error) => {
            let problem = error.problem();
            if matches!(error, Error::InDoubt(_)) {
                assert!(!error.retryable(), "{name}: in doubt is not retryable");
                assert_eq!(first_state, "in-doubt", "{name}");
            } else {
                assert!(!applied, "{name}: {error:?}");
            }
            if error.retryable() {
                assert_eq!(problem.delivery, Delivery::NotSent, "{name}: {problem:?}");
            }
        }
    }
    if first_state == "in-doubt" {
        adaptor.recover(&call).unwrap();
        let later = adaptor.run(run.id()).unwrap().outcome(&call);
        assert_eq!(sent(&device, route.commit) - before, 1, "{name}: not again");
        if later.is_ok() {
            assert!((route.applied)(&device), "{name}");
        }
        row["recovered"] = json!({"result": result(&later), "state": state(&run)});
    }
    row
}

/// Reads with one failure at every try.
fn read_case(driver: &str, failure: &str, point: Point) -> Json {
    let name = format!("{driver}-read/{failure}");
    let device = device();
    let (open, at): (fn(&Device) -> Driver, _) = match driver {
        "rest" => (rest, ("GET", "/mgmt/tm/ltm/pool")),
        _ => (tmsh, ("TMSH", "list ltm pool")),
    };
    let adaptor =
        blocking::Adaptor::open([("east-a", open(&device))], Providers::in_memory()).unwrap();
    for _ in 0..10 {
        device.fault_at(at.0, at.1, point);
    }
    let call = Call::within(Duration::from_millis(match point {
        Point::Delay(_) => 400,
        _ => 20_000,
    }));
    // One second try after a 429, not 30 s of them.
    let policy = RetryPolicy::default().limit_wait(Duration::from_secs(2));
    let call = call.retry(policy);
    let loaded = adaptor.device("east-a").unwrap().load(&call, &[pool(POOL)]);
    let tries = sent(&device, at);
    match loaded {
        // An object that the device does not have is a fact, not an error.
        Ok(view) => {
            let presence = view.observation(&pool(POOL)).unwrap().presence.clone();
            json!({"case": name, "tries": tries, "result": {"kind": format!("{presence:?}")}})
        }
        Err(error) => {
            assert!(!matches!(error, Error::InDoubt(_)), "{name}: a read");
            if matches!(error.problem().class, Class::Refused | Class::Denied) {
                assert_eq!(tries, 1, "{name}: an answer is final");
            }
            json!({"case": name, "tries": tries, "result": shown(&error)})
        }
    }
}

/// Failures that the library finds before the commit goes: the class of the
/// cause reaches the program, and nothing is sent.
fn unsent_cases() -> Vec<Json> {
    const PROBE: &str = "/P/probe";
    let monitor = ObjectRef::new("ltm/monitor/http", PROBE);
    let commit = ("PATCH", "/mgmt/tm/transaction/");
    let run = |name: &str,
               device: &Device,
               value: Option<&'static str>,
               edit: &dyn Fn(&mut blocking::Transaction)| {
        let resolver = move |_: &SecretLookup| Ok(value.map(|v| v.to_owned().into()));
        let providers = Providers::in_memory().secrets(Arc::new(resolver));
        let adaptor = blocking::Adaptor::open([("east-a", rest(device))], providers).unwrap();
        let mut tx = adaptor.device("east-a").unwrap().transaction(None);
        edit(&mut tx);
        tx.accept_irreversible();
        let call = Call::new();
        tx.load(&call).unwrap();
        // Another writer changes the pool after the read.
        if name == "changed-after-read" {
            let mut state = device.state();
            state.generation += 1;
            let generation = state.generation;
            let pool = state.pools.get_mut(POOL).unwrap();
            pool.members.get_mut(WEB1).unwrap().ratio = 9;
            pool.generation = generation;
        }
        let error = tx.commit(&call).unwrap_err();
        assert_eq!(sent(device, commit), 0, "{name}");
        assert!(!format!("{error:?}").contains("dummy-one"), "{name}");
        json!({"case": format!("before-commit/{name}"), "applied": false, "result": shown(&error)})
    };
    let secret = |tx: &mut blocking::Transaction| {
        let token = SecretToken::new("probe-v1").unwrap();
        tx.secret(&monitor, &["password"], token);
    };
    let with_monitor = |device: Device| {
        device.add_monitor(PROBE, 5);
        device
    };
    let protected = || with_monitor(device().verified());
    vec![
        run(
            "secret-unprotected",
            &with_monitor(device()),
            Some("dummy-one"),
            &secret,
        ),
        run("secret-not-found", &protected(), None, &secret),
        run("changed-after-read", &device(), None, &edit_pool),
        run("no-such-object", &device(), None, &|tx| {
            tx.clear(&pool("/P/none"), &["description"]);
        }),
    ]
}

#[test]
fn the_error_matrix_is_current() {
    let mut cases = unsent_cases();
    for (failure, point) in FAILURES {
        let applied = matches!(point, Point::ReplyAfterApply(..));
        for driver in ["rest", "tmsh"] {
            // tmsh gives text and no status.
            let text = !failure.starts_with("status-") || failure == "status-400";
            if !applied && (driver == "rest" || text) {
                cases.push(read_case(driver, failure, point));
            }
        }
        for route in &ROUTES {
            let tmsh = route.commit.0 == "TMSH";
            let text = !failure.starts_with("status-") || failure == "status-400";
            // A carrier of tmsh over REST can fail with a status.
            if !tmsh || text || applied {
                cases.push(write_case(route, failure, point));
            }
        }
    }
    cases.sort_by_key(|case| case["case"].as_str().map(str::to_owned));
    let about = "What a program gets for each failure of each route: errors.md Tests. Written by crates/control/tests/error_matrix.rs with BIGIP_WRITE_FIXTURES=1.";
    let made = json!({"about": about, "cases": cases});
    let made = serde_json::to_string_pretty(&made).unwrap() + "\n";
    let table = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/errors/matrix.json");
    if std::env::var_os("BIGIP_WRITE_FIXTURES").is_some() {
        std::fs::create_dir_all(table.parent().unwrap()).unwrap();
        std::fs::write(&table, &made).unwrap();
    }
    let kept = std::fs::read_to_string(&table).unwrap_or_default();
    assert!(
        kept == made,
        "run with BIGIP_WRITE_FIXTURES=1 to write the table"
    );
}

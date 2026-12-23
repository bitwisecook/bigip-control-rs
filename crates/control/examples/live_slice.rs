// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The vertical slice against a live lab device.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device and runs
//! a script from its input, such as `ssh lab bash -s`. iControl REST goes to
//! the device itself through `curl` to the local port, and tmsh runs there.
//! The example makes a test partition, runs each guarantee of the slice, and
//! deletes the partition. It never saves the configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_slice -- JOURNAL_DIR
//! ```
//!
//! Each line of the output is one JSON record of a step.

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bigip_adaptor::codec::rest::{MEMBER_ROUTE, RestCodec};
use bigip_adaptor::port::{Outcome, Receipt, Recorder};
use bigip_control::blocking::{Adaptor, Drivers, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, Problem, pool};
use serde_json::json;
use support::{CurlExchange, Shell, ShellTmsh, digest, error_json, record, tmsh};

const PARTITION: &str = "bigip_slice_test";
const POOL: &str = "/bigip_slice_test/checkout";
const WEB1: &str = "/bigip_slice_test/192.0.2.10:8443";
const WEB2: &str = "/bigip_slice_test/192.0.2.11:8443";

fn setup(shell: &Shell) {
    let (_, err) = tmsh(
        shell,
        &format!(
            "create auth partition {PARTITION}\ncreate ltm pool {POOL} members add {{ {WEB1} {{ ratio 2 }} {WEB2} {{ ratio 1 }} }}"
        ),
    );
    record("setup", json!({"stderr": err.trim()}));
}

fn teardown(shell: &Shell) {
    // tmsh has no `delete ltm data-group internal all`, so each fence data
    // group is deleted by its name.
    let (_, err, _) = shell
        .run(&format!(
            "tmsh -q -c 'cd /{PARTITION}; delete ltm pool all; delete ltm node all' 2>&1\n\
             for group in $(tmsh -q -c 'cd /{PARTITION}; list ltm data-group internal one-line' 2>/dev/null | awk '{{print $4}}'); do\n\
             tmsh -q delete ltm data-group internal /{PARTITION}/$group 2>&1\n\
             done\n\
             tmsh -q delete auth partition {PARTITION} 2>&1\n"
        ))
        .expect("shell");
    let (left, _, _) = shell
        .run(&format!("tmsh -q list auth partition {PARTITION} 2>&1; tmsh -q -c 'cd /; list ltm data-group internal recursive one-line' 2>&1 | grep -c bigip_fence_ || true\n"))
        .expect("shell");
    record(
        "teardown",
        json!({"stderr": err.trim(), "left": left.trim()}),
    );
}

struct NoRecord;

impl Recorder for NoRecord {
    fn receipt(&self, _attempt: &str, _receipt: &Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

#[expect(clippy::too_many_lines, reason = "one live run, step by step")]
fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let exchange = Arc::new(CurlExchange::new(shell.clone()));
    let call = Call::new();

    record("config-before", json!(digest(&shell)));
    teardown(&shell);
    setup(&shell);

    let open = || {
        Adaptor::open(
            [
                (
                    "lab",
                    Drivers::from(RestDriver::new(Connection::exchange(exchange.clone()))),
                ),
                (
                    "lab-tmsh",
                    TmshDriver::new(Connection::tmsh(ShellTmsh::new(shell.clone()))).into(),
                ),
            ],
            Providers::journal(&journal).expect("journal"),
        )
        .expect("adaptor")
    };
    let adaptor = open();
    let device = adaptor.device("lab").expect("device");

    // 1. REST and tmsh give the same facts.
    let rest = device.load(&call, &[pool(POOL)]);
    let tmsh_view = adaptor
        .device("lab-tmsh")
        .expect("device")
        .load(&call, &[pool(POOL)]);
    match (&rest, &tmsh_view) {
        (Ok(a), Ok(b)) => record(
            "same-facts",
            json!({"equal": a.same_facts(b), "rest": format!("{a:?}"), "tmsh": format!("{b:?}")}),
        ),
        _ => record(
            "same-facts",
            json!({"rest": rest.as_ref().err().map(error_json), "tmsh": tmsh_view.as_ref().err().map(error_json)}),
        ),
    }

    // 2. The pure preview, then a writer that overlaps before qualification.
    let mut tx = device.transaction(Some("live-stale"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    let loaded = tx.load(&call).map_err(|e| error_json(&e));
    record(
        "preview",
        json!({"load": loaded.err(), "preview": tx.preview().to_json()}),
    );
    tmsh(
        &shell,
        &format!("modify ltm pool {POOL} members modify {{ {WEB2} {{ ratio 3 }} }}"),
    );
    record(
        "overlap-before-qualify",
        json!(tx.qualify(&call).err().map(|e| error_json(&e))),
    );

    // 3. A qualified edit commits once, in a fenced transaction, and keeps the
    //    other member.
    let mut tx = device.transaction(Some("live-commit"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    let outcome = tx.commit(&call);
    let after = device
        .load(&call, &[pool(POOL)])
        .map_or_else(|_| String::new(), |v| format!("{v:?}"));
    record(
        "commit",
        json!({"committed": outcome.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": outcome.as_ref().err().map(error_json), "after": after}),
    );

    // 4. A revert is a new transaction with its own request ID.
    if let Ok(outcome) = &outcome {
        let reverted = outcome.revert(&call);
        record(
            "revert",
            json!({"committed": reverted.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": reverted.as_ref().err().map(error_json)}),
        );
    }

    // 5. A lost reply of the commit: in doubt, then resolved from the journal
    //    by another adaptor, and never sent again.
    exchange.lose_next_commit.store(true, Ordering::SeqCst);
    let mut tx = device.transaction(Some("live-lost-reply"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    let doubt = tx.commit(&call);
    let commits_before = exchange
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|(m, p, _)| m == "PATCH" && p.starts_with("/mgmt/tm/transaction/"))
        .count();
    let run = doubt
        .as_ref()
        .err()
        .and_then(Error::run)
        .map(|r| r.0.clone());
    record(
        "lost-reply",
        json!({"error": doubt.as_ref().err().map(error_json)}),
    );
    if let Some(run) = run {
        let later = open();
        let resolved = later.run(&run).and_then(|r| r.outcome(&call));
        let commits_after = exchange
            .log
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _)| m == "PATCH" && p.starts_with("/mgmt/tm/transaction/"))
            .count();
        record(
            "resume",
            json!({"committed": resolved.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": resolved.as_ref().err().map(error_json),
                   "commits_sent_again": commits_after - commits_before}),
        );
    }

    // 6. Two attempts of different runs from the same baseline: the fence lets
    //    one commit, and the other loses the race.
    let mut tx = device.transaction(Some("live-race"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(9);
    });
    let _ = tx.load(&call);
    let preview = tx.preview();
    let codec = RestCodec::new(exchange.clone());
    let units = preview.units_for_execution();
    if let Some(unit) = units.first() {
        use bigip_adaptor::port::Transactions as _;
        let first = codec.submit(&call, unit, "race-a", "race-a.1", &NoRecord);
        let second = codec.submit(&call, unit, "race-b", "race-b.1", &NoRecord);
        let name = |o: &Outcome| match o {
            Outcome::Committed { .. } => "committed".to_owned(),
            Outcome::LostRace { winner } => format!("lost-race to {winner}"),
            other => format!("{other:?}"),
        };
        record(
            "race",
            json!({"route": MEMBER_ROUTE, "first": name(&first), "second": name(&second)}),
        );
        let _ = codec.release(&call, unit);
    }

    // 7. Clean up, and show that the saved configuration did not change.
    teardown(&shell);
    record("config-after", json!(digest(&shell)));
    let log: Vec<_> = exchange
        .log
        .lock()
        .unwrap()
        .iter()
        .map(|(m, p, s)| format!("{m} {p} {s}"))
        .collect();
    record("requests", json!(log));
}

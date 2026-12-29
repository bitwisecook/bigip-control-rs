// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The semantic operations of the planner against a live lab device, through
//! the REST and the tmsh codecs.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device and runs
//! a script from its input, such as `ssh lab bash -s`. The example makes a
//! test partition, runs each operation through each route, and deletes the
//! partition. It never saves the configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_writes -- JOURNAL_DIR
//! ```
//!
//! Each line of the output is one JSON record of a step. A step that
//! commits gives the operations of its units, so each record is evidence for
//! one capability.

#![expect(
    clippy::disallowed_methods,
    reason = "this program runs on a host with a clock and threads"
)]

mod support;

use std::fmt::Write as _;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Receipt, Recorder, Transactions};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers, Transaction};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, ObjectRef, Value, pool};
use serde_json::json;
use support::{CurlExchange, Shell, ShellTmsh, digest, error_json, record, tmsh};

const PARTITION: &str = "bigip_write_test";
const WEB1: &str = "/bigip_write_test/192.0.2.20:8080";
const WEB2: &str = "/bigip_write_test/192.0.2.21:8080";

fn name(route: &str, object: &str) -> String {
    format!("/{PARTITION}/{route}_{object}")
}

fn setup(shell: &Shell) {
    let mut script = format!("create auth partition {PARTITION}\n");
    for route in ["rest", "tmsh"] {
        let _ = writeln!(
            script,
            "create ltm monitor http {} interval 5 timeout 16",
            name(route, "probe")
        );
        let _ = writeln!(
            script,
            "create ltm pool {} members add {{ {WEB1} {{ ratio 2 }} {WEB2} {{ ratio 1 }} }}",
            name(route, "members")
        );
    }
    let (_, err) = tmsh(shell, &script);
    // tmsh on standard input reads a line at a time, and refuses the body of
    // an iRule, so the iRules go through REST on the device.
    let mut rules = String::new();
    for rule in ["first", "second"] {
        let body = json!({"name": rule, "partition": PARTITION,
                          "apiAnonymous": "when CLIENT_ACCEPTED { }"});
        let _ = writeln!(
            rules,
            "curl -s -o /dev/null -w '%{{http_code}}\\n' -u admin: -H 'Content-Type: application/json' -X POST http://localhost:8100/mgmt/tm/ltm/rule -d '{body}'"
        );
    }
    let (made, _, _) = shell.run(&rules).expect("shell");
    let mut script = String::new();
    for (address, route) in [("10.99.0.1", "rest"), ("10.99.0.2", "tmsh")] {
        let _ = writeln!(
            script,
            "create ltm virtual {} destination {address}:80 ip-protocol tcp rules {{ /{PARTITION}/first }}",
            name(route, "listener")
        );
    }
    let (_, more) = tmsh(shell, &script);
    record(
        "setup",
        json!({"stderr": format!("{}{}", err.trim(), more.trim()), "rules": made.trim()}),
    );
}

fn teardown(shell: &Shell) {
    let (_, err, _) = shell
        .run(&format!(
            "tmsh -q -c 'cd /{PARTITION}; delete ltm virtual all; delete ltm virtual-address all; delete ltm rule all; delete ltm pool all; delete ltm node all; delete ltm monitor http rest_probe tmsh_probe' 2>&1\n\
             for group in $(tmsh -q -c 'cd /{PARTITION}; list ltm data-group internal one-line' 2>/dev/null | awk '{{print $4}}'); do\n\
             tmsh -q delete ltm data-group internal /{PARTITION}/$group 2>&1\n\
             done\n\
             curl -s -o /dev/null -u admin: -X DELETE http://localhost:8100/mgmt/shared/declarative/app-service/~{PARTITION}~shop\n\
             tmsh -q delete auth partition {PARTITION} 2>&1\n"
        ))
        .expect("shell");
    let (left, _, _) = shell
        .run(&format!("tmsh -q list auth partition {PARTITION} 2>&1; tmsh -q -c 'cd /; list ltm data-group internal /*/* one-line' 2>&1 | grep -c bigip_fence_ || true\n"))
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

use bigip_control::Problem;

/// Commits one transaction and records its operations, its routes and the
/// object after it.
fn commit(
    call: &Call,
    device: &Device,
    step: &str,
    key: &ObjectRef,
    build: impl FnOnce(&mut Transaction),
) -> Option<bigip_control::blocking::CommitOutcome> {
    let mut tx = device.transaction(Some(&format!("{step}-{}", std::process::id())));
    build(&mut tx);
    let _ = tx.load(call);
    let preview = tx.preview();
    let needs: Vec<_> = preview
        .units_for_execution()
        .iter()
        .flat_map(|u| {
            u.needs
                .iter()
                .map(|n| format!("{} {} {}", n.kind, n.operation, n.route))
        })
        .collect();
    let native: Vec<_> = preview
        .units_for_execution()
        .iter()
        .flat_map(|u| u.steps.iter().map(bigip_adaptor::port::Step::native))
        .collect();
    // The lab run records each step without an inverse, then sends it.
    tx.accept_irreversible();
    let outcome = tx.commit(call);
    let after = device
        .load(call, std::slice::from_ref(key))
        .map_or_else(|e| format!("{:?}", error_json(&e)), |v| format!("{v:?}"));
    record(
        step,
        json!({
            "needs": needs,
            "native": native,
            "blockers": preview.blockers.iter().map(|b| b.code.clone()).collect::<Vec<_>>(),
            "irreversible": preview.irreversible.iter().map(|p| p.message.clone()).collect::<Vec<_>>(),
            "committed": outcome.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(),
            "satisfied": outcome.as_ref().map(|o| !o.is_committed()).ok(),
            "error": outcome.as_ref().err().map(error_json),
            "after": after,
        }),
    );
    outcome.ok()
}

fn outcome_name(o: &Outcome) -> String {
    match o {
        Outcome::Committed { .. } => "committed".to_owned(),
        Outcome::LostRace { winner } => format!("lost-race to {winner}"),
        other => format!("{other:?}"),
    }
}

/// The operations of the planner through one route.
fn operations(call: &Call, device: &Device, route: &str) {
    let object = pool(&name(route, "made"));
    let members = pool(&name(route, "members"));

    commit(call, device, &format!("{route}-create"), &object, |tx| {
        tx.add(
            &object,
            [
                (
                    "description".to_owned(),
                    Value::Text("made by a test".into()),
                ),
                (
                    "load-balancing-mode".to_owned(),
                    Value::Text("least-connections-member".into()),
                ),
            ],
        );
    });
    commit(call, device, &format!("{route}-set-field"), &object, |tx| {
        tx.set(
            &object,
            &["load-balancing-mode"],
            Value::Text("ratio-member".into()),
        );
    });
    commit(
        call,
        device,
        &format!("{route}-clear-field"),
        &object,
        |tx| {
            tx.clear(&object, &["load-balancing-mode"]);
        },
    );
    let set = commit(
        call,
        device,
        &format!("{route}-set-member-field"),
        &members,
        |tx| {
            tx.set(&members, &["members", WEB1, "ratio"], Value::Integer(4));
            tx.set(
                &members,
                &["members", WEB2, "priority-group"],
                Value::Integer(3),
            );
        },
    );
    if let Some(set) = set {
        let reverted = set.revert(call);
        record(
            &format!("{route}-revert"),
            json!({"committed": reverted.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": reverted.as_ref().err().map(error_json),
                   "after": device.load(call, std::slice::from_ref(&members)).map_or_else(|_| String::new(), |v| format!("{v:?}"))}),
        );
    }
    commit(
        call,
        device,
        &format!("{route}-clear-member-field"),
        &members,
        |tx| {
            tx.clear(&members, &["members", WEB1, "ratio"]);
        },
    );
    commit(call, device, &format!("{route}-delete"), &object, |tx| {
        tx.delete(&object);
    });
}

/// The typed writes of the older API as edits of a transaction: the iRules of
/// a virtual server, in order, and the source of an iRule.
fn typed(call: &Call, device: &Device, route: &str) {
    let listener = ObjectRef::new("ltm/virtual", &name(route, "listener"));
    let rule = |n: &str| Value::Text(format!("/{PARTITION}/{n}").into());
    let ordered = commit(
        call,
        device,
        &format!("{route}-virtual-rules"),
        &listener,
        |tx| {
            tx.set(
                &listener,
                &["rules"],
                Value::List(vec![rule("second"), rule("first")]),
            );
        },
    );
    if let Some(ordered) = ordered {
        let reverted = ordered.revert(call);
        record(
            &format!("{route}-virtual-rules-revert"),
            json!({"committed": reverted.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": reverted.as_ref().err().map(error_json)}),
        );
    }
    commit(
        call,
        device,
        &format!("{route}-virtual-rules-clear"),
        &listener,
        |tx| {
            tx.clear(&listener, &["rules"]);
        },
    );
    let source = ObjectRef::new("ltm/rule", &format!("/{PARTITION}/second"));
    let changed = commit(
        call,
        device,
        &format!("{route}-rule-source"),
        &source,
        |tx| {
            tx.set(
                &source,
                &["code"],
                Value::Text("when CLIENT_ACCEPTED {\n    log local0. \"accepted\"\n}".into()),
            );
        },
    );
    if let Some(changed) = changed {
        let reverted = changed.revert(call);
        record(
            &format!("{route}-rule-source-revert"),
            json!({"committed": reverted.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": reverted.as_ref().err().map(error_json),
                   "after": device.load(call, std::slice::from_ref(&source)).map_or_else(|_| String::new(), |v| format!("{v:?}"))}),
        );
    }
}

/// What the device shows for a password: encrypted text or not, and a short
/// digest, so two records can be compared without the text.
fn shown_password(shell: &Shell, monitor: &str) -> serde_json::Value {
    let (out, _, _) = shell
        .run(&format!(
            "tmsh -q list ltm monitor http {monitor} password 2>&1 | awk '/password/ {{print $2}}'\n"
        ))
        .expect("shell");
    let text = out.trim();
    let short = support::digest_text(text);
    json!({"encrypted": text.starts_with("$M$"), "empty": text.is_empty() || text == "none", "digest": short})
}

/// A secret field from a token: written, recorded, not written again, changed,
/// reverted, and refused where no earlier value is known.
fn secret(call: &Call, device: &Device, shell: &Shell, route: &str) {
    let monitor = name(route, "probe");
    let probe = ObjectRef::new("ltm/monitor/http", &monitor);
    let token = |n: &str| bigip_control::secret::SecretToken::new(n).expect("token");
    record(
        &format!("{route}-secret-before"),
        shown_password(shell, &monitor),
    );
    let first = commit(call, device, &format!("{route}-secret-set"), &probe, |tx| {
        tx.secret(&probe, &["password"], token("lab-probe-v1"));
    });
    record(
        &format!("{route}-secret-shown"),
        shown_password(shell, &monitor),
    );
    if first.is_none() {
        return;
    }
    commit(
        call,
        device,
        &format!("{route}-secret-again"),
        &probe,
        |tx| {
            tx.secret(&probe, &["password"], token("lab-probe-v1"));
        },
    );
    let second = commit(
        call,
        device,
        &format!("{route}-secret-change"),
        &probe,
        |tx| {
            tx.secret(&probe, &["password"], token("lab-probe-v2"));
        },
    );
    record(
        &format!("{route}-secret-changed"),
        shown_password(shell, &monitor),
    );
    if let Some(second) = second {
        let reverted = second.revert(call);
        record(
            &format!("{route}-secret-revert"),
            json!({"committed": reverted.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(),
                   "error": reverted.as_ref().err().map(error_json),
                   "shown": shown_password(shell, &monitor)}),
        );
    }
    let irreversible = first.and_then(|first| first.revert(call).err());
    record(
        &format!("{route}-secret-first-revert"),
        json!({"error": irreversible.as_ref().map(error_json)}),
    );
}

/// A declared application through the Declarative API of the REST session.
fn declared(call: &Call, device: &Device, exchange: &CurlExchange) {
    let application = ObjectRef::new("sys/app-service", &format!("/{PARTITION}/shop"));
    let declaration = |description: &str| {
        Value::Text(
            json!({"name": "shop", "partition": PARTITION, "resources": [
                {"kind": "tm:ltm:pool", "properties": {"name": "web", "description": description}}
            ]})
            .to_string()
            .into(),
        )
    };
    commit(call, device, "declared-create", &application, |tx| {
        tx.add(
            &application,
            [("declaration".to_owned(), declaration("one"))],
        );
    });
    let replaced = commit(call, device, "declared-set-field", &application, |tx| {
        tx.set(&application, &["declaration"], declaration("two"));
    });
    commit(call, device, "declared-unchanged", &application, |tx| {
        tx.set(&application, &["declaration"], declaration("two"));
    });
    if let Some(replaced) = replaced {
        let reverted = replaced.revert(call);
        record(
            "declared-revert",
            json!({"committed": reverted.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": reverted.as_ref().err().map(error_json)}),
        );
    }
    exchange.lose_next_declaration.store(true, Ordering::SeqCst);
    commit(call, device, "declared-lost-reply", &application, |tx| {
        tx.set(&application, &["declaration"], declaration("three"));
    });
    commit(call, device, "declared-delete", &application, |tx| {
        tx.delete(&application);
    });
}

/// Two attempts of different runs from the same baseline: the fence lets one
/// commit, and the other loses the race.
fn race(call: &Call, device: &Device, codec: &dyn Transactions, route: &str) {
    let members = pool(&name(route, "members"));
    let mut tx = device.transaction(Some(&format!("{route}-race-{}", std::process::id())));
    tx.set(&members, &["members", WEB2, "ratio"], Value::Integer(9));
    let _ = tx.load(call);
    let preview = tx.preview();
    if let Some(unit) = preview.units_for_execution().first() {
        let first = codec.submit(
            call,
            unit,
            &format!("{route}-race-a"),
            &format!("{route}-race-a.1"),
            &NoRecord,
        );
        let second = codec.submit(
            call,
            unit,
            &format!("{route}-race-b"),
            &format!("{route}-race-b.1"),
            &NoRecord,
        );
        record(
            &format!("{route}-race"),
            json!({"route": unit.route, "first": outcome_name(&first), "second": outcome_name(&second)}),
        );
        let _ = codec.release(call, unit);
    }
}

fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let exchange = Arc::new(CurlExchange::new(shell.clone()));
    let carrier = Arc::new(ShellTmsh::new(shell.clone()));
    let call = Call::new();
    // Dummy values, new for each run.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let values = [
        ("lab-probe-v1", format!("dummy-{stamp:x}-a")),
        ("lab-probe-v2", format!("dummy-{stamp:x}-b")),
    ];
    let secrets: Arc<dyn bigip_control::secret::SecretResolver> =
        Arc::new(move |lookup: &bigip_control::secret::SecretLookup| {
            Ok(values
                .iter()
                .find(|(location, _)| *location == lookup.location)
                .map(|(_, value)| value.clone().into()))
        });

    record("config-before", json!(digest(&shell)));
    teardown(&shell);
    setup(&shell);

    let open = || {
        Adaptor::open(
            [
                (
                    "lab",
                    Driver::from(RestDriver::new(Connection::exchange(exchange.clone()))),
                ),
                (
                    "lab-tmsh",
                    TmshDriver::new(Connection::tmsh(carrier.clone())).into(),
                ),
            ],
            Providers::journal(&journal)
                .expect("journal")
                .secrets(secrets.clone()),
        )
        .expect("adaptor")
    };
    let adaptor = open();
    let rest = adaptor.device("lab").expect("device");
    let tmsh_device = adaptor.device("lab-tmsh").expect("device");

    operations(&call, &rest, "rest");
    operations(&call, &tmsh_device, "tmsh");

    typed(&call, &rest, "rest");
    typed(&call, &tmsh_device, "tmsh");
    declared(&call, &rest, &exchange);
    secret(&call, &rest, &shell, "rest");
    secret(&call, &tmsh_device, &shell, "tmsh");
    race(&call, &rest, &RestCodec::new(exchange.clone()), "rest");
    race(
        &call,
        &tmsh_device,
        &TmshCodec::new(carrier.clone()),
        "tmsh",
    );

    // A lost reply of the tmsh transaction: in doubt, then resolved from the
    // journal by another adaptor through the fence, and never sent again.
    let members = pool(&name("tmsh", "members"));
    carrier.lose_next_submit.store(true, Ordering::SeqCst);
    let mut tx = tmsh_device.transaction(Some(&format!("tmsh-lost-{}", std::process::id())));
    tx.set(&members, &["members", WEB1, "ratio"], Value::Integer(6));
    let doubt = tx.commit(&call);
    let before = carrier.submits();
    record(
        "tmsh-lost-reply",
        json!({"error": doubt.as_ref().err().map(error_json)}),
    );
    if let Some(run) = doubt
        .as_ref()
        .err()
        .and_then(bigip_control::Error::run)
        .map(|r| r.0.clone())
    {
        let later = open();
        let resolved = later.run(&run).and_then(|r| r.outcome(&call));
        record(
            "tmsh-resume",
            json!({"committed": resolved.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(),
                   "error": resolved.as_ref().err().map(error_json),
                   "submits_sent_again": carrier.submits() - before}),
        );
    }

    teardown(&shell);
    record("config-after", json!(digest(&shell)));
    record("tmsh-requests", json!(carrier.log.lock().unwrap().clone()));
}

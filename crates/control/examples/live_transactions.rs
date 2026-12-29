// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The commit paths against a live lab device: a dropped connection at each
//! point, a restart of the REST service, and attempts at the same time.
//! Each case must give one commit at most and a known outcome, and
//! `resolve` must never send a change.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device, such
//! as `ssh lab bash -s`. The mode `ltm` runs REST and tmsh transactions on a
//! pool. The mode `cycle` runs a WAF bulk task and an access apply, and
//! needs WAF and access provisioned. The example makes a test partition and
//! deletes it. It never saves the configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_transactions -- ltm
//! ```
//!
//! Each line of the output is one JSON record of a case.

#![expect(
    clippy::disallowed_methods,
    reason = "this program runs on a host with a clock and threads"
)]

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bigip_adaptor::codec::rest::{RestCodec, access_apply_unit, waf_bulk_unit};
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::port::{Outcome, Receipt, Recorder, Step, Transactions, Unit};
use bigip_control::blocking::{Adaptor, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Problem, pool};
use bigip_object::ObjectRef;
use serde_json::{Value, json};
use support::{CurlExchange, Drop, Shell, ShellTmsh, digest, record, tmsh};

const PARTITION: &str = "bigip_12c_test";
const POOL: &str = "/bigip_12c_test/checkout";
const WEB1: &str = "/bigip_12c_test/192.0.2.10:8443";
const WEB2: &str = "/bigip_12c_test/192.0.2.11:8443";
const POLICY: &str = "/bigip_12c_test/p12c";
const PROFILE: &str = "/bigip_12c_test/ap12c";

/// Keeps the last receipt of each attempt, as a journal does.
#[derive(Default)]
struct Journal(Mutex<Vec<(String, Receipt)>>);

impl Recorder for Journal {
    fn receipt(&self, attempt: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.0
            .lock()
            .unwrap()
            .push((attempt.into(), receipt.clone()));
        Ok(())
    }
}

impl Journal {
    fn last(&self, attempt: &str) -> Option<Receipt> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(a, _)| a == attempt)
            .map(|(_, r)| r.clone())
    }
}

fn outcome(o: &Outcome) -> Value {
    match o {
        Outcome::Committed { attempt, readback } => json!({"committed": attempt,
            "audit": readback.audit.as_ref().map(bigip_adaptor::audit::Audit::to_json)}),
        Outcome::Satisfied { .. } => json!({"satisfied": true}),
        Outcome::NotCommitted { proof, cause } => {
            json!({"not_committed": proof.as_str(), "cause": cause.code})
        }
        Outcome::Refused { problem, .. } => {
            json!({"refused": problem.code, "message": problem.message})
        }
        Outcome::LostRace { winner } => json!({"lost_race": winner}),
        Outcome::InDoubt { receipt, cause, .. } => json!({"in_doubt": cause.code,
            "receipt": receipt.as_ref().map(Receipt::to_json)}),
    }
}

fn rest(shell: &Shell, path: &str) -> Value {
    let (out, _, _) = shell
        .run(&format!(
            "curl -s -u admin: http://localhost:8100/mgmt/tm{path}\n"
        ))
        .expect("shell");
    serde_json::from_str(&out).unwrap_or(Value::Null)
}

fn ratio(shell: &Shell) -> Value {
    let member = rest(
        shell,
        "/ltm/pool/~bigip_12c_test~checkout/members/~bigip_12c_test~192.0.2.10:8443",
    );
    member["ratio"].clone()
}

/// Waits until the REST service answers again.
fn rest_back(shell: &Shell) -> u64 {
    let (out, _, _) = shell
        .run(
            "for i in $(seq 1 80); do c=$(curl -s -o /dev/null -w '%{http_code}' -u admin: http://localhost:8100/mgmt/tm/sys/version); [ \"$c\" = 200 ] && break; sleep 3; done; echo $((i*3))\n",
        )
        .expect("shell");
    out.trim().parse().unwrap_or_default()
}

fn teardown(shell: &Shell) {
    let (_, err, _) = shell
        .run(&format!(
            "tmsh -q -c 'cd /{PARTITION}; delete ltm pool all; delete ltm node all' 2>&1\n\
             tmsh -q -c 'cd /{PARTITION}; delete apm profile access all; delete apm policy access-policy all' 2>/dev/null\n\
             for id in $(curl -s -u admin: 'http://localhost:8100/mgmt/tm/asm/policies?$select=id,fullPath' 2>/dev/null | python3 -c 'import json,sys\ntry: d=json.load(sys.stdin)\nexcept Exception: d={{}}\nprint(\" \".join(i[\"id\"] for i in d.get(\"items\",[]) if i[\"fullPath\"].startswith(\"/{PARTITION}/\")))'); do\n\
             curl -s -u admin: -X DELETE http://localhost:8100/mgmt/tm/asm/policies/$id -o /dev/null; done\n\
             for group in $(tmsh -q -c 'cd /{PARTITION}; list ltm data-group internal one-line' 2>/dev/null | awk '{{print $4}}'); do\n\
             tmsh -q delete ltm data-group internal /{PARTITION}/$group 2>&1\n\
             done\n\
             tmsh -q delete auth partition {PARTITION} 2>&1\n"
        ))
        .expect("shell");
    let (left, _, _) = shell
        .run(&format!(
            "tmsh -q list auth partition {PARTITION} 2>&1 | head -1\n"
        ))
        .expect("shell");
    record(
        "teardown",
        json!({"stderr": err.trim(), "left": left.trim()}),
    );
}

/// A qualified unit that sets the ratio of the first member, from the
/// current baseline.
fn ratio_unit(adaptor: &Adaptor, device: &str, call: &Call, value: i64) -> Unit {
    let device = adaptor.device(device).expect("device");
    let mut tx = device.transaction(Some(&format!("live-12c-{value}")));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(value);
    });
    tx.load(call).expect("load");
    // The qualified units: `qualify` names each fence from its scope and
    // the epoch of its key.
    tx.qualify(call)
        .expect("qualify")
        .units_for_execution()
        .first()
        .cloned()
        .expect("a unit")
}

/// Submits one attempt, then resolves it from its receipt if it is in
/// doubt, and records both with what the device shows.
#[expect(clippy::too_many_arguments, reason = "one case, all of its facts")]
fn case(
    name: &str,
    codec: &dyn Transactions,
    call: &Call,
    unit: &Unit,
    run: &str,
    sent: &dyn Fn() -> usize,
    after: &dyn Fn() -> Value,
    between: &dyn Fn(),
) {
    let journal = Journal::default();
    let attempt = format!("{run}.1");
    let submitted = codec.submit(call, unit, run, &attempt, &journal);
    between();
    let before = sent();
    let resolved = match &submitted {
        Outcome::InDoubt { .. } => {
            Some(codec.resolve(call, unit, run, &attempt, journal.last(&attempt).as_ref()))
        }
        _ => None,
    };
    record(
        name,
        json!({"submit": outcome(&submitted), "resolve": resolved.as_ref().map(outcome),
               "changes_sent_by_resolve": sent() - before, "device": after()}),
    );
    let _ = codec.release(call, unit);
}

#[expect(clippy::too_many_lines, reason = "one live run, case by case")]
fn ltm(shell: &Shell, journal: &str) {
    let (_, err) = tmsh(
        shell,
        &format!(
            "create auth partition {PARTITION}\ncreate ltm pool {POOL} members add {{ {WEB1} {{ ratio 2 }} {WEB2} {{ ratio 1 }} }}"
        ),
    );
    record("setup", json!({"stderr": err.trim()}));
    let exchange = Arc::new(CurlExchange::new(shell.clone()));
    let carrier = Arc::new(ShellTmsh::new(shell.clone()));
    let adaptor = Adaptor::open(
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
        Providers::journal(journal).expect("journal"),
    )
    .expect("adaptor");
    let call = Call::new();
    let rest_codec = RestCodec::new(exchange.clone());
    let tmsh_codec = TmshCodec::new(carrier.clone());
    let commits = || exchange.sent("PATCH", "/mgmt/tm/transaction/");
    let device = || json!({"ratio": ratio(shell)});
    let nothing = || {};

    // REST: a drop at each point of the transaction.
    // A drop before send goes again in the driver, up to three tries: one
    // drop shows the retry, three show the attempt that never went out.
    let points = [
        (
            "rest-begin-lost-reply",
            "POST",
            "/mgmt/tm/transaction",
            Drop::AfterApply,
            1,
        ),
        (
            "rest-queue-lost-reply",
            "POST",
            "/mgmt/tm/ltm/data-group",
            Drop::AfterApply,
            1,
        ),
        (
            "rest-step-not-sent-once",
            "PUT",
            "/mgmt/tm/ltm/pool/",
            Drop::BeforeSend,
            1,
        ),
        (
            "rest-commit-not-sent-once",
            "PATCH",
            "/mgmt/tm/transaction/",
            Drop::BeforeSend,
            1,
        ),
        (
            "rest-commit-not-sent-each-try",
            "PATCH",
            "/mgmt/tm/transaction/",
            Drop::BeforeSend,
            3,
        ),
        (
            "rest-commit-lost-reply",
            "PATCH",
            "/mgmt/tm/transaction/",
            Drop::AfterApply,
            1,
        ),
        (
            "rest-commit-during-restart",
            "PATCH",
            "/mgmt/tm/transaction/",
            Drop::Restart,
            1,
        ),
    ];
    for (index, (name, method, path, drop, times)) in points.into_iter().enumerate() {
        let unit = ratio_unit(&adaptor, "lab", &call, 10 + i64::try_from(index).unwrap());
        exchange.clear_faults();
        for _ in 0..times {
            exchange.fault(method, path, drop);
        }
        let restart = || {
            if drop == Drop::Restart {
                record("rest-back-after-s", json!(rest_back(shell)));
            }
        };
        case(
            name,
            &rest_codec,
            &call,
            &unit,
            &format!("r{index}"),
            &commits,
            &device,
            &restart,
        );
    }

    // REST: the transaction is gone after a restart before the resolve.
    let unit = ratio_unit(&adaptor, "lab", &call, 20);
    exchange.clear_faults();
    exchange.fault("PATCH", "/mgmt/tm/transaction/", Drop::AfterApply);
    let restart = || {
        let _ = shell.run("bigstart restart restjavad\n");
        record("rest-back-after-s", json!(rest_back(shell)));
    };
    case(
        "rest-lost-reply-then-restart",
        &rest_codec,
        &call,
        &unit,
        "r9",
        &commits,
        &device,
        &restart,
    );

    // tmsh: the submit not sent once, then at each try, and its reply lost.
    let submits = || carrier.submits();
    for (name, times, value) in [
        ("tmsh-submit-not-sent-once", 1, 30),
        ("tmsh-submit-not-sent-each-try", 3, 32),
    ] {
        let unit = ratio_unit(&adaptor, "lab-tmsh", &call, value);
        carrier
            .refuse_submits
            .store(times, std::sync::atomic::Ordering::SeqCst);
        case(
            name,
            &tmsh_codec,
            &call,
            &unit,
            &format!("t{value}"),
            &submits,
            &device,
            &nothing,
        );
    }
    let unit = ratio_unit(&adaptor, "lab-tmsh", &call, 31);
    carrier
        .lose_next_submit
        .store(true, std::sync::atomic::Ordering::SeqCst);
    case(
        "tmsh-submit-lost-reply",
        &tmsh_codec,
        &call,
        &unit,
        "t2",
        &submits,
        &device,
        &nothing,
    );

    exchange.clear_faults();
    // Two attempts of different runs at the same time, each on its own
    // connection: one commits, the other loses the race.
    for (name, first_tmsh) in [
        ("rest-and-rest-at-once", false),
        ("tmsh-and-rest-at-once", true),
    ] {
        let unit = ratio_unit(&adaptor, "lab", &call, if first_tmsh { 41 } else { 40 });
        let tmsh_unit = ratio_unit(
            &adaptor,
            "lab-tmsh",
            &call,
            if first_tmsh { 41 } else { 40 },
        );
        let other = RestCodec::new(Arc::new(CurlExchange::new(shell.clone())));
        let (a, b) = std::thread::scope(|scope| {
            let a = scope.spawn(|| {
                if first_tmsh {
                    tmsh_codec.submit(&call, &tmsh_unit, "race-a", "race-a.1", &Journal::default())
                } else {
                    rest_codec.submit(&call, &unit, "race-a", "race-a.1", &Journal::default())
                }
            });
            let b = scope
                .spawn(|| other.submit(&call, &unit, "race-b", "race-b.1", &Journal::default()));
            (a.join().unwrap(), b.join().unwrap())
        });
        let fence = rest(
            shell,
            &format!("/ltm/data-group/internal/~{PARTITION}~{}", unit.fence),
        );
        let (groups, _, _) = shell
            .run(&format!(
                "tmsh -q -c 'cd /{PARTITION}; list ltm data-group internal one-line' 2>&1\n"
            ))
            .expect("shell");
        record(
            name,
            json!({"a": outcome(&a), "b": outcome(&b), "fence": fence["records"], "device": device(),
                   "fences": [&tmsh_unit.fence, &unit.fence], "groups": groups.lines().collect::<Vec<_>>()}),
        );
        let _ = rest_codec.release(&call, &unit);
        let _ = tmsh_codec.release(&call, &tmsh_unit);
    }
}

fn policy_id(shell: &Shell) -> Option<String> {
    let reply = rest(shell, "/asm/policies?$select=id,fullPath");
    reply["items"]
        .as_array()?
        .iter()
        .find(|p| p["fullPath"] == POLICY)
        .and_then(|p| p["id"].as_str())
        .map(str::to_owned)
}

#[expect(clippy::too_many_lines, reason = "one live run, case by case")]
fn cycle(shell: &Shell) {
    let (_, err) = tmsh(shell, &format!("create auth partition {PARTITION}"));
    let (_, err2) = tmsh(
        shell,
        &format!(
            "cd /{PARTITION}\ncreate cli transaction\ncreate apm policy access-policy ap12c\ncreate apm profile access ap12c access-policy ap12c accept-languages add {{ en }}\nsubmit cli transaction"
        ),
    );
    let (out, _, _) = shell
        .run(&format!(
            "curl -s -u admin: -H Content-Type:application/json -X POST http://localhost:8100/mgmt/tm/asm/policies -d '{{\"name\":\"p12c\",\"partition\":\"{PARTITION}\",\"applicationLanguage\":\"utf-8\"}}' -o /dev/null -w '%{{http_code}}'\n"
        ))
        .expect("shell");
    record(
        "setup",
        json!({"stderr": [err.trim(), err2.trim()], "policy": out.trim()}),
    );
    let Some(id) = policy_id(shell) else {
        record("setup", json!({"error": "no policy"}));
        return;
    };
    let exchange = Arc::new(CurlExchange::new(shell.clone()));
    let codec = RestCodec::new(exchange.clone());
    let call = Call::new();
    let url = |name: &str| Step::Rest {
        method: "POST".into(),
        path: format!("/mgmt/tm/asm/policies/{id}/urls"),
        body: json!({"name": name, "protocol": "http"}),
    };
    let policy = ObjectRef::new("asm/policy", POLICY);
    let bulks = || exchange.sent("POST", "/mgmt/tm/asm/tasks/bulk");
    let urls = || {
        let reply = rest(shell, &format!("/asm/policies/{id}/urls?$select=name"));
        let mut names: Vec<String> = reply["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|u| u["name"].as_str().map(str::to_owned))
            .collect();
        names.sort();
        json!({"urls": names})
    };
    let nothing = || {};

    case(
        "waf-bulk",
        &codec,
        &call,
        &waf_bulk_unit(policy.clone(), vec![url("/a12c"), url("/b12c")]),
        "w1",
        &bulks,
        &urls,
        &nothing,
    );
    case(
        "waf-bulk-one-bad-request",
        &codec,
        &call,
        &waf_bulk_unit(policy.clone(), vec![url("/c12c"), url("/a12c")]),
        "w2",
        &bulks,
        &urls,
        &nothing,
    );
    exchange.clear_faults();
    exchange.fault("POST", "/mgmt/tm/asm/tasks/bulk", Drop::AfterApply);
    case(
        "waf-bulk-lost-reply",
        &codec,
        &call,
        &waf_bulk_unit(policy.clone(), vec![url("/d12c")]),
        "w3",
        &bulks,
        &urls,
        &nothing,
    );
    exchange.clear_faults();
    exchange.fault("POST", "/mgmt/tm/asm/tasks/bulk", Drop::BeforeSend);
    case(
        "waf-bulk-not-sent",
        &codec,
        &call,
        &waf_bulk_unit(policy.clone(), vec![url("/e12c")]),
        "w4",
        &bulks,
        &urls,
        &nothing,
    );
    exchange.clear_faults();
    exchange.fault("POST", "/mgmt/tm/asm/tasks/bulk", Drop::AfterApply);
    let restart = || {
        let _ = shell.run("bigstart restart restjavad\n");
        record("rest-back-after-s", json!(rest_back(shell)));
    };
    case(
        "waf-bulk-lost-reply-then-restart",
        &codec,
        &call,
        &waf_bulk_unit(policy.clone(), vec![url("/f12c")]),
        "w5",
        &bulks,
        &urls,
        &restart,
    );
    let tasks = rest(shell, "/asm/tasks/bulk");
    let left: Vec<Value> = tasks["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            t["commands"][0]["uri"]
                .as_str()
                .unwrap_or_default()
                .contains("bigip_unit=")
        })
        .map(|t| t["id"].clone())
        .collect();
    record("waf-bulk-tasks-left-after-release", json!(left));

    // The access apply.
    let profile = ObjectRef::new("apm/profile/access", PROFILE);
    let active =
        || rest(shell, "/apm/profile/access/~bigip_12c_test~ap12c")["tmGeneration"].as_u64();
    let commits = || exchange.sent("PATCH", "/mgmt/tm/transaction/");
    let generation = || json!({"active": active()});
    case(
        "access-apply",
        &codec,
        &call,
        &access_apply_unit(profile.clone(), active()),
        "a1",
        &commits,
        &generation,
        &nothing,
    );
    exchange.clear_faults();
    exchange.fault("PATCH", "/mgmt/tm/transaction/", Drop::AfterApply);
    let operator = || {
        tmsh(
            shell,
            &format!("modify apm profile access {PROFILE} generation-action increment"),
        );
    };
    case(
        "access-apply-lost-reply-and-an-operator-apply",
        &codec,
        &call,
        &access_apply_unit(profile.clone(), active()),
        "a2",
        &commits,
        &generation,
        &operator,
    );
    exchange.clear_faults();
    exchange.fault("PATCH", "/mgmt/tm/transaction/", Drop::AfterApply);
    case(
        "access-apply-lost-reply-then-restart",
        &codec,
        &call,
        &access_apply_unit(profile.clone(), active()),
        "a3",
        &commits,
        &generation,
        &restart,
    );
    exchange.clear_faults();
    let unit = access_apply_unit(profile.clone(), active());
    let other = RestCodec::new(Arc::new(CurlExchange::new(shell.clone())));
    let before = active();
    let (a, b) = std::thread::scope(|scope| {
        let a =
            scope.spawn(|| codec.submit(&call, &unit, "race-a", "race-a.1", &Journal::default()));
        let b =
            scope.spawn(|| other.submit(&call, &unit, "race-b", "race-b.1", &Journal::default()));
        (a.join().unwrap(), b.join().unwrap())
    });
    record(
        "access-apply-two-at-once",
        json!({"a": outcome(&a), "b": outcome(&b), "active_before": before, "active_after": active()}),
    );
    let _ = codec.release(&call, &unit);
    // A higher generation alone: an operator applies, and a receipt whose
    // transaction is gone has no fence.
    let unit = access_apply_unit(profile.clone(), active());
    let receipt = Receipt::Apply {
        owner: profile,
        task: Some("1".into()),
        active_before: active(),
        sent: true,
        at: None,
    };
    operator();
    let resolved = codec.resolve(&call, &unit, "a5", "a5.1", Some(&receipt));
    record(
        "access-apply-higher-generation-alone",
        json!({"resolve": outcome(&resolved), "device": generation()}),
    );
    std::thread::sleep(Duration::from_secs(1));
}

/// Each field of an observation and its parts, one line each.
fn walk(o: &bigip_object::Observation, lines: &mut Vec<String>) {
    for (name, state) in &o.fields {
        lines.push(format!("{} {name} {state:?}", o.key));
    }
    for part in o.parts.values() {
        walk(part, lines);
    }
}

/// Prints what each driver gives for the fence of the pool: its epoch and
/// the facts that its digest reads.
fn diagnose(shell: &Shell) {
    let (_, err) = tmsh(
        shell,
        &format!(
            "create auth partition {PARTITION}\ncreate ltm pool {POOL} members add {{ {WEB1} {{ ratio 2 }} {WEB2} {{ ratio 1 }} }}"
        ),
    );
    record("setup", json!({"stderr": err.trim()}));
    let call = Call::new();
    let key = pool(POOL);
    let rest_codec = RestCodec::new(Arc::new(CurlExchange::new(shell.clone())));
    let tmsh_codec = TmshCodec::new(Arc::new(ShellTmsh::new(shell.clone())));
    let facts = |source: Arc<dyn bigip_adaptor::Source>| {
        let view = bigip_adaptor::Appliance::new("lab", bigip_adaptor::Bound::Codec(source), None)
            .load(&call, std::slice::from_ref(&key))
            .expect("load");
        let observation = view.observation(&key).cloned();
        let mut lines = vec![];
        if let Some(o) = &observation {
            walk(o, &mut lines);
        }
        (
            bigip_adaptor::port::scope_digest(observation.as_ref()),
            lines,
        )
    };
    let (rest_digest, rest_lines) = facts(Arc::new(rest_codec.clone()));
    let (tmsh_digest, tmsh_lines) = facts(Arc::new(TmshCodec::new(Arc::new(ShellTmsh::new(
        shell.clone(),
    )))));
    record(
        "diagnose",
        json!({
            "epochs": [rest_codec.fence_epoch(&call, &key).ok(), tmsh_codec.fence_epoch(&call, &key).ok()],
            "digests": [rest_digest, tmsh_digest],
            "rest_only": rest_lines.iter().filter(|l| !tmsh_lines.contains(l)).collect::<Vec<_>>(),
            "tmsh_only": tmsh_lines.iter().filter(|l| !rest_lines.contains(l)).collect::<Vec<_>>(),
        }),
    );
}

fn main() {
    let mode = std::env::args().nth(1).expect("ltm or cycle");
    let journal = std::env::args()
        .nth(2)
        .unwrap_or_else(|| std::env::temp_dir().join("bigip-12c").display().to_string());
    let shell = Shell::from_env();
    record("config-before", json!(digest(&shell)));
    teardown(&shell);
    match mode.as_str() {
        "ltm" => ltm(&shell, &journal),
        "cycle" => cycle(&shell),
        "diagnose" => diagnose(&shell),
        other => panic!("unknown mode {other}"),
    }
    teardown(&shell);
    record("config-after", json!(digest(&shell)));
}

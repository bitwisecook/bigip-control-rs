// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A WAF policy against a live lab device, through the public transaction:
//! the load from REST, from the WAF shell and from the policy document, and
//! their comparison; a change with its apply in one bulk task through each
//! carrier, and its revert; the refusal of a plan when a change of another
//! writer waits for an apply; and a lost reply of the bulk task, which the
//! mark of the attempt resolves without a second send.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device. The
//! device needs ASM provisioned. The example makes a test partition with one
//! policy and deletes them. WAF changes save themselves, so roll the device
//! back to its snapshot after the run.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_waf -- JOURNAL
//! ```

#![expect(
    clippy::disallowed_methods,
    reason = "this program runs on a host with a clock and threads"
)]

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::port::{Outcome, Receipt, Recorder, Step, Transactions};
use bigip_control::blocking::{Adaptor, Device, Driver, Providers, Transaction};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::transport::asm_shell::AsmShell;
use bigip_control::{Call, FieldState, Observation, Problem, Value};
use bigip_object::ObjectRef;
use serde_json::{Value as Json, json};
use support::{CurlExchange, Drop, Shell, ShellTmsh, digest, error_json, quote, record};

const PARTITION: &str = "bigip_waf_test";
const POLICY: &str = "/bigip_waf_test/wp";
const BULK: &str = "/mgmt/tm/asm/tasks/bulk";

/// One REST request as the administrator, through the local port.
fn rest(shell: &Shell, method: &str, path: &str, body: Option<&Json>) -> Json {
    let data = body.map_or_else(String::new, |b| format!("-d {}", quote(&b.to_string())));
    let (out, _, _) = shell
        .run(&format!(
            "curl -s -u admin: -H Content-Type:application/json -X {method} {data} {}\n",
            quote(&format!("http://localhost:8100/mgmt/tm{path}"))
        ))
        .expect("shell");
    serde_json::from_str(&out).unwrap_or(Json::Null)
}

fn policy_id(shell: &Shell) -> Option<String> {
    let found = rest(
        shell,
        "GET",
        "/asm/policies?%24filter=fullPath%20eq%20%27%2Fbigip_waf_test%2Fwp%27&%24select=id",
        None,
    );
    found["items"][0]["id"].as_str().map(str::to_owned)
}

/// Applies the policy outside the library, and waits for the task.
fn apply_raw(shell: &Shell, id: &str) -> Json {
    let link = format!("https://localhost/mgmt/tm/asm/policies/{id}");
    let task = rest(
        shell,
        "POST",
        "/asm/tasks/apply-policy",
        Some(&json!({"policyReference": {"link": link}})),
    );
    let task_id = task["id"].as_str().unwrap_or_default().to_owned();
    for _ in 0..60 {
        let now = rest(
            shell,
            "GET",
            &format!("/asm/tasks/apply-policy/{task_id}"),
            None,
        );
        if matches!(now["status"].as_str(), Some("COMPLETED" | "FAILURE")) {
            return json!({"status": now["status"]});
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    json!({"status": "running"})
}

fn setup(shell: &Shell) {
    let (out, err, _) = shell
        .run(&format!("tmsh -q create auth partition {PARTITION} 2>&1\n"))
        .expect("shell");
    let made = rest(
        shell,
        "POST",
        "/asm/policies",
        Some(&json!({
            "name": "wp", "partition": PARTITION, "applicationLanguage": "utf-8",
            "enforcementMode": "blocking", "description": "start",
            "template": {"name": "POLICY_TEMPLATE_FUNDAMENTAL"}
        })),
    );
    let id = made["id"].as_str().unwrap_or_default().to_owned();
    let url = rest(
        shell,
        "POST",
        &format!("/asm/policies/{id}/urls"),
        Some(&json!({"name": "/a", "protocol": "http", "isAllowed": true})),
    );
    // The first apply of a new policy marks it modified again a moment
    // later; a second apply settles it.
    let mut applied = apply_raw(shell, &id);
    std::thread::sleep(Duration::from_secs(5));
    applied = json!([applied, apply_raw(shell, &id)]);
    record(
        "setup",
        json!({
            "partition": format!("{out}{err}").trim(),
            "policy": made["fullPath"], "url": url["name"], "apply": applied,
        }),
    );
}

fn teardown(shell: &Shell) {
    let deleted = policy_id(shell).map(|id| {
        let reply = rest(shell, "DELETE", &format!("/asm/policies/{id}"), None);
        reply["fullPath"].clone()
    });
    // A delete never acts outside the test partition.
    let (out, err, _) = shell
        .run(&format!(
            "tmsh -q list auth partition {PARTITION} >/dev/null 2>&1 || {{ echo absent; exit 0; }}\n\
             tmsh -q delete auth partition {PARTITION} 2>&1\necho $?\n"
        ))
        .expect("shell");
    record(
        "teardown",
        json!({"policy": deleted, "partition": format!("{out}{err}").trim()}),
    );
}

/// The policy as the device shows it, outside the library.
fn waf_state(shell: &Shell) -> Json {
    let Some(id) = policy_id(shell) else {
        return json!({"present": false});
    };
    let policy = rest(shell, "GET", &format!("/asm/policies/{id}"), None);
    let urls = rest(shell, "GET", &format!("/asm/policies/{id}/urls"), None);
    let urls: Vec<Json> = urls["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|u| json!([u["protocol"], u["name"], u["performStaging"]]))
        .collect();
    json!({
        "enforcement_mode": policy["enforcementMode"],
        "description": policy["description"],
        "is_modified": policy["isModified"],
        "urls": urls,
    })
}

/// The fields and parts where two observations differ, with each state.
fn differences(a: &Observation, b: &Observation) -> Vec<Json> {
    let mut out = vec![];
    let mut fields: Vec<&str> = a
        .fields
        .keys()
        .chain(b.fields.keys())
        .map(AsRef::as_ref)
        .collect();
    fields.sort_unstable();
    fields.dedup();
    for field in fields {
        let (x, y) = (a.field(field), b.field(field));
        if x != y {
            out.push(json!({"field": field, "a": format!("{x:?}"), "b": format!("{y:?}")}));
        }
    }
    let mut parts: Vec<&str> = a
        .parts
        .keys()
        .chain(b.parts.keys())
        .map(AsRef::as_ref)
        .collect();
    parts.sort_unstable();
    parts.dedup();
    for part in parts {
        match (a.parts.get(part), b.parts.get(part)) {
            (Some(x), Some(y)) => {
                for d in differences(x, y) {
                    out.push(json!({"part": part, "difference": d}));
                }
            }
            (x, y) => out.push(json!({"part": part, "a": x.is_some(), "b": y.is_some()})),
        }
    }
    out
}

/// The fields that the document gives, where the read differs.
fn document_differences(document: &Observation, read: &Observation) -> Vec<Json> {
    let mut out = vec![];
    for (field, state) in &document.fields {
        let other = read.field(field);
        if matches!(state, FieldState::Unread(_)) || matches!(other, FieldState::Unread(_)) {
            continue;
        }
        if *state != other {
            out.push(json!({"field": field, "document": format!("{state:?}"), "read": format!("{other:?}")}));
        }
    }
    for (name, part) in &document.parts {
        match read.parts.get(name) {
            Some(other) => {
                for d in document_differences(part, other) {
                    out.push(json!({"part": name, "difference": d}));
                }
            }
            None => out.push(json!({"part": name, "read": false})),
        }
    }
    out
}

fn summary(o: &Observation) -> Json {
    json!({
        "fields": o.fields.iter().filter(|(_, s)| s.value().is_some()).count(),
        "parts": o.parts.keys().collect::<Vec<_>>(),
        "activation": o.activation.as_ref().map(|a| format!("{:?}", a.unapplied)),
    })
}

/// The loads from REST, from the WAF shell and from each policy document,
/// compared.
fn loads(call: &Call, adaptor: &Adaptor, shell: &Shell) {
    let key = ObjectRef::new("asm/policy", POLICY);
    let load = |name: &str| {
        adaptor
            .device(name)
            .and_then(|d| d.load(call, &[key.clone()][..]))
            .map(|view| view.observation(&key).cloned())
    };
    let from_rest = load("lab");
    let from_shell = load("lab-shell");
    let mut result = json!({
        "rest": from_rest.as_ref().map(|o| o.as_ref().map(summary)).map_err(error_json),
        "shell": from_shell.as_ref().map(|o| o.as_ref().map(summary)).map_err(error_json),
    });
    let rest_view = from_rest.ok().flatten();
    if let (Some(a), Ok(Some(b))) = (&rest_view, &from_shell) {
        result["rest_vs_shell"] =
            json!({"same": a.same_facts(b), "differences": differences(a, b)});
    }
    for form in ["min-json-file", "json-file"] {
        let file = format!("/var/tmp/bigip-waf-{form}.json");
        let (out, err, _) = shell
            .run(&format!(
                "rm -f {file}; tmsh -q save asm policy {POLICY} {form} {file} >/dev/null 2>&1; cat {file} 2>/dev/null; rm -f {file}\n"
            ))
            .expect("shell");
        let document =
            bigip_adaptor::codec::asm::document_view("lab", &out, form == "min-json-file")
                .map(|view| view.observation(&key).cloned());
        result[form] = match (&document, &rest_view) {
            (Ok(Some(doc)), Some(read)) => json!({
                "summary": summary(doc),
                "differences": document_differences(doc, read),
            }),
            (Ok(_), _) => json!({"missing": true, "bytes": out.len(), "stderr": err.trim()}),
            (Err(problem), _) => {
                json!({"error": problem.code, "message": problem.message, "bytes": out.len()})
            }
        };
    }
    record("loads", result);
}

/// One transaction: load, qualify, commit; then the revert. Records the
/// steps, the outcomes and the device after each.
fn change_and_revert(
    call: &Call,
    device: &Device,
    shell: &Shell,
    step: &str,
    edit: impl FnOnce(&mut Transaction),
) {
    let before = waf_state(shell);
    let mut tx = device.transaction(Some(&format!("{step}-{}", std::process::id())));
    edit(&mut tx);
    let loaded = tx.load(call);
    let qualified = tx.qualify(call);
    let units: Vec<Json> = qualified.as_ref().map_or_default(|p| {
        p.units_for_execution()
            .iter()
            .map(|u| {
                json!({
                    "key": u.key.to_string(),
                    "route": u.route,
                    "guarantee": u.guarantee.as_str(),
                    "steps": u.steps.iter().map(Step::native).collect::<Vec<_>>(),
                })
            })
            .collect()
    });
    let committed = qualified.is_ok().then(|| tx.commit(call));
    let after = waf_state(shell);
    let reverted = committed
        .as_ref()
        .and_then(|c| c.as_ref().ok())
        .filter(|c| c.is_committed())
        .map(|c| {
            // The revert of an added part is a delete that a create cannot
            // undo: the service gives the part fields of its own.
            let mut c = c.clone();
            c.accept_irreversible();
            c.revert(call)
        });
    record(
        step,
        json!({
            "load": loaded.err().map(|e| error_json(&e)),
            "qualify": qualified.as_ref().err().map(error_json),
            "units": units,
            "committed": committed.as_ref().map(|c| c.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).map_err(error_json)),
            "before": before,
            "after": after,
            "revert": reverted.as_ref().map(|r| r.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).map_err(error_json)),
            "after_revert": waf_state(shell),
        }),
    );
}

/// Keeps the receipts of each attempt, as a journal does.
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

fn outcome(o: &Outcome) -> Json {
    match o {
        Outcome::Committed { attempt, readback } => {
            json!({"committed": attempt, "drift": readback.drift})
        }
        Outcome::LostRace { winner } => json!({"lost_race": winner}),
        Outcome::InDoubt { cause, .. } => json!({"in_doubt": cause.code}),
        Outcome::NotCommitted { proof, cause } => {
            json!({"not_committed": proof.as_str(), "cause": cause.code})
        }
        Outcome::Refused { problem, .. } => {
            json!({"refused": problem.code, "message": problem.message})
        }
        Outcome::Satisfied { .. } => json!({"satisfied": true}),
    }
}

/// The bulk task of a plan, sent with its reply lost after the device ran
/// it, then resolved from the receipt alone. The resolve must not send the
/// task again.
fn lost_reply(call: &Call, device: &Device, exchange: &Arc<CurlExchange>, shell: &Shell) {
    let policy = ObjectRef::new("asm/policy", POLICY);
    let mut tx = device.transaction(None);
    tx.set(&policy, &["description"], Value::Text("lost".into()));
    let units = tx
        .load(call)
        .ok()
        .and_then(|()| tx.qualify(call).ok())
        .map_or_default(|p| p.units_for_execution().to_vec());
    let codec = RestCodec::new(exchange.clone());
    let before = waf_state(shell);
    let mut results = vec![];
    for (index, unit) in units.iter().enumerate() {
        let journal = Journal::default();
        let attempt = format!("waf-lost-{index}.1");
        exchange.fault("POST", BULK, Drop::AfterApply);
        let sent = codec.submit(call, unit, "waf-lost", &attempt, &journal);
        let tasks = exchange.sent("POST", BULK);
        // The task runs on; the resolve waits for its end.
        std::thread::sleep(Duration::from_secs(5));
        let receipt = journal
            .0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(a, _)| *a == attempt)
            .map(|(_, r)| r.clone());
        let resolved = codec.resolve(call, unit, "waf-lost", &attempt, receipt.as_ref());
        results.push(json!({
            "steps": unit.steps.iter().map(Step::native).collect::<Vec<_>>(),
            "submit": outcome(&sent),
            "resolve": outcome(&resolved),
            "tasks_sent_after_resolve": exchange.sent("POST", BULK) - tasks,
            "release": codec.release(call, unit).err().map(|p| p.code),
        }));
    }
    record(
        "rest-waf-lost-reply",
        json!({"units": results, "before": before, "after": waf_state(shell)}),
    );
}

/// A change of another writer that waits for an apply refuses the plan,
/// since the apply would put it into effect too.
fn foreign_change(call: &Call, device: &Device, shell: &Shell, step: &str) {
    let id = policy_id(shell).unwrap_or_default();
    rest(
        shell,
        "PATCH",
        &format!("/asm/policies/{id}"),
        Some(&json!({"description": format!("other writer {step}")})),
    );
    let policy = ObjectRef::new("asm/policy", POLICY);
    let mut tx = device.transaction(None);
    tx.set(
        &policy,
        &["description"],
        Value::Text(format!("{step}-mine").into()),
    );
    let qualified = tx.qualify(call);
    record(
        step,
        json!({
            "qualify": qualified.as_ref().err().map(error_json),
            "device": waf_state(shell),
            "apply": apply_raw(shell, &id),
        }),
    );
}

fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let call = Call::new();
    record("config-before", json!(digest(&shell)));
    teardown(&shell);
    setup(&shell);

    let exchange = Arc::new(CurlExchange::new(shell.clone()));
    let carrier = Arc::new(ShellTmsh::new(shell.clone()));
    let adaptor = Adaptor::open(
        [
            (
                "lab",
                Driver::from(RestDriver::new(Connection::exchange(exchange.clone()))),
            ),
            (
                "lab-shell",
                Driver::from(TmshDriver::new(Connection::tmsh(carrier)))
                    .with_asm(Connection::exchange(AsmShell::new(shell.clone(), "admin"))),
            ),
        ],
        Providers::journal(&journal).expect("journal"),
    )
    .expect("adaptor");
    loads(&call, &adaptor, &shell);

    let policy = ObjectRef::new("asm/policy", POLICY);
    for (driver, name) in [("rest", "lab"), ("shell", "lab-shell")] {
        let device = adaptor.device(name).expect("device");
        // Field changes on the policy and on a part, with the apply.
        change_and_revert(
            &call,
            &device,
            &shell,
            &format!("{driver}-waf-change"),
            |tx| {
                tx.set(
                    &policy,
                    &["enforcement-mode"],
                    Value::Text("transparent".into()),
                );
                tx.set(
                    &policy,
                    &["description"],
                    Value::Text(format!("{driver}-change").into()),
                );
                tx.set(
                    &policy,
                    &["urls", "http:/a", "perform-staging"],
                    Value::Flag(true),
                );
            },
        );
        // A new part. Its revert deletes it.
        let new_url = policy
            .clone()
            .part("asm/policy/url", &format!("https:/{driver}"));
        change_and_revert(
            &call,
            &device,
            &shell,
            &format!("{driver}-waf-add-part"),
            |tx| {
                tx.add(&new_url, [("is-allowed".to_owned(), Value::Flag(true))]);
            },
        );
        foreign_change(
            &call,
            &device,
            &shell,
            &format!("{driver}-waf-foreign-change"),
        );
    }
    lost_reply(
        &call,
        &adaptor.device("lab").expect("device"),
        &exchange,
        &shell,
    );
    loads(&call, &adaptor, &shell);

    teardown(&shell);
    record("config-after", json!(digest(&shell)));
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Apply cycles against a live lab device, through the public transaction
//! of each driver: the draft and the publish of an LTM policy, and the
//! apply of an access profile after a change of a policy item. Each case
//! records the planned steps, the outcome and the device after it. A change
//! of another writer that is not in effect must refuse the plan.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device. The
//! device needs access provisioned. The example makes a test partition and
//! deletes it. It never saves the configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_cycles -- JOURNAL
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
use bigip_control::blocking::{Adaptor, Device, Driver, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Problem, Value};
use bigip_object::ObjectRef;
use serde_json::json;
use support::{CurlExchange, Drop, Shell, ShellTmsh, digest, error_json, record, tmsh};

const PARTITION: &str = "bigip_cyc_test";
const POLICY: &str = "/bigip_cyc_test/lp";
const PROFILE: &str = "/bigip_cyc_test/ap";
const ENTRY: &str = "/bigip_cyc_test/ent";
const ALLOW: &str = "/bigip_cyc_test/end_allow";

fn setup(shell: &Shell) {
    let p = PARTITION;
    let mut errors = vec![];
    for script in [
        format!(
            "create auth partition {p}\n\
             cd /{p}\n\
             create ltm pool p1\n\
             create ltm policy Drafts/lp strategy first-match requires add {{ http }} controls add {{ forwarding }} rules add {{ r1 {{ actions add {{ 0 {{ forward select pool /{p}/p1 }} }} }} }}\n\
             publish ltm policy Drafts/lp"
        ),
        // An access profile and its policy must be made in one transaction.
        format!(
            "cd /{p}\n\
             create cli transaction\n\
             create apm policy agent ending-allow end_allow_ag {{ }}\n\
             create apm policy policy-item end_allow {{ agents add {{ /{p}/end_allow_ag {{ type ending-allow }} }} caption Allow color 1 item-type ending }}\n\
             create apm policy agent ending-deny end_deny_ag {{ }}\n\
             create apm policy policy-item end_deny {{ agents add {{ /{p}/end_deny_ag {{ type ending-deny }} }} caption Deny color 2 item-type ending }}\n\
             create apm policy policy-item ent {{ caption Start color 1 rules {{ {{ caption fallback next-item /{p}/end_allow }} }} }}\n\
             create apm policy access-policy ap {{ default-ending /{p}/end_deny items add {{ /{p}/end_allow {{ }} /{p}/end_deny {{ }} /{p}/ent {{ }} }} start-item /{p}/ent }}\n\
             create apm profile access ap access-policy ap accept-languages add {{ en }}\n\
             submit cli transaction"
        ),
        format!("modify apm profile access /{p}/ap generation-action increment"),
    ] {
        let (out, err) = tmsh(shell, &script);
        let text = format!("{out}{err}");
        errors.extend(
            text.lines()
                .filter(|l| !l.contains("added to the current transaction") && !l.trim().is_empty())
                .map(str::to_owned),
        );
    }
    record("setup", json!({"output": errors}));
    settle();
}

fn teardown(shell: &Shell) {
    let p = PARTITION;
    // Without the partition, a `cd` fails and a delete would act on
    // /Common: nothing runs then.
    let script = format!(
        "tmsh -q list auth partition {p} >/dev/null 2>&1 || {{ echo absent; exit 0; }}\n\
         tmsh -q -c 'cd /{p}; delete ltm policy all' 2>&1\n\
         tmsh -q -c 'cd /{p}/Drafts; delete ltm policy all' 2>/dev/null\n\
         tmsh -q <<'EOF'\n\
         cd /{p}\n\
         create cli transaction\n\
         delete apm profile access all\n\
         delete apm policy access-policy all\n\
         delete apm policy policy-item all\n\
         delete apm policy agent ending-allow all\n\
         delete apm policy agent ending-deny all\n\
         submit cli transaction\n\
         EOF\n\
         for g in $(tmsh -q -c 'cd /{p}; list ltm data-group internal one-line' 2>/dev/null | awk '{{print $4}}'); do tmsh -q delete ltm data-group internal /{p}/$g; done\n\
         tmsh -q -c 'cd /{p}; delete ltm pool all' 2>&1\n\
         tmsh -q delete sys folder /{p}/Drafts 2>/dev/null\n\
         tmsh -q delete auth partition {p} 2>&1\n\
         echo $?\n"
    );
    let (out, err, _) = shell.run(&script).expect("shell");
    record("cleanup", json!({"output": format!("{out}{err}").trim()}));
}

/// The time that the access marker needs to show a change, with a margin.
fn settle() {
    std::thread::sleep(Duration::from_secs(3));
}

/// A REST GET as root, through the local port.
fn rest(shell: &Shell, path: &str) -> serde_json::Value {
    let (out, _, _) = shell
        .run(&format!(
            "curl -s -u admin: http://localhost:8100/mgmt/tm{path}"
        ))
        .expect("shell");
    serde_json::from_str(&out).unwrap_or(serde_json::Value::Null)
}

fn policy_state(shell: &Shell, name: &str) -> serde_json::Value {
    let path = name.replace('/', "~");
    let published = rest(shell, &format!("/ltm/policy/{path}"));
    let draft = rest(
        shell,
        &format!(
            "/ltm/policy/{}",
            path.replacen(
                &format!("~{PARTITION}~"),
                &format!("~{PARTITION}~Drafts~"),
                1
            )
        ),
    );
    json!({
        "published": published.get("code").is_none(),
        "description": published["description"],
        "generation": published["generation"],
        "draft_copy": published["draftCopy"],
        "draft": draft.get("code").is_none(),
    })
}

fn access_state(shell: &Shell) -> serde_json::Value {
    let profile = rest(shell, "/apm/profile/access/~bigip_cyc_test~ap");
    let stats = rest(shell, "/apm/profile/access/~bigip_cyc_test~ap/stats");
    let marker = stats["entries"]
        .as_object()
        .and_then(|e| e.values().next())
        .map(|e| e["nestedStats"]["entries"]["configSyncState"]["description"].clone());
    let entry = rest(shell, "/apm/policy/policy-item/~bigip_cyc_test~ent");
    let allow = rest(shell, "/apm/policy/policy-item/~bigip_cyc_test~end_allow");
    json!({
        "active": profile["tmGeneration"],
        "generation": profile["generation"],
        "marker": marker,
        "entry_caption": entry["caption"],
        "allow_caption": allow["caption"],
    })
}

/// One transaction: load, qualify, commit. Records the planned steps of
/// each unit, the outcome and the device.
fn write(
    call: &Call,
    device: &Device,
    step: &str,
    edit: impl FnOnce(&mut bigip_control::blocking::Transaction),
    state: impl Fn() -> serde_json::Value,
) {
    let before = state();
    let mut tx = device.transaction(Some(&format!("{step}-{}", std::process::id())));
    edit(&mut tx);
    let loaded = tx.load(call);
    let qualified = tx.qualify(call);
    let units: Vec<serde_json::Value> = qualified.as_ref().map_or_default(|p| {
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
    let status = committed
        .as_ref()
        .and_then(|c| c.as_ref().ok())
        .and_then(|c| c.run().status().ok())
        .map(|s| s.state);
    if committed.is_some() {
        settle();
    }
    record(
        step,
        json!({
            "load": loaded.err().map(|e| error_json(&e)),
            "qualify": qualified.as_ref().err().map(error_json),
            "units": units,
            "committed": committed.as_ref().map(|c| c.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok()),
            "run": status,
            "error": committed.as_ref().and_then(|c| c.as_ref().err().map(error_json)),
            "before": before,
            "after": state(),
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

fn outcome(o: &Outcome) -> serde_json::Value {
    match o {
        Outcome::Committed { attempt, readback } => {
            json!({"committed": attempt, "audit": readback.audit.as_ref().map(|a| a.fields.iter().map(|f| json!({"path": f.path, "current": f.current, "standing": format!("{:?}", f.standing)})).collect::<Vec<_>>())})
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

/// The units of a qualified plan, sent through the codec with the reply of
/// each commit lost, then resolved from the receipts alone. The resolve
/// must never send a change: the publish and the apply run one time.
fn lost_replies(
    call: &Call,
    device: &Device,
    exchange: &Arc<CurlExchange>,
    step: &str,
    edit: impl FnOnce(&mut bigip_control::blocking::Transaction),
    state: impl Fn() -> serde_json::Value,
) {
    let mut tx = device.transaction(None);
    edit(&mut tx);
    let units = tx
        .load(call)
        .ok()
        .and_then(|()| tx.qualify(call).ok())
        .map_or_default(|p| p.units_for_execution().to_vec());
    let codec = RestCodec::new(exchange.clone());
    let before = state();
    let mut results = vec![];
    for (index, unit) in units.iter().enumerate() {
        let journal = Journal::default();
        let attempt = format!("{step}-{index}.1");
        exchange.fault("PATCH", "/mgmt/tm/transaction/", Drop::AfterApply);
        let sent = codec.submit(call, unit, step, &attempt, &journal);
        let commits = exchange.sent("PATCH", "/mgmt/tm/transaction/");
        let receipt = journal
            .0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(a, _)| *a == attempt)
            .map(|(_, r)| r.clone());
        let resolved = codec.resolve(call, unit, step, &attempt, receipt.as_ref());
        results.push(json!({
            "unit": unit.steps.iter().map(Step::native).collect::<Vec<_>>(),
            "submit": outcome(&sent),
            "resolve": outcome(&resolved),
            "commits_sent_after_resolve": exchange.sent("PATCH", "/mgmt/tm/transaction/") - commits,
        }));
        let _ = codec.release(call, unit);
    }
    settle();
    record(
        step,
        json!({"units": results, "before": before, "after": state()}),
    );
}

/// The cases of one driver: the policy draft and publish, a foreign draft,
/// a new policy, an access item with its apply, and a foreign change.
fn driver_cases(call: &Call, adaptor: &Adaptor, shell: &Shell, driver: &str, name: &str) {
    let policy = ObjectRef::new("ltm/policy", POLICY);
    let entry = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let profile_state = || access_state(shell);
    let lp_state = || policy_state(shell, POLICY);
    let device = adaptor.device(name).expect("device");
    let text = |t: &str| Value::Text(format!("{driver}-{t}").into());
    // A published policy: a draft, then its edit and the publish with
    // one fence.
    write(
        call,
        &device,
        &format!("{driver}-policy-description"),
        |tx| tx.set(&policy, &["description"], text("blue")),
        lp_state,
    );
    // A draft of another writer: the publish would take its changes.
    let (_, err) = tmsh(shell, &format!("modify ltm policy {POLICY} create-draft"));
    record(
        &format!("{driver}-other-writer-drafts"),
        json!({"stderr": err.trim()}),
    );
    write(
        call,
        &device,
        &format!("{driver}-policy-with-a-foreign-draft"),
        |tx| tx.set(&policy, &["description"], text("green")),
        lp_state,
    );
    tmsh(shell, &format!("delete ltm policy /{PARTITION}/Drafts/lp"));
    // A new policy: made as a draft and published in one unit.
    let new = ObjectRef::new("ltm/policy", &format!("/{PARTITION}/lq{driver}"));
    let new_name = new.name.as_deref().unwrap_or_default().to_owned();
    write(
        call,
        &device,
        &format!("{driver}-policy-new"),
        |tx| {
            tx.add(
                &new,
                [("strategy".to_owned(), Value::Text("first-match".into()))],
            );
        },
        || policy_state(shell, &new_name),
    );
    // An item of an access policy: the store, then one apply of the
    // profile that the view links to it.
    write(
        call,
        &device,
        &format!("{driver}-access-item"),
        |tx| tx.set(&entry, &["caption"], text("Begin")),
        profile_state,
    );
    // A stored change of another writer that is not in effect.
    tmsh(
        shell,
        &format!("modify apm policy policy-item {ALLOW} caption Other-{driver}"),
    );
    settle();
    write(
        call,
        &device,
        &format!("{driver}-access-with-a-foreign-change"),
        |tx| tx.set(&entry, &["caption"], text("Again")),
        profile_state,
    );
    tmsh(
        shell,
        &format!("modify apm profile access {PROFILE} generation-action increment"),
    );
    settle();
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
                "lab-tmsh",
                TmshDriver::new(Connection::tmsh(carrier)).into(),
            ),
        ],
        Providers::journal(&journal).expect("journal"),
    )
    .expect("adaptor");
    let policy = ObjectRef::new("ltm/policy", POLICY);
    let entry = ObjectRef::new("apm/policy/policy-item", ENTRY);
    let profile_state = || access_state(&shell);
    let lp_state = || policy_state(&shell, POLICY);

    for (driver, name) in [("rest", "lab"), ("tmsh", "lab-tmsh")] {
        driver_cases(&call, &adaptor, &shell, driver, name);
    }

    // Lost replies through REST: each unit of the plan commits, its reply
    // is lost, and the receipt resolves it.
    let device = adaptor.device("lab").expect("device");
    lost_replies(
        &call,
        &device,
        &exchange,
        "rest-policy-lost-replies",
        |tx| tx.set(&policy, &["description"], Value::Text("lost".into())),
        lp_state,
    );
    lost_replies(
        &call,
        &device,
        &exchange,
        "rest-access-lost-replies",
        |tx| tx.set(&entry, &["caption"], Value::Text("Lost".into())),
        profile_state,
    );

    teardown(&shell);
    record("config-after", json!(digest(&shell)));
}

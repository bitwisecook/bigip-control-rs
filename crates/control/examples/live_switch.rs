// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Step 12f against a live lab device: a virtual transaction that changes a
//! WAF policy and an access profile that traffic uses, and a virtual
//! server. The prepare stages a copy of each and applies it; the switch
//! publishes the LTM policy that enables the WAF copy, moves the virtual
//! server to the access copy, records the generations and changes the
//! virtual server, in one native transaction. The example also drops the
//! connection in each phase, and makes a switch fail on its fence after the
//! prepare.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device. The
//! device needs ASM provisioned. The example makes a test partition and
//! deletes it. WAF changes save themselves, so roll the device back to its
//! snapshot after the run.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_switch -- JOURNAL [CASE...]
//! ```

#![expect(
    clippy::disallowed_methods,
    reason = "this program runs on a host with a clock and threads"
)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use bigip_control::blocking::{Adaptor, Device, Providers, Transaction};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Value};
use bigip_object::ObjectRef;
use serde_json::{Value as Json, json};
use support::{CurlExchange, Drop, Shell, digest, digest_text, error_json, quote, record, tmsh};

const PARTITION: &str = "bigip_switch_test";
const WAF: &str = "/bigip_switch_test/waf1";
const LTM: &str = "/bigip_switch_test/lp";
const VIRTUAL: &str = "/bigip_switch_test/vs";
const ACCESS: &str = "/bigip_switch_test/ap";
const ENTRY: &str = "/bigip_switch_test/ent";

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

fn wait_task(shell: &Shell, route: &str, task: &Json) -> Json {
    let id = task["id"].as_str().unwrap_or_default().to_owned();
    for _ in 0..120 {
        let now = rest(shell, "GET", &format!("{route}/{id}"), None);
        if matches!(now["status"].as_str(), Some("COMPLETED" | "FAILURE")) {
            return now["status"].clone();
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    json!("running")
}

fn setup(shell: &Shell) {
    // Just after provisioning, the WAF service takes a while to answer.
    for _ in 0..60 {
        if rest(shell, "GET", "/asm/policies?%24top=1", None)["items"].is_array() {
            break;
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    let (out, err) = tmsh(shell, &format!("create auth partition {PARTITION}"));
    let made = rest(
        shell,
        "POST",
        "/asm/policies",
        Some(&json!({
            "name": "waf1", "partition": PARTITION, "applicationLanguage": "utf-8",
            "enforcementMode": "blocking",
            "template": {"name": "POLICY_TEMPLATE_FUNDAMENTAL"}
        })),
    );
    let id = made["id"].as_str().unwrap_or_default().to_owned();
    let link = format!("https://localhost/mgmt/tm/asm/policies/{id}");
    let mut applied = vec![];
    for _ in 0..2 {
        let task = rest(
            shell,
            "POST",
            "/asm/tasks/apply-policy",
            Some(&json!({"policyReference": {"link": link}})),
        );
        applied.push(wait_task(shell, "/asm/tasks/apply-policy", &task));
        std::thread::sleep(Duration::from_secs(5));
    }
    let (ltm, ltm_err) = tmsh(
        shell,
        &format!(
            "cd /{PARTITION}
create ltm pool p members add {{ 10.99.12.10:80 }}
create ltm policy Drafts/lp strategy first-match requires add {{ http }} controls add {{ asm }} rules add {{ r1 {{ actions add {{ 0 {{ asm enable policy {WAF} }} }} }} }}
publish ltm policy Drafts/lp
create cli transaction
create apm policy agent ending-allow end_allow_ag {{ }}
create apm policy policy-item end_allow {{ agents add {{ /{PARTITION}/end_allow_ag {{ type ending-allow }} }} caption Allow color 1 item-type ending }}
create apm policy agent ending-deny end_deny_ag {{ }}
create apm policy policy-item end_deny {{ agents add {{ /{PARTITION}/end_deny_ag {{ type ending-deny }} }} caption Deny color 2 item-type ending }}
create apm policy policy-item ent {{ caption Begin color 1 rules {{ {{ caption fallback next-item /{PARTITION}/end_allow }} }} }}
create apm policy access-policy ap {{ default-ending /{PARTITION}/end_deny items add {{ /{PARTITION}/end_allow {{ }} /{PARTITION}/end_deny {{ }} /{PARTITION}/ent {{ }} }} start-item /{PARTITION}/ent }}
create apm profile access ap access-policy ap accept-languages add {{ en }}
submit cli transaction
modify apm profile access ap generation-action increment
create ltm virtual vs destination 10.99.12.6:80 ip-protocol tcp pool p profiles add {{ http websecurity ap }} policies add {{ lp }} description start"
        ),
    );
    record(
        "setup",
        json!({"partition": format!("{out}{err}").trim(), "policy": made["fullPath"],
               "apply": applied, "ltm": format!("{ltm}{ltm_err}").trim()}),
    );
}

fn teardown(shell: &Shell) {
    let (out, err) = tmsh(
        shell,
        &format!(
            "cd /{PARTITION}
delete ltm virtual vs
delete ltm policy Drafts/lp
delete ltm policy lp
delete ltm pool p
delete ltm node 10.99.12.10
delete sys folder Drafts"
        ),
    );
    // The access objects of every generation, users first.
    let mut access = 0;
    for collection in [
        "/apm/profile/access",
        "/apm/policy/access-policy",
        "/apm/policy/policy-item",
        "/apm/policy/agent/ending-allow",
        "/apm/policy/agent/ending-deny",
        "/apm/policy/customization-group",
    ] {
        let found = rest(
            shell,
            "GET",
            &format!("{collection}?%24select=fullPath"),
            None,
        );
        for item in found["items"].as_array().into_iter().flatten() {
            let path = item["fullPath"].as_str().unwrap_or_default();
            if path.starts_with(&format!("/{PARTITION}/")) {
                let name = path.replace('/', "~");
                rest(shell, "DELETE", &format!("{collection}/{name}"), None);
                access += 1;
            }
        }
    }
    let policies = rest(shell, "GET", "/asm/policies?%24select=id,fullPath", None);
    let mut deleted = vec![];
    for item in policies["items"].as_array().into_iter().flatten() {
        let path = item["fullPath"].as_str().unwrap_or_default();
        if path.starts_with(&format!("/{PARTITION}/")) {
            let id = item["id"].as_str().unwrap_or_default();
            rest(shell, "DELETE", &format!("/asm/policies/{id}"), None);
            deleted.push(path.to_owned());
        }
    }
    let (groups, _) = tmsh(
        shell,
        &format!("cd /{PARTITION}\nlist ltm data-group internal one-line"),
    );
    for line in groups.lines() {
        if let Some(name) = line.split_whitespace().nth(3) {
            tmsh(
                shell,
                &format!("delete ltm data-group internal /{PARTITION}/{name}"),
            );
        }
    }
    let (gone, gone_err) = tmsh(shell, &format!("delete auth partition {PARTITION}"));
    record(
        "teardown",
        json!({"tmsh": format!("{out}{err}").lines().count(), "waf": deleted, "access": access,
               "partition": format!("{gone}{gone_err}").trim()}),
    );
}

/// What traffic uses: the WAF policy of the LTM policy, the profiles of the
/// virtual server, its description, and the record of generations.
fn state(shell: &Shell) -> Json {
    let lp = rest(
        shell,
        "GET",
        "/ltm/policy/~bigip_switch_test~lp?expandSubcollections=true",
        None,
    );
    let waf = lp["rulesReference"]["items"][0]["actionsReference"]["items"][0]["policy"].clone();
    let vs = rest(
        shell,
        "GET",
        "/ltm/virtual/~bigip_switch_test~vs?expandSubcollections=true",
        None,
    );
    let profiles: Vec<Json> = vs["profilesReference"]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| p["name"].clone())
        .collect();
    let (groups, _) = tmsh(
        shell,
        &format!("cd /{PARTITION}\nlist ltm data-group internal one-line"),
    );
    let groups: Vec<&str> = groups
        .lines()
        .filter(|l| l.contains("bigip_gen_"))
        .collect();
    let policies = rest(
        shell,
        "GET",
        "/asm/policies?%24select=fullPath,active,isModified,enforcementMode",
        None,
    );
    let wafs: Vec<Json> = policies["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| {
            p["fullPath"]
                .as_str()
                .is_some_and(|f| f.contains(PARTITION))
        })
        .cloned()
        .collect();
    let (draft, _) = tmsh(shell, &format!("list ltm policy /{PARTITION}/Drafts/lp"));
    let made = rest(shell, "GET", "/apm/profile/access?%24select=fullPath", None);
    let access_profiles: Vec<Json> = made["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| p["fullPath"].clone())
        .filter(|p| p.as_str().is_some_and(|f| f.contains(PARTITION)))
        .collect();
    let access = profiles
        .iter()
        .filter_map(Json::as_str)
        .find(|p| p.starts_with("ap"))
        .map(|p| format!("/{PARTITION}/{p}"));
    let entry = access.as_deref().map(|a| {
        let item = format!("{ENTRY}{}", a.trim_start_matches(ACCESS));
        let item = rest(
            shell,
            "GET",
            &format!("/apm/policy/policy-item/{}", item.replace('/', "~")),
            None,
        );
        let profile = rest(
            shell,
            "GET",
            &format!("/apm/profile/access/{}", a.replace('/', "~")),
            None,
        );
        json!({"caption": item["caption"], "active": profile["tmGeneration"]})
    });
    json!({"waf": waf, "profiles": profiles, "description": vs["description"],
           "access": access, "entry": entry, "access_profiles": access_profiles,
           "generations": groups, "policies": wafs,
           "draft": !draft.trim().is_empty()})
}

/// The WAF policy that traffic uses, and the other enforcement mode.
fn current(shell: &Shell) -> (String, &'static str) {
    let now = state(shell);
    let waf = now["waf"].as_str().unwrap_or(WAF).to_owned();
    let mode = now["policies"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["fullPath"] == waf.as_str())
        .and_then(|p| p["enforcementMode"].as_str());
    let other = if mode == Some("blocking") {
        "transparent"
    } else {
        "blocking"
    };
    (waf, other)
}

fn edits(tx: &mut Transaction, shell: &Shell, waf: &str, mode: &str, description: &str) {
    // The entry item of the access profile in effect: a copy names its items
    // with its own suffix.
    let now = state(shell);
    let access = now["access"].as_str().unwrap_or(ACCESS);
    let entry = format!("{ENTRY}{}", access.trim_start_matches(ACCESS));
    tx.set(
        &ObjectRef::new("apm/policy/policy-item", &entry),
        &["caption"],
        Value::Text(format!("{description} {mode}").into()),
    );
    tx.set(
        &ObjectRef::new("asm/policy", waf),
        &["enforcement-mode"],
        Value::Text(mode.into()),
    );
    tx.set(
        &ObjectRef::new("ltm/virtual", VIRTUAL),
        &["description"],
        Value::Text(description.into()),
    );
}

fn plan(tx: &mut Transaction, call: &Call) -> Json {
    let loaded = tx.load(call).map_err(|e| error_json(&e)).err();
    match tx.qualify(call) {
        Ok(preview) => json!({"loaded": loaded, "units": preview
            .units_for_execution()
            .iter()
            .map(|u| json!({"key": u.key.to_string(), "route": u.route,
                "joined": u.joined.iter().map(|j| j.key.to_string()).collect::<Vec<_>>(),
                "steps": u.each().flat_map(|o| o.steps.iter().map(|s| digest_text(&s.native()))).count()}))
            .collect::<Vec<_>>()}),
        Err(error) => json!({"loaded": loaded, "qualify": error_json(&error)}),
    }
}

/// One change, with an optional fault, and the resolution of a run that
/// ended in doubt.
fn case(
    call: &Call,
    adaptor: &Adaptor,
    device: &Device,
    shell: &Shell,
    exchange: &CurlExchange,
    step: &str,
    fault: Option<(&str, &str, usize, Drop)>,
) {
    let before = state(shell);
    let (waf, mode) = current(shell);
    let mut tx = device.transaction(Some(&format!("{step}-{}", std::process::id())));
    edits(&mut tx, shell, &waf, mode, step);
    let planned = plan(&mut tx, call);
    if let Some((method, path, skip, drop)) = fault {
        // A request that is not sent can go again, so a refusal holds for
        // each try.
        let tries = if drop == Drop::BeforeSend { 4 } else { 1 };
        for _ in 0..tries {
            exchange.fault_after(method, path, skip, drop);
        }
    }
    let committed = tx.commit(call);
    let first = match &committed {
        Ok(outcome) => json!({"committed": outcome.is_committed(), "attempt": outcome.attempt()}),
        Err(error) => error_json(error),
    };
    let unused = std::mem::take(&mut *exchange.faults.lock().unwrap()).len();
    // A run in doubt resolves from the device, with no second send. A task
    // that still runs keeps it in doubt for a while.
    let resolved = committed.as_ref().err().and_then(|e| e.run()).map(|run| {
        let mut asked = 0;
        loop {
            asked += 1;
            match adaptor.run(&run.0).and_then(|r| r.outcome(call)) {
                Ok(outcome) => {
                    break json!({"committed": outcome.is_committed(), "attempt": outcome.attempt(), "asked": asked});
                }
                Err(error) if asked < 12 && error.problem().code.contains("running") => {
                    std::thread::sleep(Duration::from_secs(10));
                }
                Err(error) => break json!({"error": error_json(&error), "asked": asked}),
            }
        }
    });
    record(
        step,
        json!({"waf": waf, "mode": mode, "unused_faults": unused, "plan": planned, "commit": first, "resolved": resolved,
               "before": before, "after": state(shell)}),
    );
}

/// After the prepare, another writer makes the fence of the switch: the
/// switch fails, and the published LTM policy and its draft stay.
fn fenced(call: &Call, device: &Device, shell: &Shell, journal: &str) {
    let (waf, mode) = current(shell);
    let mut tx = device.transaction(Some(&format!("fenced-{}", std::process::id())));
    edits(&mut tx, shell, &waf, mode, "fenced");
    let planned = plan(&mut tx, call);
    let prepared = match tx.prepare(call) {
        Ok(prepared) => prepared,
        Err(error) => {
            record(
                "fenced",
                json!({"plan": planned, "prepare": error_json(&error)}),
            );
            return;
        }
    };
    // The prepare arranged the units: the journal of the run names the
    // switch and its fence.
    let run: Json = std::fs::read(format!("{journal}/{}.json", prepared.run().id()))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let switch = run["switch"]
        .as_u64()
        .and_then(|i| run["units"][usize::try_from(i).ok()?]["fence"].as_str())
        .unwrap_or_default()
        .to_owned();
    let snapshot = |shell: &Shell| {
        let (published, _) = tmsh(shell, &format!("list ltm policy {LTM}"));
        let (draft, _) = tmsh(shell, &format!("list ltm policy /{PARTITION}/Drafts/lp"));
        (
            digest_text(&published),
            digest_text(&draft),
            !draft.trim().is_empty(),
        )
    };
    let before = snapshot(shell);
    let (fence_out, fence_err) = tmsh(
        shell,
        &format!(
            "create ltm data-group internal /{PARTITION}/{switch} type string records add {{ other {{ data writer }} }}"
        ),
    );
    let outcome = prepared.commit(call);
    let after = snapshot(shell);
    record(
        "fenced",
        json!({"plan": planned, "fence": !switch.is_empty(),
               "made": format!("{fence_out}{fence_err}").trim(),
               "commit": outcome.map_or_else(|e| error_json(&e), |o| json!({"committed": o.is_committed()})),
               "published_unchanged": before.0 == after.0,
               "draft_unchanged": before.1 == after.1, "draft_present": after.2,
               "state": state(shell)}),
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
    let adaptor = Adaptor::open(
        [(
            "lab",
            RestDriver::new(Connection::exchange(exchange.clone())),
        )],
        Providers::journal(&journal).expect("journal"),
    )
    .expect("adaptor");
    let device = adaptor.device("lab").expect("device");
    record("start", state(&shell));
    // The cases to run: all, or those that the arguments name.
    let only: Vec<String> = std::env::args().skip(2).collect();
    let wanted = |step: &str| only.is_empty() || only.iter().any(|o| o == step);
    let run = |step: &str, fault: Option<(&str, &str, usize, Drop)>| {
        if wanted(step) {
            case(&call, &adaptor, &device, &shell, &exchange, step, fault);
        }
    };
    let start = exchange.log.lock().unwrap().len();
    run("switch", None);
    // Every REST transaction of a run, by what it holds: the locks, the
    // stage of the access copy, its store and apply, the draft of the LTM
    // policy, the switch and the release. The reply of the first commit of
    // each kind is lost, after the device ran it.
    let kinds = support::commit_kinds(&exchange.log.lock().unwrap()[start..]);
    record("commits", json!(kinds));
    run(
        "drop-import",
        Some(("POST", "/asm/tasks/import-policy", 0, Drop::AfterApply)),
    );
    run(
        "drop-bulk",
        Some(("POST", "/asm/tasks/bulk", 0, Drop::AfterApply)),
    );
    run(
        "drop-apply",
        Some(("POST", "/asm/tasks/apply-policy", 0, Drop::AfterApply)),
    );
    // The number of renews changes from run to run, so each fault waits for
    // the first commit of its kind, not for a position.
    let mut seen: Vec<&String> = vec![];
    for kind in &kinds {
        if seen.contains(&kind) {
            continue;
        }
        seen.push(kind);
        if wanted(&format!("drop-{kind}")) {
            exchange.fault_commit(kind, Drop::AfterApply);
            run(&format!("drop-{kind}"), None);
        }
    }
    // The device refuses a request of the switch: the abort removes the
    // copies and the draft that the prepare staged.
    run(
        "refuse-switch",
        Some((
            "POST",
            "/mgmt/tm/ltm/virtual/~bigip_switch_test~vs/profiles",
            0,
            Drop::BeforeSend,
        )),
    );
    // The device refuses each try of the commit of the switch.
    if wanted("refuse-last") {
        for _ in 0..4 {
            exchange.fault_commit("switch", Drop::BeforeSend);
        }
        run("refuse-last", None);
    }
    if wanted("fenced") {
        fenced(&call, &device, &shell, &journal);
    }
    record(
        "recover",
        json!(
            adaptor
                .recover(&call)
                .map(|r| r.len())
                .map_err(|e| error_json(&e))
                .ok()
        ),
    );
    teardown(&shell);
    record("config-after", json!(digest(&shell)));
}

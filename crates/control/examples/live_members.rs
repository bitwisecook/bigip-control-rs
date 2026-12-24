// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The members of the apply cycles against a live lab device: an agent and a
//! customization group of an access policy, and the lists and the schedule
//! that a firewall policy uses. Each change goes over iControl REST and over
//! tmsh, then a second preview, then the revert. The case `raw` changes the
//! members with tmsh alone and records if the device waits for an apply.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device. The
//! device needs access and the firewall provisioned. The build needs private
//! capability records for the writes. The example makes a test partition and
//! deletes it, sets the two on-demand modes of the firewall back, and never
//! saves the configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_members -- JOURNAL [access|firewall|raw...]
//! ```

mod support;

use std::sync::Arc;
use std::time::Duration;

use bigip_adaptor::port::Step;
use bigip_control::blocking::{Adaptor, CommitOutcome, Device, Drivers, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Value};
use bigip_object::ObjectRef;
use serde_json::{Value as Json, json};
use support::{CurlExchange, Shell, ShellTmsh, digest, error_json, quote, record, tmsh};

const PARTITION: &str = "bigip_mem_test";
const PROFILE: &str = "/apm/profile/access/~bigip_mem_test~ap";
const MODES: [&str; 2] = ["on-demand-compilation", "on-demand-rule-deploy"];

/// A member, the field that a case changes, and its new value.
type Member = (&'static str, &'static str, &'static str, &'static str);

const ACCESS: [Member; 2] = [
    (
        "apm/policy/agent/logon-page",
        "logon",
        "post-var-name1",
        "user",
    ),
    ("apm/policy/customization-group", "logon", "type", "logout"),
];

const FIREWALL: [Member; 4] = [
    ("security/firewall/rule-list", "rl", "description", "blue"),
    (
        "security/firewall/address-list",
        "al",
        "description",
        "blue",
    ),
    ("security/firewall/port-list", "pl", "description", "blue"),
    (
        "security/firewall/schedule",
        "sc",
        "daily-hour-start",
        "09:00",
    ),
];

/// Changes of the members with tmsh, each with its way back.
const RAW: [(&str, &str, &str); 11] = [
    (
        "address-list-content",
        "modify security firewall address-list al addresses add { 192.0.2.2 }",
        "modify security firewall address-list al addresses delete { 192.0.2.2 }",
    ),
    (
        "address-list-description",
        "modify security firewall address-list al description raw",
        "modify security firewall address-list al description none",
    ),
    (
        "net-address-list-content",
        "modify net address-list al addresses add { 192.0.2.3 }",
        "modify net address-list al addresses delete { 192.0.2.3 }",
    ),
    (
        "port-list-content",
        "modify security firewall port-list pl ports add { 8080 }",
        "modify security firewall port-list pl ports delete { 8080 }",
    ),
    (
        "port-list-description",
        "modify security firewall port-list pl description raw",
        "modify security firewall port-list pl description none",
    ),
    (
        "net-port-list-content",
        "modify net port-list pl ports add { 8081 }",
        "modify net port-list pl ports delete { 8081 }",
    ),
    (
        "rule-list-rule",
        "modify security firewall rule-list rl rules modify { r1 { action drop } }",
        "modify security firewall rule-list rl rules modify { r1 { action accept } }",
    ),
    (
        "rule-list-description",
        "modify security firewall rule-list rl description raw",
        "modify security firewall rule-list rl description none",
    ),
    (
        "schedule-hour",
        "modify security firewall schedule sc daily-hour-start 10:00",
        "modify security firewall schedule sc daily-hour-start 08:00",
    ),
    (
        "schedule-description",
        "modify security firewall schedule sc description raw",
        "modify security firewall schedule sc description none",
    ),
    (
        "unused-address-list",
        "create security firewall address-list unused addresses add { 192.0.2.4 }",
        "delete security firewall address-list unused",
    ),
];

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

/// Runs a tmsh script in the test partition and gives what it printed.
fn native(shell: &Shell, script: &str) -> String {
    let (out, err) = tmsh(shell, &format!("cd /{PARTITION}\n{script}"));
    format!("{out}{err}").trim().to_owned()
}

fn setup(shell: &Shell, wanted: &dyn Fn(&str) -> bool) {
    let (out, err) = tmsh(shell, &format!("create auth partition {PARTITION}"));
    record("setup-partition", json!(format!("{out}{err}").trim()));
    let p = PARTITION;
    if wanted("access") || wanted("raw") {
        let steps = [
            "create apm policy customization-group logon { type logon }".to_owned(),
            format!(
                "create cli transaction\n\
                 create apm policy agent logon-page logon {{ customization-group /{p}/logon }}\n\
                 create apm policy agent ending-deny deny {{ }}\n\
                 create apm policy policy-item deny {{ agents add {{ /{p}/deny {{ type ending-deny }} }} caption Deny color 2 item-type ending }}\n\
                 create apm policy policy-item page {{ agents add {{ /{p}/logon {{ type logon-page }} }} caption Page color 1 item-type action rules {{ {{ caption fallback next-item /{p}/deny }} }} }}\n\
                 create apm policy policy-item ent {{ caption Start color 1 rules {{ {{ caption fallback next-item /{p}/page }} }} }}\n\
                 create apm policy access-policy ap {{ default-ending /{p}/deny items add {{ /{p}/deny {{ }} /{p}/ent {{ }} /{p}/page {{ }} }} start-item /{p}/ent }}\n\
                 create apm profile access ap access-policy ap accept-languages add {{ en }}\n\
                 submit cli transaction"
            ),
            "modify apm profile access ap generation-action increment".to_owned(),
        ];
        for step in steps {
            record("setup-access", json!(native(shell, &step)));
        }
    }
    if wanted("firewall") || wanted("raw") {
        for step in [
            "create security firewall address-list al addresses add { 192.0.2.1 }",
            "create security firewall port-list pl ports add { 80 }",
            "create security firewall schedule sc daily-hour-start 08:00 daily-hour-end 18:00",
            "create security firewall rule-list rl rules add { r1 { action accept ip-protocol tcp place-before first schedule sc source { address-lists add { al } } destination { port-lists add { pl } } } }",
            "create security firewall policy fp rules add { r1 { rule-list rl place-before first } }",
            "create ltm virtual vs destination 192.0.2.50:80 ip-protocol tcp profiles add { tcp } fw-enforced-policy fp",
        ] {
            record("setup-firewall", json!(native(shell, step)));
        }
    }
    settle(shell);
}

fn teardown(shell: &Shell) {
    let p = PARTITION;
    // Without the partition, a `cd` fails and a delete would act on
    // /Common: nothing runs then.
    let script = format!(
        "tmsh -q list auth partition {p} >/dev/null 2>&1 || {{ echo absent; exit 0; }}\n\
         tmsh -q <<'EOF'\n\
         cd /{p}\n\
         delete ltm virtual all\n\
         delete security firewall policy all\n\
         delete security firewall rule-list all\n\
         delete security firewall schedule all\n\
         delete security firewall address-list all\n\
         delete security firewall port-list all\n\
         create cli transaction\n\
         delete apm profile access all\n\
         delete apm policy access-policy all\n\
         delete apm policy policy-item all\n\
         delete apm policy agent logon-page all\n\
         delete apm policy agent ending-deny all\n\
         submit cli transaction\n\
         delete apm policy customization-group all\n\
         EOF\n\
         tmsh -q -c 'cd /{p}; delete ltm virtual-address all' 2>/dev/null\n\
         tmsh -q delete auth partition {p} 2>&1\n\
         echo $?\n"
    );
    let (out, err, _) = shell.run(&script).expect("shell");
    record("cleanup", json!(format!("{out}{err}").trim()));
}

fn compiler(shell: &Shell) -> Json {
    let stats = rest(shell, "GET", "/security/firewall/current-state/stats", None);
    let entries = stats["entries"]
        .as_object()
        .and_then(|entries| entries.values().next())
        .map_or(Json::Null, |entry| entry["nestedStats"]["entries"].clone());
    json!({
        "status": entries["pccdStatus"]["description"],
        "blob": entries["activeBlob"]["description"],
        "deployed": entries["ruleDeployEndTimeFmt"]["description"],
    })
}

/// Waits until the compiler has no work of its own left, for a minute.
fn settle(shell: &Shell) {
    for _ in 0..20 {
        std::thread::sleep(Duration::from_secs(3));
        let state = compiler(shell);
        let status = state["status"].as_str().unwrap_or("quiescent");
        if matches!(
            status,
            "quiescent" | "pending-compilation" | "pending-deployment"
        ) {
            return;
        }
    }
}

fn access_state(shell: &Shell) -> Json {
    let stats = rest(shell, "GET", &format!("{PROFILE}/stats"), None);
    let marker = stats["entries"]
        .as_object()
        .and_then(|entries| entries.values().next())
        .map(|entry| entry["nestedStats"]["entries"]["configSyncState"]["description"].clone());
    json!({"marker": marker, "active": rest(shell, "GET", PROFILE, None)["tmGeneration"]})
}

fn modes(shell: &Shell) -> [Json; 2] {
    MODES
        .map(|mode| rest(shell, "GET", &format!("/security/firewall/{mode}"), None)["mode"].clone())
}

fn set_modes(shell: &Shell, values: [&Json; 2]) {
    for (mode, value) in MODES.iter().zip(values) {
        let path = format!("/security/firewall/{mode}");
        rest(shell, "PATCH", &path, Some(&json!({ "mode": value })));
    }
    settle(shell);
}

/// One member of one driver: the change, a second preview, and the revert.
fn case(call: &Call, device: &Device, shell: &Shell, step: &str, member: &Member) {
    let (kind, name, field, value) = *member;
    let key = ObjectRef::new(kind, &format!("/{PARTITION}/{name}"));
    let path = format!("/{kind}/~{PARTITION}~{name}");
    let state = || {
        settle(shell);
        json!({"object": rest(shell, "GET", &path, None), "firewall": compiler(shell), "access": access_state(shell)})
    };
    let before = state();
    let edit = |tx: &mut bigip_control::blocking::Transaction| {
        tx.set(&key, &[field], Value::Text(value.into()));
        let loaded = tx.load(call);
        let plan = tx.qualify(call);
        let steps: Vec<Vec<String>> = plan.as_ref().map_or_default(|plan| {
            let units = plan.units_for_execution();
            units
                .iter()
                .map(|unit| unit.steps.iter().map(Step::native).collect())
                .collect()
        });
        let ready = plan.is_ok();
        let error = loaded.err().or(plan.err()).map(|e| error_json(&e));
        (ready, json!({"steps": steps, "error": error}))
    };
    let mut tx = device.transaction(None);
    let (ready, preview) = edit(&mut tx);
    let committed = ready.then(|| tx.commit(call));
    let result = |outcome: &Result<CommitOutcome, bigip_control::Error>| match outcome {
        Ok(outcome) => json!({"committed": outcome.is_committed()}),
        Err(error) => error_json(error),
    };
    let sent = committed.as_ref().map(&result);
    let after = state();
    let repeat = committed
        .is_some()
        .then(|| edit(&mut device.transaction(None)).1);
    let reverted = committed
        .and_then(Result::ok)
        .map(|outcome| result(&outcome.revert(call)));
    record(
        step,
        json!({"preview": preview, "commit": sent, "repeat": repeat, "revert": reverted,
               "before": before, "after": after, "end": state()}),
    );
}

/// The members changed with tmsh, and what then waits for an apply.
fn raw(shell: &Shell) {
    set_modes(shell, [&json!("enabled"), &json!("enabled")]);
    let run = |mode: &str| {
        let path = format!("/security/firewall/{mode}");
        let reply = rest(shell, "POST", &path, Some(&json!({"command": "run"})));
        settle(shell);
        json!({"reply": reply["message"], "state": compiler(shell)["status"]})
    };
    for (name, change, back) in RAW {
        for (step, script) in [("change", change), ("back", back)] {
            let output = native(shell, script);
            settle(shell);
            let state = compiler(shell);
            record(
                &format!("raw-{name}-{step}"),
                json!({"output": output, "state": state, "compile": run(MODES[0]), "deploy": run(MODES[1])}),
            );
        }
    }
    let group = format!("/apm/policy/customization-group/~{PARTITION}~logon");
    record("raw-group", rest(shell, "GET", &group, None));
    let agent = "agent logon-page logon post-var-name1";
    let change = native(shell, &format!("modify apm policy {agent} raw"));
    settle(shell);
    record(
        "raw-agent",
        json!({"output": change, "access": access_state(shell)}),
    );
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let journal = arguments.next().expect("a journal directory");
    let cases: Vec<String> = arguments.collect();
    let wanted = |name: &str| cases.is_empty() || cases.iter().any(|case| case == name);
    let shell = Shell::from_env();
    let call = Call::new();
    record("config-before", json!(digest(&shell)));
    let [compile, deploy] = modes(&shell);
    record("modes-before", json!([compile, deploy]));
    teardown(&shell);
    setup(&shell, &wanted);

    let adaptor = Adaptor::open(
        [
            (
                "rest",
                Drivers::from(RestDriver::new(Connection::exchange(Arc::new(
                    CurlExchange::new(shell.clone()),
                )))),
            ),
            (
                "tmsh",
                TmshDriver::new(Connection::tmsh(Arc::new(ShellTmsh::new(shell.clone())))).into(),
            ),
        ],
        Providers::journal(&journal).expect("journal"),
    )
    .expect("adaptor");
    let on = json!("enabled");
    let off = json!("disabled");
    for driver in ["rest", "tmsh"] {
        let device = adaptor.device(driver).expect("device");
        if wanted("access") {
            for member in &ACCESS {
                let step = format!("{driver}-{}", member.0);
                case(&call, &device, &shell, &step, member);
            }
        }
        if wanted("firewall") {
            for (mode, values) in [("automatic", [&off, &off]), ("on-demand", [&on, &on])] {
                set_modes(&shell, values);
                for member in &FIREWALL {
                    let step = format!("{driver}-{mode}-{}", member.0);
                    case(&call, &device, &shell, &step, member);
                }
            }
        }
    }
    if wanted("raw") {
        raw(&shell);
    }

    teardown(&shell);
    if compile.is_string() && deploy.is_string() {
        set_modes(&shell, [&compile, &deploy]);
    }
    record("modes-after", json!(modes(&shell)));
    record("config-after", json!(digest(&shell)));
}

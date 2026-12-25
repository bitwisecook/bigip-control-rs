// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Change the objects that an access policy and a firewall policy use.
//!
//! Some changes need two steps on BIG-IP: the store, and then an apply that
//! puts the stored change into effect. This program shows which changes need
//! the second step, and that the library adds it.
//!
//! The program has three cases:
//!
//! - `access` changes an agent and a customization group of an access policy.
//! - `firewall` changes the lists and the schedule of a firewall policy.
//! - `raw` changes the firewall lists with tmsh alone, without the library.
//!   It shows if the device waits for an apply after each change.
//!
//! In on-demand mode, the firewall waits until a person or a program starts
//! the compile and the deploy. BIG-IP does not permit this mode and a
//! schedule at the same time. Thus the program uses its schedule only in
//! automatic mode, and deletes it before it turns on on-demand mode. If your
//! device has schedules of its own, BIG-IP refuses on-demand mode.
//!
//! The program changes the device. It makes the partition `bigip_mem_test`,
//! and deletes it at the end. It also sets the two on-demand modes back. It
//! never saves the configuration. Use a test device, and use it alone.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device. The
//! device must have APM and AFM. The build must have private capability
//! records for the writes. Each step prints one line of JSON.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_members -- JOURNAL [access|firewall|raw...]
//! ```

#![expect(
    clippy::disallowed_methods,
    reason = "this program runs on a host with a clock and threads"
)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bigip_adaptor::port::Step;
use bigip_control::blocking::{Adaptor, CommitOutcome, Device, Driver, Providers};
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

/// An object that a policy uses: its kind and name, the field that a case
/// changes, and the new value.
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

/// The lists of the firewall. A description has no effect on traffic, so the
/// preview has one step, the store, in both modes.
const FIREWALL: [Member; 3] = [
    ("security/firewall/rule-list", "rl", "description", "blue"),
    (
        "security/firewall/address-list",
        "al",
        "description",
        "blue",
    ),
    ("security/firewall/port-list", "pl", "description", "blue"),
];

/// The schedule. Its hours have an effect on traffic, so the preview has two
/// steps: the store, and the apply that waits for the device.
const SCHEDULE: Member = (
    "security/firewall/schedule",
    "sc",
    "daily-hour-start",
    "09:00",
);

/// The changes of the case `raw`: a name, the tmsh command, and the command
/// that restores the first value.
///
/// The device waits for an apply after a change of the content of a list, or
/// of a rule. `net address-list` and `net port-list` are other names of the
/// same lists. The device does not wait after a change of a description, and
/// it does not wait for an address list that no rule uses.
const RAW: [(&str, &str, &str); 9] = [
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

/// Makes the partition, and the objects of the cases that you selected.
fn setup(shell: &Shell, wanted: &dyn Fn(&str) -> bool) {
    let (out, err) = tmsh(shell, &format!("create auth partition {PARTITION}"));
    record("setup-partition", json!(format!("{out}{err}").trim()));
    let p = PARTITION;
    if wanted("access") || wanted("raw") {
        // BIG-IP makes an access profile and its policy only in one
        // transaction. The last command applies the policy for the first time.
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
        // A virtual server enforces the policy `fp`. The policy uses the rule
        // list, and the rule in it uses the address list and the port list.
        for step in [
            "create security firewall address-list al addresses add { 192.0.2.1 }",
            "create security firewall port-list pl ports add { 80 }",
            "create security firewall rule-list rl rules add { r1 { action accept ip-protocol tcp place-before first source { address-lists add { al } } destination { port-lists add { pl } } } }",
            "create security firewall policy fp rules add { r1 { rule-list rl place-before first } }",
            "create ltm virtual vs destination 192.0.2.50:80 ip-protocol tcp profiles add { tcp } fw-enforced-policy fp",
        ] {
            record("setup-firewall", json!(native(shell, step)));
        }
    }
    settle(shell);
}

/// Deletes the partition with all its objects.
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

/// Reads what the compiler of the firewall does. `quiescent` means that the
/// stored rules are in effect. `pending-compilation` and `pending-deployment`
/// mean that a stored change waits.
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

/// Reads if the access profile has a change that is not in effect.
fn access_state(shell: &Shell) -> Json {
    let stats = rest(shell, "GET", &format!("{PROFILE}/stats"), None);
    let marker = stats["entries"]
        .as_object()
        .and_then(|entries| entries.values().next())
        .map(|entry| entry["nestedStats"]["entries"]["configSyncState"]["description"].clone());
    json!({"marker": marker, "active": rest(shell, "GET", PROFILE, None)["tmGeneration"]})
}

/// Reads the mode of the compile and the mode of the deploy.
fn modes(shell: &Shell) -> [Json; 2] {
    MODES
        .map(|mode| rest(shell, "GET", &format!("/security/firewall/{mode}"), None)["mode"].clone())
}

/// Sets the two modes. BIG-IP refuses `enabled` for the compile while a
/// schedule exists, so the reply of each change is in the output.
fn set_modes(shell: &Shell, values: [&Json; 2]) {
    for (mode, value) in MODES.iter().zip(values) {
        let path = format!("/security/firewall/{mode}");
        let reply = rest(shell, "PATCH", &path, Some(&json!({ "mode": value })));
        let result = reply.get("message").or(reply.get("mode"));
        record(&format!("set-{mode}"), json!(result));
    }
    settle(shell);
}

/// Makes the schedule, and gives it to the rule in the rule list.
fn add_schedule(shell: &Shell) {
    for step in [
        "create security firewall schedule sc daily-hour-start 08:00 daily-hour-end 18:00",
        "modify security firewall rule-list rl rules modify { r1 { schedule sc } }",
    ] {
        record("add-schedule", json!(native(shell, step)));
    }
    settle(shell);
}

/// Takes the schedule from the rule, and deletes it. BIG-IP refuses to delete
/// a schedule that a rule uses.
fn remove_schedule(shell: &Shell) {
    for step in [
        "modify security firewall rule-list rl rules modify { r1 { schedule none } }",
        "delete security firewall schedule sc",
    ] {
        record("remove-schedule", json!(native(shell, step)));
    }
    settle(shell);
}

/// Shows that the library refuses a new schedule in on-demand mode. The error
/// `bigip.firewall.schedule` is normal here. The library reads the mode with
/// the schedule, so it refuses the change in the preview and sends nothing.
fn refused_schedule(call: &Call, device: &Device, step: &str) {
    let key = ObjectRef::new(SCHEDULE.0, &format!("/{PARTITION}/{}", SCHEDULE.1));
    let hour = ("daily-hour-start".into(), Value::Text("08:00".into()));
    let mut tx = device.transaction(None);
    tx.add(&key, BTreeMap::from([hour]));
    let loaded = tx.load(call);
    let error = loaded.err().or(tx.qualify(call).err());
    record(step, json!(error.map(|e| error_json(&e))));
}

/// Changes one object through the library, and restores it.
fn case(call: &Call, device: &Device, shell: &Shell, step: &str, member: &Member) {
    let (kind, name, field, value) = *member;
    let key = ObjectRef::new(kind, &format!("/{PARTITION}/{name}"));
    let path = format!("/{kind}/~{PARTITION}~{name}");
    let state = || {
        settle(shell);
        json!({"object": rest(shell, "GET", &path, None), "firewall": compiler(shell), "access": access_state(shell)})
    };
    let before = state();
    // Load the object and make the preview. The preview shows the native steps
    // of the driver, and sends none of them.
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
    // Commit the change only if the preview has no error.
    let mut tx = device.transaction(None);
    let (ready, preview) = edit(&mut tx);
    let committed = ready.then(|| tx.commit(call));
    let result = |outcome: &Result<CommitOutcome, bigip_control::Error>| match outcome {
        Ok(outcome) => json!({"committed": outcome.is_committed()}),
        Err(error) => error_json(error),
    };
    let sent = committed.as_ref().map(result);
    let after = state();
    // The value is now on the device, so a second preview has no steps.
    let repeat = committed
        .is_some()
        .then(|| edit(&mut device.transaction(None)).1);
    // The revert restores the first value, with its own apply if one is
    // necessary.
    let reverted = committed
        .and_then(Result::ok)
        .map(|outcome| result(&outcome.revert(call)));
    record(
        step,
        json!({"preview": preview, "commit": sent, "repeat": repeat, "revert": reverted,
               "before": before, "after": after, "end": state()}),
    );
}

/// Changes the lists with tmsh, and shows what then waits for an apply. The
/// device needs on-demand mode, because in automatic mode it applies each
/// change by itself in a few seconds.
fn raw(shell: &Shell) {
    set_modes(shell, [&json!("enabled"), &json!("enabled")]);
    // BIG-IP refuses a new schedule in this mode. The reply is in the output.
    let script = "create security firewall schedule sc daily-hour-start 08:00";
    record("raw-schedule-refused", json!(native(shell, script)));
    // Start one phase. BIG-IP refuses the run if nothing waits for it, and that
    // error is normal for a description.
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
    // In automatic mode, BIG-IP takes the schedule. It then refuses on-demand
    // mode for the compile until the schedule is deleted.
    set_modes(shell, [&json!("disabled"), &json!("disabled")]);
    add_schedule(shell);
    set_modes(shell, [&json!("enabled"), &json!("disabled")]);
    remove_schedule(shell);
    // An agent is part of an access policy. After this change, the marker of
    // the profile shows that the policy waits for its apply.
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
    // Record the state of the device before the first change.
    record("config-before", json!(digest(&shell)));
    let [compile, deploy] = modes(&shell);
    record("modes-before", json!([compile, deploy]));
    // Delete what a run that stopped left. Then start in automatic mode, and
    // make the objects.
    teardown(&shell);
    let on = json!("enabled");
    let off = json!("disabled");
    if wanted("firewall") || wanted("raw") {
        set_modes(&shell, [&off, &off]);
    }
    setup(&shell, &wanted);

    // Open the same device two times: one time over iControl REST, and one time
    // over tmsh. Both must give the same results.
    let adaptor = Adaptor::open(
        [
            (
                "rest",
                Driver::from(RestDriver::new(Connection::exchange(Arc::new(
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
            // The device is in on-demand mode here.
            let step = format!("{driver}-on-demand-refused-schedule");
            refused_schedule(&call, &device, &step);
            // Go back to automatic mode before you make the schedule.
            set_modes(&shell, [&off, &off]);
            add_schedule(&shell);
            let step = format!("{driver}-automatic-{}", SCHEDULE.0);
            case(&call, &device, &shell, &step, &SCHEDULE);
            remove_schedule(&shell);
        }
    }
    if wanted("raw") {
        raw(&shell);
    }

    // Delete the test objects first. Then set the modes that the device had.
    teardown(&shell);
    if compile.is_string() && deploy.is_string() {
        set_modes(&shell, [&compile, &deploy]);
    }
    record("modes-after", json!(modes(&shell)));
    record("config-after", json!(digest(&shell)));
}

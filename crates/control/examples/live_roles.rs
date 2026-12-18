// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Writes of each built-in role of one partition against a lab device: what
//! the role permits commits with the fence of the role, and what it does not
//! permit is refused before any send.
//!
//! `BIGIP_SHELL` opens a root shell on the device. The example makes a test
//! partition and one temporary account for each role, and the local REST
//! port runs each request as that account. It deletes all of them after the
//! run, and never saves the configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_roles -- JOURNAL_DIR
//! ```

mod support;

use std::fmt::Write as _;
use std::sync::Arc;

use bigip_adaptor::port::{FENCE_GROUP, Outcome, Receipt, Recorder, Transactions, Unit};
use bigip_adaptor::rest::RestCodec;
use bigip_control::blocking::{Adaptor, Device, Profile, Providers};
use bigip_control::{Call, Problem, Value, pool};
use serde_json::json;
use support::{CurlExchange, Drop, Shell, digest, error_json, record, tmsh};

const PARTITION: &str = "bigip_roles_test";
const POOL: &str = "/bigip_roles_test/web";
const WEB1: &str = "/bigip_roles_test/192.0.2.30:80";
const WEB2: &str = "/bigip_roles_test/192.0.2.31:80";
const ROLES: [(&str, &str); 3] = [
    ("r_mgr12a", "manager"),
    ("r_ed12a", "application-editor"),
    ("r_op12a", "operator"),
];

struct NoRecord;

/// Keeps the last receipt of each attempt, as a journal does.
#[derive(Default)]
struct Journal(std::sync::Mutex<Vec<(String, Receipt)>>);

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

impl Recorder for NoRecord {
    fn receipt(&self, _attempt: &str, _receipt: &Receipt) -> Result<(), Problem> {
        Ok(())
    }
}

fn setup(shell: &Shell) {
    let mut script = format!(
        "create auth partition {PARTITION}\ncreate ltm pool {POOL} members add {{ {WEB1} {{ ratio 1 }} {WEB2} {{ ratio 1 }} }}\n"
    );
    for (user, role) in ROLES {
        // A random password that no one keeps: the local port needs none.
        let _ = writeln!(
            script,
            "create auth user {user} password {} partition-access add {{ {PARTITION} {{ role {role} }} }} shell tmsh",
            random()
        );
    }
    let (_, err) = tmsh(shell, &script);
    record("setup", json!({"stderr": err.trim()}));
}

/// A random text: each `RandomState` has random keys.
fn random() -> String {
    use std::hash::BuildHasher;
    let mut text = String::new();
    for i in 0..3 {
        let state = std::collections::hash_map::RandomState::new();
        let _ = write!(text, "{:016x}", state.hash_one(i));
    }
    text
}

fn teardown(shell: &Shell) {
    let mut script = String::new();
    for (user, _) in ROLES {
        let _ = writeln!(script, "tmsh -q delete auth user {user} 2>&1");
    }
    let _ = write!(
        script,
        "tmsh -q -c 'cd /{PARTITION}; delete ltm pool all; delete ltm node all' 2>&1\n\
         for group in $(tmsh -q -c 'cd /{PARTITION}; list ltm data-group internal' 2>/dev/null | awk '/^ltm data-group internal/{{print $4}}'); do\n\
         tmsh -q delete ltm data-group internal /{PARTITION}/$group 2>&1\n\
         done\n\
         tmsh -q delete auth partition {PARTITION} 2>&1\n"
    );
    let (err, _, _) = shell.run(&script).expect("shell");
    let (left, _, _) = shell
        .run(&format!(
            "tmsh -q list auth partition {PARTITION} 2>&1; tmsh -q list auth user one-line 2>&1 | grep -c _12a || true\n"
        ))
        .expect("shell");
    record(
        "teardown",
        json!({"stderr": err.trim(), "left": left.trim()}),
    );
}

/// What the device shows: the members and the fences in the partition.
fn device_state(shell: &Shell) -> serde_json::Value {
    let (members, _, _) = shell
        .run(&format!(
            "curl -s -u admin: http://localhost:8100/mgmt/tm/ltm/pool/{}/members | python3 -c 'import json,sys; print(\" \".join(m[\"name\"]+\"=\"+str(m[\"ratio\"])+\"/\"+m[\"session\"] for m in json.load(sys.stdin)[\"items\"]))'\n",
            POOL.replace('/', "~")
        ))
        .expect("shell");
    let (groups, _) = tmsh(
        shell,
        &format!("cd /{PARTITION}\nlist ltm data-group internal"),
    );
    let compact = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    json!({"members": compact(&members), "groups": compact(&groups)})
}

fn device_of(adaptor: &Adaptor, name: &str) -> Device {
    adaptor.device(name).expect("device")
}

/// One transaction of a role: qualify, then commit. Records the guarantee
/// and the fence of the unit, or the problem.
fn write(call: &Call, device: &Device, shell: &Shell, step: &str, edits: &[(&str, &str, Value)]) {
    let mut tx = device.transaction(Some(&format!("{step}-{}", std::process::id())));
    let key = pool(POOL);
    for (member, field, value) in edits {
        tx.set(&key, &["members", member, field], value.clone());
    }
    let loaded = tx.load(call);
    let qualified = tx.qualify(call);
    let unit = qualified
        .as_ref()
        .ok()
        .and_then(|p| p.units_for_execution().first().cloned());
    let committed = qualified.is_ok().then(|| tx.commit(call));
    record(
        step,
        json!({
            "load": loaded.err().map(|e| error_json(&e)),
            "qualify": qualified.as_ref().err().map(error_json),
            "guarantee": unit.as_ref().map(|u| u.guarantee.as_str()),
            "fence": unit.as_ref().map(|u| u.fence.clone()),
            "committed": committed.as_ref().map(|c| c.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok()),
            "error": committed.as_ref().and_then(|c| c.as_ref().err().map(error_json)),
            "device": device_state(shell),
        }),
    );
}

fn qualified_unit(call: &Call, device: &Device, member: &str, value: &str) -> Option<Unit> {
    let mut tx = device.transaction(None);
    tx.set(
        &pool(POOL),
        &["members", member, "session"],
        Value::Text(value.into()),
    );
    tx.load(call).ok()?;
    tx.qualify(call)
        .ok()?
        .units_for_execution()
        .first()
        .cloned()
}

fn outcome(o: &Outcome) -> serde_json::Value {
    match o {
        Outcome::Committed { attempt, .. } => json!({"committed": attempt}),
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

/// Two writers of the role from one baseline at once, then a lost reply of
/// a third that resolves by its fence.
fn race(call: &Call, device: &Device, exchange: &Arc<CurlExchange>, shell: &Shell, role: &str) {
    let codec = RestCodec::new(exchange.clone());
    let a = qualified_unit(call, device, WEB1, "user-disabled");
    let b = qualified_unit(call, device, WEB2, "user-disabled");
    let (Some(a), Some(b)) = (a, b) else {
        record(&format!("{role}-race"), json!({"error": "no unit"}));
        return;
    };
    let first = codec.submit(
        call,
        &a,
        &format!("{role}-a"),
        &format!("{role}-a.1"),
        &NoRecord,
    );
    let second = codec.submit(
        call,
        &b,
        &format!("{role}-b"),
        &format!("{role}-b.1"),
        &NoRecord,
    );
    record(
        &format!("{role}-race"),
        json!({"guarantee": a.guarantee.as_str(), "fences": [a.fence, b.fence],
               "a": outcome(&first), "b": outcome(&second), "device": device_state(shell)}),
    );
    let _ = codec.release(call, &a);
    let _ = codec.release(call, &b);
    // A lost reply after the device committed.
    let Some(c) = qualified_unit(call, device, WEB1, "user-enabled") else {
        return;
    };
    exchange.fault("PATCH", "/mgmt/tm/transaction/", Drop::AfterApply);
    let run = format!("{role}-c");
    let attempt = format!("{run}.1");
    let journal = Journal::default();
    let submitted = codec.submit(call, &c, &run, &attempt, &journal);
    let commits = exchange.sent("PATCH", "/mgmt/tm/transaction/");
    let resolved = matches!(submitted, Outcome::InDoubt { .. })
        .then(|| codec.resolve(call, &c, &run, &attempt, journal.last(&attempt).as_ref()));
    record(
        &format!("{role}-lost-reply"),
        json!({"guarantee": c.guarantee.as_str(), "fence": c.fence, "submit": outcome(&submitted),
               "resolve": resolved.as_ref().map(outcome),
               "commits_sent_by_resolve": exchange.sent("PATCH", "/mgmt/tm/transaction/") - commits,
               "device": device_state(shell)}),
    );
    let _ = codec.release(call, &c);
    // Both members enabled again for the next role.
    let (_, err) = tmsh(
        shell,
        &format!(
            "modify ltm pool {POOL} members modify {{ {WEB1} {{ session user-enabled }} {WEB2} {{ session user-enabled }} }}"
        ),
    );
    if !err.trim().is_empty() {
        record(&format!("{role}-reset"), json!({"stderr": err.trim()}));
    }
}

fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let call = Call::new();
    record("config-before", json!(digest(&shell)));
    teardown(&shell);
    setup(&shell);

    let exchanges: Vec<(&str, Arc<CurlExchange>)> = ROLES
        .iter()
        .map(|(user, role)| (*role, Arc::new(CurlExchange::as_user(shell.clone(), user))))
        .collect();
    let adaptor = Adaptor::open(
        exchanges
            .iter()
            .zip(ROLES)
            .map(|((role, exchange), (user, _))| {
                (*role, Profile::rest_shared(exchange.clone()).account(user))
            }),
        Providers::journal(&journal).expect("journal"),
    )
    .expect("adaptor");
    let disable = |member: &'static str| (member, "session", Value::Text("user-disabled".into()));
    let enable = |member: &'static str| (member, "session", Value::Text("user-enabled".into()));
    let ratio = |member: &'static str, n: i64| (member, "ratio", Value::Integer(n));

    // Manager: a data group for each fence.
    let manager = device_of(&adaptor, "manager");
    write(&call, &manager, &shell, "manager-ratio", &[ratio(WEB1, 3)]);
    race(&call, &manager, &exchanges[0].1, &shell, "manager");

    // Application editor: the ratio is not in its role; the session needs
    // the data group of the provider, then fences with a record in it.
    let editor = device_of(&adaptor, "application-editor");
    write(&call, &editor, &shell, "editor-ratio", &[ratio(WEB1, 4)]);
    write(
        &call,
        &editor,
        &shell,
        "editor-disable-without-group",
        &[disable(WEB1)],
    );
    let (_, err) = tmsh(
        &shell,
        &format!("create ltm data-group internal /{PARTITION}/{FENCE_GROUP} type string"),
    );
    record("provider-makes-group", json!({"stderr": err.trim()}));
    write(&call, &editor, &shell, "editor-disable", &[disable(WEB1)]);
    write(&call, &editor, &shell, "editor-enable", &[enable(WEB1)]);
    race(&call, &editor, &exchanges[1].1, &shell, "editor");

    // Operator: no fence; the session of a member only.
    let operator = device_of(&adaptor, "operator");
    write(
        &call,
        &operator,
        &shell,
        "operator-ratio",
        &[ratio(WEB1, 5)],
    );
    write(
        &call,
        &operator,
        &shell,
        "operator-disable",
        &[disable(WEB2)],
    );
    write(&call, &operator, &shell, "operator-enable", &[enable(WEB2)]);
    race(&call, &operator, &exchanges[2].1, &shell, "operator");

    teardown(&shell);
    record("config-after", json!(digest(&shell)));
}

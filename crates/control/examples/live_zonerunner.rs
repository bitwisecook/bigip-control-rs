// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! `ZoneRunner` through the tmsh driver, against a live lab device with the
//! DNS module provisioned (layers.md "`ZoneRunner` through the tmsh driver").
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device and runs
//! a script from its input, such as `ssh lab bash -s`. The account is an
//! administrator. The example adds a view `bigipzr` with a zone, and deletes
//! them at the end. It sets one option, and sets it back. It never saves the
//! configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_zonerunner -- JOURNAL_DIR
//! ```
//!
//! 1. A load of the options, the views, the zones and the record sets.
//! 2. A new view and zone, and an option, in one edit of the file. The
//!    connection drops after the file replaces the old one: the run is in
//!    doubt, and its outcome resolves by the file and the daemon.
//! 3. Two new record sets in one dynamic update. The connection drops after
//!    the update: the outcome resolves by a read of each set.
//! 4. A change of a set through a shell carrier, not through tmsh.
//! 5. A set that changes after the preview: the prerequisite of the update
//!    fails, and the name server changes nothing.
//! 6. A file that changes during the edit: the digest does not agree, and
//!    the file stays.
//! 7. The delete of the view, its zone and its records, and the option set
//!    back.
//!
//! Each line of the output is one JSON record of a step.

mod support;

use std::sync::{Arc, Mutex};

use bigip_control::blocking::{Adaptor, CommitOutcome, Device, Driver, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, ObjectRef, Problem, Value};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};
use serde_json::json;
use support::{Shell, ShellTmsh, digest, error_json, record};

const VIEW: &str = "bigipzr";
const ZONE: &str = "zr-test.example.";

fn view() -> ObjectRef {
    ObjectRef::new("zonerunner/view", &format!("/Common/{VIEW}"))
}

fn zone() -> ObjectRef {
    ObjectRef::new("zonerunner/zone", &format!("/Common/{VIEW}/{ZONE}"))
}

fn set(owner: &str, kind: &str) -> ObjectRef {
    ObjectRef::new(
        "zonerunner/record",
        &format!("/Common/{VIEW}/{ZONE}/{owner}.{ZONE}/{kind}"),
    )
}

fn options() -> ObjectRef {
    ObjectRef::new("zonerunner/options", "/Common/options")
}

/// A carrier that runs a script on the device before a command that
/// contains a word, or drops the reply of that command after it ran.
struct Faults {
    inner: Arc<ShellTmsh>,
    shell: Shell,
    before: Mutex<Option<(&'static str, String)>>,
    drop_after: Mutex<Option<&'static str>>,
}

/// The script of a `run util bash` command, which goes as base64.
fn plain(command: &str) -> String {
    use base64::Engine as _;
    command
        .split_once("echo ")
        .and_then(|(_, rest)| rest.split_once(' '))
        .and_then(|(encoded, _)| {
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .ok()
        })
        .map_or_else(
            || command.to_owned(),
            |bytes| String::from_utf8_lossy(&bytes).into_owned(),
        )
}

impl TmshCarrier for Faults {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = plain(&request.command.clone().unwrap_or_default());
        let before = {
            let mut before = self.before.lock().expect("lock");
            match before.as_ref() {
                Some((word, _)) if command.contains(word) => before.take().map(|(_, s)| s),
                _ => None,
            }
        };
        if let Some(script) = before {
            let _ = self.shell.run(&script);
        }
        let reply = self.inner.run(call, request)?;
        if reply.exit != Some(0) || !reply.stderr.trim().is_empty() {
            eprintln!(
                "refused: {} | exit {:?} | stderr {} | stdout {}",
                command.chars().take(160).collect::<String>(),
                reply.exit,
                reply.stderr.trim(),
                reply
                    .stdout
                    .chars()
                    .rev()
                    .take(300)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            );
        }
        let mut drop_after = self.drop_after.lock().expect("lock");
        if drop_after.is_some_and(|word| command.contains(word)) {
            *drop_after = None;
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "the connection dropped after the command ran",
            )
            .delivered(bigip_control::Delivery::MaybeDelivered));
        }
        Ok(reply)
    }
}

/// The views and zones of the file, and the state of the daemon.
fn state(shell: &Shell) -> serde_json::Value {
    let (out, _, _) = shell
        .run(
            "named-checkconf -p -t /var/named /config/named.conf | grep -E '^(view|acl)|^\tzone' ; bigstart status zrd | awk '{print $1, $2}'\n",
        )
        .expect("shell");
    json!(out.lines().map(str::trim).collect::<Vec<_>>())
}

/// A shell expression for the address of the test view.
const ADDRESS: &str = "$(grep -A2 'view \"bigipzr\"' /var/named/config/named.conf | grep -o 'zrd-acl-[0-9-]*' | head -1 | xargs -I{} grep -A1 'acl \"{}\"' /var/named/config/named.conf | grep -o '127\\.10\\.0\\.[0-9]*')";

/// The records of the test zone, from the address of the test view.
fn records(shell: &Shell) -> serde_json::Value {
    let (out, _, _) = shell
        .run(&format!(
            "dig +noall +answer -b {ADDRESS} @127.0.0.1 {ZONE} axfr | grep -v SOA | awk '{{print $1, $2, $4, $5}}'\n"
        ))
        .expect("shell");
    json!(out.lines().collect::<Vec<_>>())
}

fn outcome_json(outcome: &Result<CommitOutcome, bigip_control::Error>) -> serde_json::Value {
    json!({"committed": outcome.as_ref().map(CommitOutcome::is_committed).ok(),
           "error": outcome.as_ref().err().map(error_json)})
}

/// Commits, and resolves a run that is in doubt through a second adaptor
/// on the same journal.
fn commit(
    call: &Call,
    tx: &mut bigip_control::blocking::Transaction,
    reopen: &dyn Fn() -> Adaptor,
) -> serde_json::Value {
    let preview = tx.load(call).map(|()| tx.preview());
    let first = tx.commit(call);
    let mut out = json!({
        "routes": preview.as_ref().map(|p| p.units.iter().map(|u| u.route.clone()).collect::<Vec<_>>()).ok(),
        "groups": preview.as_ref().map(|p| p.to_json()["groups"].clone()).ok(),
        "first": outcome_json(&first),
    });
    if let Some(run) = first
        .as_ref()
        .err()
        .and_then(bigip_control::Error::run)
        .map(|r| r.0.clone())
    {
        let resolved = reopen().run(&run).and_then(|r| r.outcome(call));
        out["resolved"] = outcome_json(&resolved);
    }
    out
}

/// 1 and 2. A load, and an edit of the file.
fn steps(
    call: &Call,
    device: &Device,
    faults: &Faults,
    shell: &Shell,
    reopen: &dyn Fn() -> Adaptor,
) {
    let stamp = std::process::id();
    // 1. A load.
    match device.load(call, &[options(), ObjectRef::new("zonerunner/view", "/Common/external")]) {
        Ok(view) => record(
            "load",
            json!(view
                .observations()
                .values()
                .map(|o| json!({"key": o.key.to_string(),
                                "fields": o.fields.iter()
                                    .filter_map(|(k, v)| v.value().map(|v| json!([&**k, v.to_string()])))
                                    .collect::<Vec<_>>()}))
                .collect::<Vec<_>>()),
        ),
        Err(error) => record("load", json!({"error": error_json(&error)})),
    }

    // 2. A view, a zone and an option, with a drop at the replacement.
    *faults.drop_after.lock().expect("lock") = Some("] && mv ");
    let mut tx = device.transaction(Some(&format!("zr-config-{stamp:x}")));
    tx.add(
        &view(),
        [(
            "match-clients".to_owned(),
            Value::Text("10.99.0.0/16".into()),
        )],
    );
    tx.add(
        &zone(),
        [
            (
                "soa".to_owned(),
                Value::Text(
                    "ns1.example.net. hostmaster.example.net. 3600 600 86400 300"
                        .to_owned()
                        .into(),
                ),
            ),
            (
                "name-servers".to_owned(),
                Value::Text("ns1.example.net.".into()),
            ),
        ],
    );
    tx.set(&options(), &["max-journal-size"], Value::Text("2M".into()));
    let result = commit(call, &mut tx, reopen);
    record(
        "config-dropped",
        json!({"commit": result, "state": state(shell)}),
    );
}

/// 3 and 4. Record changes.
fn record_steps(
    call: &Call,
    device: &Device,
    faults: &Faults,
    shell: &Shell,
    reopen: &dyn Fn() -> Adaptor,
) {
    let stamp = std::process::id();
    // 3. Two record sets, with a drop after the update.
    *faults.drop_after.lock().expect("lock") = Some("nsupdate");
    let mut tx = device.transaction(Some(&format!("zr-records-{stamp:x}")));
    tx.add(
        &set("www", "A"),
        [
            ("ttl".to_owned(), Value::Integer(300)),
            ("data".to_owned(), Value::Text("192.0.2.80".into())),
        ],
    );
    tx.add(
        &set("mail", "A"),
        [
            ("ttl".to_owned(), Value::Integer(60)),
            ("data".to_owned(), Value::Text("192.0.2.25".into())),
        ],
    );
    let result = commit(call, &mut tx, reopen);
    record(
        "records-dropped",
        json!({"commit": result, "records": records(shell)}),
    );

    // 4. A change through a shell carrier.
    let through_shell = Adaptor::open(
        [(
            "lab",
            Driver::from(TmshDriver::new(Connection::tmsh(ShellTmsh::new(
                shell.clone(),
            ))))
            .with_shell(Connection::shell(shell.clone())),
        )],
        Providers::in_memory(),
    )
    .expect("adaptor");
    let other = through_shell.device("lab").expect("device");
    let mut tx = other.transaction(Some(&format!("zr-shell-{stamp:x}")));
    tx.set(
        &set("www", "A"),
        &["data"],
        Value::Text("192.0.2.80\n192.0.2.81".into()),
    );
    let result = commit(call, &mut tx, reopen);
    record(
        "records-shell",
        json!({"commit": result, "records": records(shell)}),
    );
}

/// 5 and 6. Changes that the fences stop.
fn fence_steps(
    call: &Call,
    device: &Device,
    faults: &Faults,
    shell: &Shell,
    reopen: &dyn Fn() -> Adaptor,
) {
    let stamp = std::process::id();
    // 5. A set that changes after the preview.
    *faults.before.lock().expect("lock") = Some((
        "nsupdate",
        format!(
            "printf 'server 127.0.0.1\\nlocal %s\\nzone {ZONE}\\nupdate add mail.{ZONE} 60 IN A 192.0.2.26\\nsend\\n' {ADDRESS} | nsupdate\n"
        ),
    ));
    let mut tx = device.transaction(Some(&format!("zr-stale-{stamp:x}")));
    tx.set(
        &set("mail", "A"),
        &["data"],
        Value::Text("192.0.2.99".into()),
    );
    let result = commit(call, &mut tx, reopen);
    record(
        "records-stale",
        json!({"commit": result, "records": records(shell)}),
    );

    // 6. A file that changes during the edit.
    *faults.before.lock().expect("lock") = Some((
        "] && mv ",
        "echo '# another writer' >> /var/named/config/named.conf\n".into(),
    ));
    let mut tx = device.transaction(Some(&format!("zr-file-{stamp:x}")));
    tx.set(
        &view(),
        &["match-clients"],
        Value::Text("10.98.0.0/16".into()),
    );
    let result = commit(call, &mut tx, reopen);
    record(
        "config-stale",
        json!({"commit": result, "state": state(shell)}),
    );
}

fn teardown(call: &Call, device: &Device, reopen: &dyn Fn() -> Adaptor, label: &str) {
    let mut tx = device.transaction(Some(&format!("zr-{label}-{:x}", std::process::id())));
    // The zone and its record sets go with the view.
    tx.delete(&view());
    tx.set(&options(), &["max-journal-size"], Value::Text("1M".into()));
    let result = commit(call, &mut tx, reopen);
    record(label, result);
}

fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let call = Call::new();
    let carrier = Arc::new(ShellTmsh::new(shell.clone()));
    let faults = Arc::new(Faults {
        inner: carrier,
        shell: shell.clone(),
        before: Mutex::new(None),
        drop_after: Mutex::new(None),
    });
    let open = {
        let faults = faults.clone();
        let journal = journal.clone();
        move || {
            Adaptor::open(
                [("lab", TmshDriver::new(Connection::tmsh(faults.clone())))],
                Providers::journal(&journal).expect("journal"),
            )
            .expect("adaptor")
        }
    };
    record("config-before", json!(digest(&shell)));
    record("zonerunner-before", state(&shell));
    let adaptor = open();
    let device = adaptor.device("lab").expect("device");
    // A view of an earlier run goes first.
    teardown(&call, &device, &open, "teardown-before");
    steps(&call, &device, &faults, &shell, &open);
    record_steps(&call, &device, &faults, &shell, &open);
    fence_steps(&call, &device, &faults, &shell, &open);
    teardown(&call, &device, &open, "teardown");
    record("zonerunner-after", state(&shell));
    record("config-after", json!(digest(&shell)));
}

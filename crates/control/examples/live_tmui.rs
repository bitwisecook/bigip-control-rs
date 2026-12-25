// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmui driver against a live lab device with PEM provisioned
//! (layers.md "The tmui driver"): the metadata formats of service chains,
//! which only the Configuration utility writes.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device and runs
//! a script from its input, such as `ssh lab bash -s`. `BIGIP_GUI` is the
//! HTTPS authority of the Configuration utility, such as `localhost:8443`
//! through a tunnel. The example makes a temporary administrator with a
//! random password for the GUI, and deletes it at the end. REST goes through
//! `curl` on the device. It adds the format `/Common/bigip_gui_fmt`, and
//! deletes it at the end.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' BIGIP_GUI=localhost:8443 \
//!     cargo run -p bigip-control --example live_gui -- JOURNAL_DIR
//! ```
//!
//! 1. A load of every format.
//! 2. A new format: one create form, and a readback.
//! 3. A new description, with a drop of the connection after the device got
//!    the save: the run is in doubt. A new adaptor on the same journal reads
//!    back, finds the save, and sends nothing again.
//! 4. A drop before the save reaches the device: the readback shows no
//!    change, so the run stays in doubt until the request limit of the
//!    device has passed. Then the readback proves the attempt dead, and the
//!    run sends a new attempt.
//! 5. A change by another client after the preview: the form does not go.
//! 6. The delete.
//!
//! Each line of the output is one JSON record of a step.

#![expect(
    clippy::disallowed_methods,
    reason = "this program runs on a host with a clock and threads"
)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use bigip_control::blocking::{Adaptor, CommitOutcome, Device, Driver, Providers};
use bigip_control::credential::{CredentialProvider, Password};
use bigip_control::driver::rest::RestDriver;
use bigip_control::transport::Connection;
use bigip_control::transport::https::{Https, Options};
use bigip_control::{Call, Class, Delivery, ObjectRef, Problem, Value};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::json;
use support::{CurlExchange, Shell, digest, error_json, random_text, record};

const KIND: &str = "pem/sfc/metadata-format";
const NAME: &str = "/Common/bigip_gui_fmt";
const USER: &str = "bigip_gui_live";

fn format_key() -> ObjectRef {
    ObjectRef::new(KIND, NAME)
}

/// Where the next save breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drop {
    /// The device gets the save; the reply is lost.
    AfterApply,
    /// The connection breaks before the save reaches the device; the client
    /// cannot tell, so it is in doubt too.
    BeforeApply,
}

/// The HTTPS exchange of the GUI, which counts the saves that reach the
/// device and breaks the next one.
struct Faults {
    inner: Https,
    next: Mutex<Option<Drop>>,
    posts: AtomicUsize,
}

impl HttpExchange for Faults {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let post =
            request.method == "POST" && request.path.starts_with(bigip_control::driver::tmui::FORM);
        if !post {
            return self.inner.exchange(call, request);
        }
        let lost = || {
            Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "the connection dropped during the save",
            )
            .delivered(Delivery::MaybeDelivered)
        };
        match self.next.lock().expect("lock").take() {
            Some(Drop::BeforeApply) => Err(lost()),
            Some(Drop::AfterApply) => {
                self.posts.fetch_add(1, Ordering::SeqCst);
                let _ = self.inner.exchange(call, request);
                Err(lost())
            }
            None => {
                self.posts.fetch_add(1, Ordering::SeqCst);
                self.inner.exchange(call, request)
            }
        }
    }
}

fn outcome_json(outcome: &Result<CommitOutcome, bigip_control::Error>) -> serde_json::Value {
    json!({"committed": outcome.as_ref().map(CommitOutcome::is_committed).ok(),
           "error": outcome.as_ref().err().map(error_json)})
}

/// The format as the device has it, and the time of the saved
/// configuration.
fn state(shell: &Shell) -> serde_json::Value {
    let (out, _, _) = shell
        .run("stat -c %Y /config/bigip.conf; grep -l bigip_gui_fmt /config/*.conf /config/partitions/*/*.conf 2>/dev/null | head -3\n")
        .expect("shell");
    json!(out.lines().collect::<Vec<_>>())
}

fn load(call: &Call, device: &Device) -> serde_json::Value {
    match device.load(call, &[format_key()]) {
        Ok(view) => json!(view
            .observations()
            .values()
            .map(|o| json!({"key": o.key.to_string(),
                            "presence": format!("{:?}", o.presence),
                            "fields": o.fields.iter()
                                .filter_map(|(k, v)| v.value().map(|v| json!([&**k, v.to_string()])))
                                .collect::<Vec<_>>()}))
            .collect::<Vec<_>>()),
        Err(error) => json!({"error": error_json(&error)}),
    }
}

/// Commits, and resolves a run that is in doubt through a second adaptor
/// on the same journal. It gives the saves that reached the device during
/// the resolution.
fn commit(
    call: &Call,
    tx: &mut bigip_control::blocking::Transaction,
    faults: &Faults,
    reopen: &dyn Fn() -> Adaptor,
) -> serde_json::Value {
    let preview = tx.load(call).map(|()| tx.preview());
    let before = faults.posts.load(Ordering::SeqCst);
    let first = tx.commit(call);
    let sent = faults.posts.load(Ordering::SeqCst) - before;
    let mut out = json!({
        "routes": preview.as_ref().map(|p| p.units.iter().map(|u| u.route.clone()).collect::<Vec<_>>()).ok(),
        "first": outcome_json(&first),
        "saves-sent": sent,
    });
    if let Some(run) = first
        .as_ref()
        .err()
        .and_then(bigip_control::Error::run)
        .map(|r| r.0.clone())
    {
        let before = faults.posts.load(Ordering::SeqCst);
        let resolved = reopen().run(&run).and_then(|r| r.outcome(call));
        out["resolved"] = outcome_json(&resolved);
        // A save that has not taken effect stays in doubt until the request
        // limit of the device has passed.
        let pending = resolved
            .as_ref()
            .err()
            .is_some_and(|e| e.problem().code == "bigip.tmui.pending");
        if pending {
            std::thread::sleep(std::time::Duration::from_secs(305));
            let again = reopen().run(&run).and_then(|r| r.outcome(call));
            out["resolved-after-limit"] = outcome_json(&again);
        }
        out["saves-sent-by-resolution"] = json!(faults.posts.load(Ordering::SeqCst) - before);
    }
    out
}

fn steps(
    call: &Call,
    device: &Device,
    faults: &Faults,
    shell: &Shell,
    reopen: &dyn Fn() -> Adaptor,
) {
    let stamp = std::process::id();
    // 1. A load of every format.
    record("load", load(call, device));

    // 2. A new format.
    let mut tx = device.transaction(Some(&format!("tmui-create-{stamp:x}")));
    tx.add(
        &format_key(),
        [
            ("description".to_owned(), Value::Text("lab format".into())),
            (
                "definition".to_owned(),
                Value::Text("set a 1\nset b 2".into()),
            ),
        ],
    );
    let result = commit(call, &mut tx, faults, reopen);
    record(
        "create",
        json!({"commit": result, "read": load(call, device), "config": state(shell)}),
    );

    // 3. A drop after the device got the save.
    *faults.next.lock().expect("lock") = Some(Drop::AfterApply);
    let mut tx = device.transaction(Some(&format!("tmui-dropped-{stamp:x}")));
    tx.set(
        &format_key(),
        &["description"],
        Value::Text("after a drop".into()),
    );
    let result = commit(call, &mut tx, faults, reopen);
    record(
        "dropped-after-save",
        json!({"commit": result, "read": load(call, device)}),
    );

    // 4. A drop before the save reached the device.
    *faults.next.lock().expect("lock") = Some(Drop::BeforeApply);
    let mut tx = device.transaction(Some(&format!("tmui-lost-{stamp:x}")));
    tx.set(
        &format_key(),
        &["description"],
        Value::Text("never saved".into()),
    );
    let result = commit(call, &mut tx, faults, reopen);
    record(
        "dropped-before-save",
        json!({"commit": result, "read": load(call, device)}),
    );
}

/// 5. A change by another client after the preview.
fn stale(
    call: &Call,
    device: &Device,
    other: &Device,
    faults: &Faults,
    reopen: &dyn Fn() -> Adaptor,
) {
    let stamp = std::process::id();
    let mut tx = device.transaction(Some(&format!("tmui-stale-{stamp:x}")));
    tx.set(
        &format_key(),
        &["description"],
        Value::Text("from the preview".into()),
    );
    let preview = tx.load(call).map(|()| tx.preview());
    let mut other_tx = other.transaction(Some(&format!("tmui-other-{stamp:x}")));
    other_tx.set(
        &format_key(),
        &["description"],
        Value::Text("another client".into()),
    );
    let other_result = other_tx.commit(call);
    let before = faults.posts.load(Ordering::SeqCst);
    let first = tx.commit(call);
    record(
        "stale",
        json!({"previewed": preview.is_ok(),
               "other": outcome_json(&other_result),
               "commit": outcome_json(&first),
               "saves-sent": faults.posts.load(Ordering::SeqCst) - before,
               "read": load(call, device)}),
    );
    let _ = reopen;
}

fn teardown(
    call: &Call,
    device: &Device,
    faults: &Faults,
    reopen: &dyn Fn() -> Adaptor,
    label: &str,
) {
    let mut tx = device.transaction(Some(&format!("tmui-{label}-{:x}", std::process::id())));
    tx.delete(&format_key());
    let result = commit(call, &mut tx, faults, reopen);
    record(label, json!({"commit": result, "read": load(call, device)}));
}

fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let authority = std::env::var("BIGIP_GUI").expect("BIGIP_GUI");
    let call = Call::new();
    // A temporary administrator for the GUI, with a password that is not
    // expired: a password that root sets is expired until it changes.
    let password = random_text();
    let (_, err, _) = shell
        .run(&format!(
            "tmsh create auth user {USER} password '{password}' partition-access replace-all-with {{ all-partitions {{ role admin }} }} shell none && chage -d $(date +%F) {USER}\n"
        ))
        .expect("shell");
    record(
        "user",
        json!({"made": err.trim().is_empty(), "error": err.trim()}),
    );
    let options = Options {
        verify_tls: false,
        ..Options::default()
    };
    let faults = Arc::new(Faults {
        inner: Https::new(&authority, &options).expect("the authority"),
        next: Mutex::new(None),
        posts: AtomicUsize::new(0),
    });
    // The tmui driver asks for the password at each login.
    let credentials: Arc<dyn CredentialProvider> = {
        let password = password.clone();
        Arc::new(move |_: &Call, _: &str, _: &str| Ok(Password::new(password.clone())))
    };
    let drivers = |faults: Arc<Faults>| {
        let tmui = Connection::exchange(faults)
            .with_account(USER)
            .with_authority(&authority)
            .expect("the authority");
        Driver::from(RestDriver::new(Connection::exchange(CurlExchange::new(
            shell.clone(),
        ))))
        .with_tmui(tmui)
    };
    let open = {
        let journal = journal.clone();
        let faults = faults.clone();
        let credentials = credentials.clone();
        move || {
            Adaptor::open(
                [("lab", drivers(faults.clone()))],
                Providers::journal(&journal)
                    .expect("journal")
                    .credentials(credentials.clone()),
            )
            .expect("adaptor")
        }
    };
    record(
        "config-before",
        json!({"digest": digest(&shell), "state": state(&shell)}),
    );
    let adaptor = open();
    let device = adaptor.device("lab").expect("device");
    // A second client, with its own session of the GUI.
    let other_faults = Arc::new(Faults {
        inner: Https::new(&authority, &options).expect("the authority"),
        next: Mutex::new(None),
        posts: AtomicUsize::new(0),
    });
    let other_adaptor = Adaptor::open(
        [("lab", drivers(other_faults))],
        Providers::journal(&journal)
            .expect("journal")
            .credentials(credentials),
    )
    .expect("adaptor");
    let other = other_adaptor.device("lab").expect("device");
    teardown(&call, &device, &faults, &open, "teardown-before");
    steps(&call, &device, &faults, &shell, &open);
    stale(&call, &device, &other, &faults, &open);
    teardown(&call, &device, &faults, &open, "teardown");
    let (_, err, _) = shell
        .run(&format!("tmsh delete auth user {USER}\n"))
        .expect("shell");
    record("user-deleted", json!({"error": err.trim()}));
    record(
        "config-after",
        json!({"digest": digest(&shell), "state": state(&shell)}),
    );
}

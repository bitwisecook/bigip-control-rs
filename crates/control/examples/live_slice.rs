// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The vertical slice against a live lab device.
//!
//! `BIGIP_SHELL` is the command that opens a root shell on the device and runs
//! a script from its input, such as `ssh lab bash -s`. iControl REST goes to
//! the device itself through `curl` to the local port, and tmsh runs there.
//! The example makes a test partition, runs each guarantee of the slice, and
//! deletes the partition. It never saves the configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_slice -- JOURNAL_DIR
//! ```
//!
//! Each line of the output is one JSON record of a step.

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bigip_adaptor::port::{Outcome, Receipt, Recorder};
use bigip_adaptor::rest::{ROUTE, RestCodec};
use bigip_control::blocking::{Adaptor, Profile, Providers};
use bigip_control::transport::{
    HttpExchange, HttpReply, HttpRequest, TmshCarrier, TmshReply, TmshRequest,
};
use bigip_control::{Call, Class, Delivery, Error, Problem, pool};
use serde_json::json;

const PARTITION: &str = "bigip_slice_test";
const POOL: &str = "/bigip_slice_test/checkout";
const WEB1: &str = "/bigip_slice_test/192.0.2.10:8443";
const WEB2: &str = "/bigip_slice_test/192.0.2.11:8443";

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Runs a script in a root shell on the device.
#[derive(Clone)]
struct Shell(Vec<String>);

impl Shell {
    fn from_env() -> Self {
        let line =
            std::env::var("BIGIP_SHELL").expect("BIGIP_SHELL opens a root shell on the device");
        Self(line.split_whitespace().map(str::to_owned).collect())
    }

    fn run(&self, script: &str) -> std::io::Result<(String, String, i32)> {
        let mut child = Command::new(&self.0[0])
            .args(&self.0[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(script.as_bytes())?;
        let out = child.wait_with_output()?;
        Ok((
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.code().unwrap_or(-1),
        ))
    }
}

/// iControl REST through `curl` on the device, to the local port.
struct CurlExchange {
    shell: Shell,
    /// Loses the reply of the next commit of a REST transaction, after the
    /// device applied it.
    lose_next_commit: AtomicBool,
    log: Mutex<Vec<(String, String, u16)>>,
}

impl HttpExchange for CurlExchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        use base64::Engine as _;
        let mut script = String::from("set -e\nB=$(mktemp)\n");
        let _ = writeln!(
            script,
            "printf %s {} | base64 -d > \"$B\"",
            quote(&base64::engine::general_purpose::STANDARD.encode(&request.body))
        );
        let mut curl = format!("curl -s -u admin: -X {} ", quote(&request.method));
        for (name, value) in &request.headers {
            let _ = write!(curl, "-H {} ", quote(&format!("{name}: {value}")));
        }
        if !request.body.is_empty() {
            curl.push_str("--data-binary @\"$B\" ");
        }
        let _ = writeln!(
            curl,
            "-w '\\n%{{http_code}}' {}",
            quote(&format!("http://localhost:8100{}", request.path))
        );
        script.push_str(&curl);
        script.push_str("rm -f \"$B\"\n");
        let (stdout, stderr, code) = self.shell.run(&script).map_err(|e| {
            Problem::new(Class::Unavailable, "bigip.transport.shell", e.to_string())
                .delivered(Delivery::NotSent)
        })?;
        let (body, status) = stdout.rsplit_once('\n').unwrap_or(("", stdout.as_str()));
        let Ok(status) = status.trim().parse::<u16>() else {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.shell",
                format!("no status: exit {code}: {}", stderr.trim()),
            )
            .delivered(Delivery::MaybeDelivered));
        };
        self.log
            .lock()
            .unwrap()
            .push((request.method.clone(), request.path.clone(), status));
        let commit = request.method == "PATCH" && request.path.starts_with("/mgmt/tm/transaction/");
        if commit && self.lose_next_commit.swap(false, Ordering::SeqCst) {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "the reply was lost after the device applied the commit",
            )
            .delivered(Delivery::MaybeDelivered));
        }
        Ok(HttpReply {
            status,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.as_bytes().to_vec(),
        })
    }
}

/// tmsh on the device.
struct ShellTmsh(Shell);

impl TmshCarrier for ShellTmsh {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let script = match (&request.command, &request.input) {
            (Some(command), _) => format!("tmsh -q -c {}\n", quote(command)),
            (None, Some(input)) => format!("tmsh -q <<'EOF_TMSH'\n{input}\nEOF_TMSH\n"),
            (None, None) => {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.tmsh.empty",
                    "no command",
                ));
            }
        };
        let (stdout, stderr, exit) = self.0.run(&script).map_err(|e| {
            Problem::new(Class::Unavailable, "bigip.transport.shell", e.to_string())
        })?;
        Ok(TmshReply {
            stdout,
            stderr,
            exit: Some(exit),
        })
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "json! values are made at the call"
)]
fn record(step: &str, value: serde_json::Value) {
    println!("{}", json!({"step": step, "result": value}));
}

fn error_json(error: &Error) -> serde_json::Value {
    let p = error.problem();
    json!({"class": p.class.as_str(), "code": p.code, "message": p.message, "retryable": error.retryable(), "run": error.run().map(|r| r.0.clone())})
}

fn tmsh(shell: &Shell, script: &str) -> (String, String) {
    let (out, err, _) = shell
        .run(&format!("tmsh -q <<'EOF_TMSH'\n{script}\nEOF_TMSH\n"))
        .expect("shell");
    (out, err)
}

fn digest(shell: &Shell) -> String {
    let (out, _, _) = shell
        .run("sha256sum /config/bigip.conf; ls /config/partitions 2>/dev/null\n")
        .expect("shell");
    out
}

fn setup(shell: &Shell) {
    let (_, err) = tmsh(
        shell,
        &format!(
            "create auth partition {PARTITION}\ncreate ltm pool {POOL} members add {{ {WEB1} {{ ratio 2 }} {WEB2} {{ ratio 1 }} }}"
        ),
    );
    record("setup", json!({"stderr": err.trim()}));
}

fn teardown(shell: &Shell) {
    // tmsh has no `delete ltm data-group internal all`, so each fence data
    // group is deleted by its name.
    let (_, err, _) = shell
        .run(&format!(
            "tmsh -q -c 'cd /{PARTITION}; delete ltm pool all; delete ltm node all' 2>&1\n\
             for group in $(tmsh -q -c 'cd /{PARTITION}; list ltm data-group internal one-line' 2>/dev/null | awk '{{print $4}}'); do\n\
             tmsh -q delete ltm data-group internal /{PARTITION}/$group 2>&1\n\
             done\n\
             tmsh -q delete auth partition {PARTITION} 2>&1\n"
        ))
        .expect("shell");
    let (left, _, _) = shell
        .run(&format!("tmsh -q list auth partition {PARTITION} 2>&1; tmsh -q -c 'cd /; list ltm data-group internal recursive one-line' 2>&1 | grep -c bigip_fence_ || true\n"))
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

#[expect(clippy::too_many_lines, reason = "one live run, step by step")]
fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let exchange = Arc::new(CurlExchange {
        shell: shell.clone(),
        lose_next_commit: AtomicBool::new(false),
        log: Mutex::new(vec![]),
    });
    let call = Call::new();

    record("config-before", json!(digest(&shell)));
    teardown(&shell);
    setup(&shell);

    let open = || {
        Adaptor::open(
            [
                ("lab", Profile::Rest(exchange.clone())),
                (
                    "lab-tmsh",
                    Profile::Tmsh(Arc::new(ShellTmsh(shell.clone()))),
                ),
            ],
            Providers::journal(&journal).expect("journal"),
        )
        .expect("adaptor")
    };
    let adaptor = open();
    let device = adaptor.device("lab").expect("device");

    // 1. REST and tmsh give the same facts.
    let rest = device.load(&call, &[pool(POOL)]);
    let tmsh_view = adaptor
        .device("lab-tmsh")
        .expect("device")
        .load(&call, &[pool(POOL)]);
    match (&rest, &tmsh_view) {
        (Ok(a), Ok(b)) => record(
            "same-facts",
            json!({"equal": a.same_facts(b), "rest": format!("{a:?}"), "tmsh": format!("{b:?}")}),
        ),
        _ => record(
            "same-facts",
            json!({"rest": rest.as_ref().err().map(error_json), "tmsh": tmsh_view.as_ref().err().map(error_json)}),
        ),
    }

    // 2. The pure preview, then a writer that overlaps before qualification.
    let mut tx = device.transaction(Some("live-stale"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    let loaded = tx.load(&call).map_err(|e| error_json(&e));
    record(
        "preview",
        json!({"load": loaded.err(), "preview": tx.preview().to_json()}),
    );
    tmsh(
        &shell,
        &format!("modify ltm pool {POOL} members modify {{ {WEB2} {{ ratio 3 }} }}"),
    );
    record(
        "overlap-before-qualify",
        json!(tx.qualify(&call).err().map(|e| error_json(&e))),
    );

    // 3. A qualified edit commits once, in a fenced transaction, and keeps the
    //    other member.
    let mut tx = device.transaction(Some("live-commit"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(5);
    });
    let outcome = tx.commit(&call);
    let after = device
        .load(&call, &[pool(POOL)])
        .map_or_else(|_| String::new(), |v| format!("{v:?}"));
    record(
        "commit",
        json!({"committed": outcome.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": outcome.as_ref().err().map(error_json), "after": after}),
    );

    // 4. A revert is a new transaction with its own request ID.
    if let Ok(outcome) = &outcome {
        let reverted = outcome.revert(&call);
        record(
            "revert",
            json!({"committed": reverted.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": reverted.as_ref().err().map(error_json)}),
        );
    }

    // 5. A lost reply of the commit: in doubt, then resolved from the journal
    //    by another adaptor, and never sent again.
    exchange.lose_next_commit.store(true, Ordering::SeqCst);
    let mut tx = device.transaction(Some("live-lost-reply"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(7);
    });
    let doubt = tx.commit(&call);
    let commits_before = exchange
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|(m, p, _)| m == "PATCH" && p.starts_with("/mgmt/tm/transaction/"))
        .count();
    let run = doubt
        .as_ref()
        .err()
        .and_then(Error::run)
        .map(|r| r.0.clone());
    record(
        "lost-reply",
        json!({"error": doubt.as_ref().err().map(error_json)}),
    );
    if let Some(run) = run {
        let later = open();
        let resolved = later.run(&run).and_then(|r| r.outcome(&call));
        let commits_after = exchange
            .log
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _)| m == "PATCH" && p.starts_with("/mgmt/tm/transaction/"))
            .count();
        record(
            "resume",
            json!({"committed": resolved.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(), "error": resolved.as_ref().err().map(error_json),
                   "commits_sent_again": commits_after - commits_before}),
        );
    }

    // 6. Two attempts of different runs from the same baseline: the fence lets
    //    one commit, and the other loses the race.
    let mut tx = device.transaction(Some("live-race"));
    tx.edit(&pool(POOL), |p| {
        p.member(WEB1).set_ratio(9);
    });
    let _ = tx.load(&call);
    let preview = tx.preview();
    let codec = RestCodec::new(exchange.clone());
    let units = preview.units_for_execution();
    if let Some(unit) = units.first() {
        use bigip_adaptor::port::Transactions as _;
        let first = codec.submit(&call, unit, "race-a", "race-a.1", &NoRecord);
        let second = codec.submit(&call, unit, "race-b", "race-b.1", &NoRecord);
        let name = |o: &Outcome| match o {
            Outcome::Committed { .. } => "committed".to_owned(),
            Outcome::LostRace { winner } => format!("lost-race to {winner}"),
            other => format!("{other:?}"),
        };
        record(
            "race",
            json!({"route": ROUTE, "first": name(&first), "second": name(&second)}),
        );
        let _ = codec.release(&call, unit);
    }

    // 7. Clean up, and show that the saved configuration did not change.
    teardown(&shell);
    record("config-after", json!(digest(&shell)));
    let log: Vec<_> = exchange
        .log
        .lock()
        .unwrap()
        .iter()
        .map(|(m, p, s)| format!("{m} {p} {s}"))
        .collect();
    record("requests", json!(log));
}

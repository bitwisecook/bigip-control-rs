// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The carriers of the live examples: a root shell on the device, iControl
//! REST through `curl` to the local port, and tmsh. Each can lose the reply
//! of its next commit after the device applied it.

#![allow(dead_code, reason = "each example uses a part")]

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use bigip_control::transport::{
    HttpExchange, HttpReply, HttpRequest, ShellCarrier, ShellReply, ShellRequest, TmshCarrier,
    TmshReply, TmshRequest,
};
use bigip_control::{Call, Class, Delivery, Error, Problem};
use serde_json::json;

/// The native REST connection for an example.
pub fn rest_from_env() -> Result<
    bigip_control::driver::rest::Session<bigip_control::transport::https::Https>,
    Box<dyn std::error::Error>,
> {
    use bigip_control::{
        driver::rest::{Credentials, Session},
        transport::https::{CaCertificates, Https, Options},
    };
    use std::{env, path::PathBuf};

    let host = env::var("BIGIP_HOST")?;
    let port = env::var("BIGIP_REST_PORT").map_or(Ok(443), |value| value.parse::<u16>())?;
    let verify_tls =
        host != "127.0.0.1" || env::var("BIGIP_REST_TEST_INSECURE").as_deref() != Ok("1");
    let authority = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    // The certificate authority of your company or lab, if it is not a public one.
    let ca_file = env::var_os("BIGIP_CA_FILE").map(PathBuf::from);
    let exchange = Https::new(
        &authority,
        &Options {
            verify_tls,
            ca: CaCertificates::from_options(ca_file.as_deref(), None)?,
            response_limit: 256 * 1024 * 1024,
            ..Options::default()
        },
    )?;
    let credentials = Credentials::Basic {
        user: env::var("BIGIP_USERNAME")?,
        password: env::var("BIGIP_PASSWORD")?,
    };
    Ok(Session::new(exchange, credentials))
}

pub fn report_sample_error(error: &(dyn std::error::Error + 'static)) {
    eprintln!("{error}");
    if let Some(detail) = error
        .downcast_ref::<Problem>()
        .and_then(|problem| problem.native.text.as_deref())
    {
        eprintln!("{detail}");
    }
}

/// A random text for a password that no one keeps: each `RandomState` has
/// random keys.
pub fn random_text() -> String {
    use std::hash::BuildHasher;
    let mut text = String::new();
    for i in 0..3 {
        let state = std::collections::hash_map::RandomState::new();
        let _ = write!(text, "{:016x}", state.hash_one(i));
    }
    text
}

pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Runs a script in a root shell on the device.
#[derive(Clone)]
pub struct Shell(Vec<String>);

impl Shell {
    pub fn from_env() -> Self {
        Self::from_var("BIGIP_SHELL")
    }

    /// The shell that an environment variable names.
    pub fn from_var(name: &str) -> Self {
        let line = std::env::var(name)
            .unwrap_or_else(|_| panic!("{name} opens a root shell on the device"));
        Self(line.split_whitespace().map(str::to_owned).collect())
    }

    pub fn run(&self, script: &str) -> std::io::Result<(String, String, i32)> {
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
        // ssh writes its own warnings, such as about the key exchange, to the
        // error output. They are not output of the device.
        let mut stderr = String::new();
        for line in String::from_utf8_lossy(&out.stderr)
            .lines()
            .filter(|line| !line.starts_with("** ") && !line.starts_with("sign_and_send_pubkey"))
        {
            stderr.push_str(line);
            stderr.push('\n');
        }
        Ok((
            String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr,
            out.status.code().unwrap_or(-1),
        ))
    }
}

/// A command line in the root shell. The input goes as base64 in the
/// script, so the command keeps its own standard input.
impl ShellCarrier for Shell {
    fn run(&self, _call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        use base64::Engine as _;
        let script = match &request.input {
            Some(input) => format!(
                "printf '%s' {} | base64 -d | {}\n",
                base64::engine::general_purpose::STANDARD.encode(input),
                request.command
            ),
            None => format!("{} </dev/null\n", request.command),
        };
        let (out, err, exit) = Shell::run(self, &script).map_err(|error| {
            Problem::new(
                Class::Unavailable,
                "bigip.transport.shell",
                format!("the shell did not start: {error}"),
            )
            .delivered(Delivery::NotSent)
        })?;
        Ok(ShellReply {
            stdout: out.into_bytes(),
            stderr: err.into_bytes(),
            exit: Some(exit),
        })
    }
}

/// iControl REST through `curl` on the device, to the local port.
pub struct CurlExchange {
    pub shell: Shell,
    /// The account of each request. The local port applies its roles.
    pub user: String,
    /// Loses the reply of the next commit of a REST transaction, after the
    /// device applied it.
    pub lose_next_commit: AtomicBool,
    /// Loses the reply of the next write of the Declarative API, after the
    /// device applied it.
    pub lose_next_declaration: AtomicBool,
    pub log: Mutex<Vec<(String, String, u16)>>,
    /// Faults for the next exchanges that match, in order.
    pub faults: Mutex<Vec<Fault>>,
}

/// Where an exchange breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// The connection fails before the request goes out.
    BeforeSend,
    /// The device runs the request, and the reply is lost.
    AfterApply,
    /// The REST service restarts while the request goes out.
    Restart,
}

/// A fault for the next exchange whose method matches and whose path
/// contains a text.
#[derive(Clone, Debug)]
pub struct Fault {
    pub method: String,
    pub path: String,
    pub drop: Drop,
    /// The number of matching exchanges that go through first.
    pub skip: usize,
    /// For the commit of a REST transaction: the kind of commit, from
    /// [`commit_kinds`], that the fault waits for.
    pub commit: Option<String>,
}

impl CurlExchange {
    pub fn new(shell: Shell) -> Self {
        Self::as_user(shell, "admin")
    }

    /// An exchange whose requests the device runs as another account.
    pub fn as_user(shell: Shell, user: &str) -> Self {
        Self {
            shell,
            user: user.into(),
            lose_next_commit: AtomicBool::new(false),
            lose_next_declaration: AtomicBool::new(false),
            log: Mutex::new(vec![]),
            faults: Mutex::new(vec![]),
        }
    }

    /// Breaks the next exchange that matches.
    pub fn fault(&self, method: &str, path: &str, drop: Drop) {
        self.fault_after(method, path, 0, drop);
    }

    /// Forgets each fault that did not fire, so that it does not break the
    /// next case.
    pub fn clear_faults(&self) {
        self.faults.lock().unwrap().clear();
    }

    /// Breaks the exchange that matches after `skip` others matched.
    pub fn fault_after(&self, method: &str, path: &str, skip: usize, drop: Drop) {
        self.faults.lock().unwrap().push(Fault {
            method: method.into(),
            path: path.into(),
            drop,
            skip,
            commit: None,
        });
    }

    /// Breaks the next commit of a REST transaction of this kind, from
    /// [`commit_kinds`].
    pub fn fault_commit(&self, kind: &str, drop: Drop) {
        self.faults.lock().unwrap().push(Fault {
            method: "PATCH".into(),
            path: "/mgmt/tm/transaction/".into(),
            drop,
            skip: 0,
            commit: Some(kind.into()),
        });
    }

    /// How many exchanges went to the device with this method and a path
    /// that starts so.
    pub fn sent(&self, method: &str, path: &str) -> usize {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _)| m == method && p.starts_with(path))
            .count()
    }

    fn take_fault(&self, request: &HttpRequest) -> Option<Drop> {
        let mut faults = self.faults.lock().unwrap();
        // The kind of this exchange, when it commits a REST transaction.
        let kind = || {
            let mut log = self.log.lock().unwrap().clone();
            log.push((request.method.clone(), request.path.clone(), 0));
            commit_kinds(&log).pop()
        };
        let index = faults.iter().position(|f| {
            f.method == request.method
                && request.path.contains(&f.path)
                && f.commit.as_ref().is_none_or(|k| kind().as_ref() == Some(k))
        })?;
        if faults[index].skip > 0 {
            faults[index].skip -= 1;
            return None;
        }
        Some(faults.remove(index).drop)
    }
}

/// The body, the headers of the last response and the status line of what
/// the script of [`curl_script`] prints.
fn curl_reply(stdout: &str) -> (Vec<u8>, Vec<(String, String)>, &str) {
    let mut lines = stdout.splitn(3, '\n');
    let (encoded, encoded_headers, status) = match (lines.next(), lines.next(), lines.next()) {
        (Some(body), Some(headers), Some(status)) => (body, headers, status),
        _ => ("", "", stdout),
    };
    let decode = |text: &str| {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .unwrap_or_default()
    };
    let headers = String::from_utf8_lossy(&decode(encoded_headers))
        .split("\r\n\r\n")
        .filter(|block| !block.trim().is_empty())
        .last()
        .unwrap_or_default()
        .lines()
        .skip(1)
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_owned(), value.trim().to_owned()))
        })
        .collect();
    (decode(encoded), headers, status)
}

/// The shell script that sends one request with `curl` on the device.
fn curl_script(request: &HttpRequest, user: &str, fault: Option<Drop>) -> String {
    use base64::Engine as _;
    let mut script = String::from("set -e\nB=$(mktemp)\n");
    if fault == Some(Drop::Restart) {
        // The restart starts first; the request then meets the service
        // as it goes down.
        script.push_str("(bigstart restart restjavad >/dev/null 2>&1 &)\nsleep 1\n");
    }
    let _ = writeln!(
        script,
        "printf %s {} | base64 -d > \"$B\"",
        quote(&base64::engine::general_purpose::STANDARD.encode(&request.body))
    );
    let mut curl = format!("curl -s -u {}: -X {} ", quote(user), quote(&request.method));
    for (name, value) in &request.headers {
        let _ = write!(curl, "-H {} ", quote(&format!("{name}: {value}")));
    }
    if !request.body.is_empty() {
        curl.push_str("--data-binary @\"$B\" ");
    }
    // The body goes back as base64, so a binary body stays as it is.
    let _ = writeln!(
        curl,
        "-D \"$B.hdr\" -o \"$B.out\" -w '%{{http_code}}' {} > \"$B.code\"",
        quote(&format!("http://localhost:8100{}", request.path))
    );
    script.push_str("set +e\n");
    script.push_str(&curl);
    script.push_str(
        "C=$?\nbase64 -w0 \"$B.out\" 2>/dev/null\nprintf '\\n'\nbase64 -w0 \"$B.hdr\" 2>/dev/null\nprintf '\\n'\ncat \"$B.code\"\nrm -f \"$B\" \"$B.out\" \"$B.hdr\" \"$B.code\"\nexit $C\n",
    );
    script
}

impl HttpExchange for CurlExchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let fault = self.take_fault(request);
        if fault == Some(Drop::BeforeSend) {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.refused",
                "the connection failed before the request went out",
            )
            .delivered(Delivery::NotSent));
        }
        let script = curl_script(request, &self.user, fault);
        let (stdout, stderr, code) = self.shell.run(&script).map_err(|e| {
            Problem::new(Class::Unavailable, "bigip.transport.shell", e.to_string())
                .delivered(Delivery::NotSent)
        })?;
        if fault == Some(Drop::AfterApply) {
            self.log
                .lock()
                .unwrap()
                .push((request.method.clone(), request.path.clone(), 0));
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "the connection closed after the request, before the reply",
            )
            .delivered(Delivery::MaybeDelivered));
        }
        let (body, headers, status) = curl_reply(&stdout);
        // `000` is no reply. curl exits 7 when it could not connect: nothing
        // went out. Any other failure may come after the request went out.
        if status.trim() == "000" {
            self.log
                .lock()
                .unwrap()
                .push((request.method.clone(), request.path.clone(), 0));
            let delivery = if code == 7 {
                Delivery::NotSent
            } else {
                Delivery::MaybeDelivered
            };
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.no-reply",
                format!("no reply: curl exit {code}"),
            )
            .delivered(delivery));
        }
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
        let declaration =
            request.method != "GET" && request.path.starts_with("/mgmt/shared/declarative/");
        let declaration = declaration
            || (request.method == "POST" && request.path == "/mgmt/shared/declarative/app-service");
        if declaration && self.lose_next_declaration.swap(false, Ordering::SeqCst) {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "the reply was lost after the device applied the declaration",
            )
            .delivered(Delivery::MaybeDelivered));
        }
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
            headers,
            body,
        })
    }

    /// The body goes only through ssh, whose host keys the operator checked,
    /// to the loopback of the device, and never in a process argument.
    fn protects_secrets(&self) -> bool {
        true
    }
}

/// tmsh on the device.
pub struct ShellTmsh {
    pub shell: Shell,
    /// Loses the reply of the next `cli transaction`, after tmsh ran it.
    pub lose_next_submit: AtomicBool,
    /// Fails this many next `cli transaction` inputs before they go out.
    pub refuse_submits: std::sync::atomic::AtomicUsize,
    /// Each command, or the first line of each input.
    pub log: Mutex<Vec<String>>,
}

impl ShellTmsh {
    pub fn new(shell: Shell) -> Self {
        Self {
            shell,
            lose_next_submit: AtomicBool::new(false),
            refuse_submits: std::sync::atomic::AtomicUsize::new(0),
            log: Mutex::new(vec![]),
        }
    }

    /// How many `cli transaction` inputs went to the device.
    pub fn submits(&self) -> usize {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains("create cli transaction"))
            .count()
    }
}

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
        if request.input.is_some()
            && self
                .refuse_submits
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
        {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.refused",
                "the connection failed before the input went out",
            )
            .delivered(Delivery::NotSent));
        }
        self.log.lock().unwrap().push(
            request
                .command
                .clone()
                .or_else(|| {
                    request
                        .input
                        .as_ref()
                        .map(|i| i.lines().take(2).collect::<Vec<_>>().join("; "))
                })
                .unwrap_or_default(),
        );
        let (stdout, stderr, exit) = self.shell.run(&script).map_err(|e| {
            Problem::new(Class::Unavailable, "bigip.transport.shell", e.to_string())
        })?;
        if request.input.is_some() && self.lose_next_submit.swap(false, Ordering::SeqCst) {
            return Err(Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                "the reply was lost after tmsh ran the transaction",
            )
            .delivered(Delivery::MaybeDelivered));
        }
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
pub fn record(step: &str, value: serde_json::Value) {
    println!("{}", json!({"step": step, "result": value}));
}

pub fn error_json(error: &Error) -> serde_json::Value {
    let p = error.problem();
    json!({"class": p.class.as_str(), "code": p.code, "message": p.message, "retryable": error.retryable(), "run": error.run().map(|r| r.0.clone())})
}

pub fn tmsh(shell: &Shell, script: &str) -> (String, String) {
    let (out, err, _) = shell
        .run(&format!("tmsh -q <<'EOF_TMSH'\n{script}\nEOF_TMSH\n"))
        .expect("shell");
    (out, err)
}

pub fn digest(shell: &Shell) -> String {
    let (out, _, _) = shell
        .run("sha256sum /config/bigip.conf; ls /config/partitions 2>/dev/null\n")
        .expect("shell");
    out
}

/// A short digest of a text, to compare two reads without the text.
pub fn digest_text(text: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// The kind of each commit of a REST transaction in a log, from the
/// writes that the transaction holds.
pub fn commit_kinds(log: &[(String, String, u16)]) -> Vec<String> {
    let mut kinds = vec![];
    let mut held: Vec<String> = vec![];
    for (method, path, _) in log {
        if method == "POST" && path.ends_with("/mgmt/tm/transaction") {
            held.clear();
        } else if method == "PATCH" && path.contains("/mgmt/tm/transaction/") {
            let has = |text: &str| held.iter().any(|h| h.contains(text));
            let kind = if has("/ltm/virtual/") && has("/profiles") {
                "switch"
            } else if has("POST /mgmt/tm/apm/profile/access") {
                "access-stage"
            } else if has("/apm/policy/policy-item/") {
                "access-store"
            } else if has("PATCH /mgmt/tm/apm/profile/access/") {
                "access-apply"
            } else if has("create-draft") || has("~Drafts~") {
                "draft"
            } else if has("POST /mgmt/tm/ltm/data-group/internal")
                && held.iter().all(|h| h.contains("/ltm/data-group/"))
            {
                // A create names its data group in the body.
                "lock"
            } else if has("DELETE") && (has("bigip_lock_") || has("bigip_held_")) {
                "release"
            } else if has("bigip_lock_") {
                "renew"
            } else {
                "other"
            };
            kinds.push(kind.to_owned());
            held.clear();
        } else if method != "GET" {
            held.push(format!("{method} {path}"));
        }
    }
    kinds
}

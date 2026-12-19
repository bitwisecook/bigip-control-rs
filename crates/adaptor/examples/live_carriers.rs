// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The carriers of tmsh against a live lab device: REST, tmsh over SSH with a
//! bash login and with a tmsh login, and tmsh over shell-REST must give the
//! same view.
//!
//! `BIGIP_SHELL` opens a root shell on the device and runs a script from its
//! input, such as `ssh lab bash -s`. iControl REST goes to the device itself
//! through `curl` to the local port. `BIGIP_SSH` is `host:port` of the SSH
//! service of the device, such as a local tunnel. The example makes a test
//! partition and two users with random passwords, compares the views, and
//! deletes all of them. It never saves the configuration. The raw replies go
//! to `OUT_DIR`.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' BIGIP_SSH=127.0.0.1:2222 \
//!     cargo run -p bigip-adaptor --example live_carriers -- OUT_DIR
//! ```

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use bigip_adaptor::{Bound, Read, View, load, codec::rest::RestCodec, codec::tmsh::TmshCodec};
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_rest::RestDriver;
use bigip_object::ObjectRef;
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_shell_over_rest::ShellOverRest;
use bigip_transport_ssh::SshConnection;
use serde_json::json;

const PARTITION: &str = "eq_carriers";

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

    fn run(&self, script: &str) -> (String, String) {
        let mut child = Command::new(&self.0[0])
            .args(&self.0[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the shell starts");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(script.as_bytes())
            .expect("the script goes to the shell");
        let out = child.wait_with_output().expect("the shell finishes");
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn tmsh(&self, script: &str) -> String {
        let (out, err) = self.run(&format!("tmsh -q <<'EOF_TMSH'\n{script}\nEOF_TMSH\n"));
        format!("{out}{err}")
    }
}

/// iControl REST through `curl` on the device: to the local port as admin,
/// or to the HTTPS service with a user. The local port refuses the utility
/// endpoints. The password goes in a file, never in the command line.
struct CurlExchange {
    shell: Shell,
    base: &'static str,
    user: String,
}

impl CurlExchange {
    fn local(shell: &Shell) -> Self {
        Self {
            shell: shell.clone(),
            base: "http://localhost:8100",
            user: "admin:".into(),
        }
    }

    fn https(shell: &Shell, user: &str, password: &str) -> Self {
        Self {
            shell: shell.clone(),
            base: "https://localhost",
            user: format!("{user}:{password}"),
        }
    }
}

impl HttpExchange for CurlExchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        use base64::Engine as _;
        let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let mut script = String::from("set -e\nB=$(mktemp)\nC=$(mktemp)\n");
        let body = encode(&request.body);
        let _ = writeln!(script, "printf %s {} | base64 -d > \"$B\"", quote(&body));
        let config = encode(format!("user = \"{}\"\n", self.user).as_bytes());
        let _ = writeln!(script, "printf %s {} | base64 -d > \"$C\"", quote(&config));
        let mut curl = format!("curl -s -k -K \"$C\" -X {} ", quote(&request.method));
        for (name, value) in &request.headers {
            let _ = write!(curl, "-H {} ", quote(&format!("{name}: {value}")));
        }
        if !request.body.is_empty() {
            curl.push_str("--data-binary @\"$B\" ");
        }
        let url = format!("{}{}", self.base, request.path);
        let _ = writeln!(curl, "-w '\\n%{{http_code}}' {}", quote(&url));
        script.push_str(&curl);
        script.push_str("rm -f \"$B\" \"$C\"\n");
        let (stdout, _) = self.shell.run(&script);
        let (body, status) = stdout.rsplit_once('\n').unwrap_or(("", stdout.as_str()));
        let status = status.trim().parse::<u16>().map_err(|_| {
            Problem::new(Class::Unavailable, "bigip.transport.shell", "no status")
                .delivered(Delivery::MaybeDelivered)
        })?;
        Ok(HttpReply {
            status,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.as_bytes().to_vec(),
        })
    }
}

fn record(step: &str, value: &serde_json::Value) {
    println!("{}", json!({"step": step, "result": value}));
}

fn password() -> String {
    let mut bytes = [0u8; 18];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .expect("random bytes");
    format!("Eq{}", hex::encode(bytes))
}

fn setup(shell: &Shell, bash: &str, tmsh: &str) {
    let p = PARTITION;
    let script = format!(
        "create auth partition {p}
create net vlan /{p}/eqvlan
create ltm node /{p}/web1 address 192.0.2.21
create ltm node /{p}/web2 address 192.0.2.22 description \"second node\" ratio 4
create ltm pool /{p}/web load-balancing-mode least-connections-member monitor min 1 of {{ /Common/http /Common/tcp }} members add {{ /{p}/web2:8443 {{ address 192.0.2.22 ratio 3 }} /{p}/web1:443 {{ address 192.0.2.21 session user-disabled }} }}
create ltm virtual /{p}/vs description \"the shop\" destination /{p}/192.0.2.30:443 ip-protocol tcp pool /{p}/web rules {{ /{p}/r }} vlans add {{ /{p}/eqvlan }} vlans-enabled disabled profiles add {{ /Common/tcp /Common/http }}
create auth user eq_bash password {bash} partition-access replace-all-with {{ all-partitions {{ role admin }} }} shell bash
create auth user eq_tmsh password {tmsh} partition-access replace-all-with {{ all-partitions {{ role admin }} }} shell tmsh"
    );
    // tmsh reads the braces of an iRule on its input in another way, so the
    // rule is one command. The virtual server needs it.
    let (head, tail) = script
        .split_once("create ltm virtual")
        .expect("the virtual server");
    let mut out = shell.tmsh(head);
    let (rule, rule_err) = shell.run(&format!(
        "tmsh -q -c {}\n",
        quote(&format!(
            "create ltm rule /{p}/r when HTTP_REQUEST {{ pool /{p}/web }}"
        ))
    ));
    out.push_str(&rule);
    out.push_str(&rule_err);
    out.push_str(&shell.tmsh(&format!("create ltm virtual{tail}")));
    // A password that an administrator sets is expired, so the first login
    // must change it. These users are for one run, so the run clears that.
    let (aged, aged_err) =
        shell.run("for u in eq_bash eq_tmsh; do chage -d $(( $(date +%s) / 86400 )) $u; done\n");
    out.push_str(&aged);
    out.push_str(&aged_err);
    let out = out.replace(bash, "***").replace(tmsh, "***");
    let out: Vec<_> = out.lines().filter(|l| !l.starts_with("**")).collect();
    record("setup", &json!({"output": out.join("\n")}));
}

fn teardown(shell: &Shell) {
    let p = PARTITION;
    let out = shell.tmsh(&format!(
        "delete ltm virtual /{p}/vs
delete ltm rule /{p}/r
delete ltm pool /{p}/web
delete ltm node /{p}/web1 /{p}/web2
delete net vlan /{p}/eqvlan
delete auth partition {p}
delete auth user eq_bash eq_tmsh"
    ));
    let (left, _) = shell.run(&format!(
        "tmsh -q list auth partition {p} 2>&1; tmsh -q list auth user eq_bash eq_tmsh one-line 2>&1\n"
    ));
    record(
        "teardown",
        &json!({"output": out.trim(), "left": left.trim()}),
    );
}

fn keys() -> Vec<ObjectRef> {
    let p = PARTITION;
    [
        ("ltm/virtual", format!("/{p}/vs")),
        ("ltm/pool", format!("/{p}/web")),
        ("ltm/node", format!("/{p}/web1")),
        ("ltm/node", format!("/{p}/web2")),
        ("ltm/rule", format!("/{p}/r")),
        ("net/vlan", format!("/{p}/eqvlan")),
        ("ltm/pool", format!("/{p}/absent")),
    ]
    .into_iter()
    .map(|(kind, name)| ObjectRef::new(kind, &name))
    .collect()
}

/// The fields that differ between two views, by key.
fn differences(left: &View, right: &View) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    for (key, one) in left.observations() {
        let Some(other) = right.observation(key) else {
            out.insert(key.to_string(), json!("missing"));
            continue;
        };
        if one.same_facts(other) {
            continue;
        }
        let mut fields = serde_json::Map::new();
        if one.presence != other.presence {
            fields.insert(
                "presence".into(),
                json!([
                    format!("{:?}", one.presence),
                    format!("{:?}", other.presence)
                ]),
            );
        }
        let names = one.fields.keys().chain(other.fields.keys());
        for name in names {
            let (a, b) = (one.field(name), other.field(name));
            if !a.same_value(&b) {
                fields.insert(
                    name.to_string(),
                    json!([format!("{a:?}"), format!("{b:?}")]),
                );
            }
        }
        for (name, part) in &one.parts {
            match other.parts.get(name) {
                Some(theirs) if theirs.same_facts(part) => {}
                Some(theirs) => {
                    for field in part.fields.keys().chain(theirs.fields.keys()) {
                        let (a, b) = (part.field(field), theirs.field(field));
                        if !a.same_value(&b) {
                            fields.insert(
                                format!("{name}.{field}"),
                                json!([format!("{a:?}"), format!("{b:?}")]),
                            );
                        }
                    }
                }
                None => {
                    fields.insert(format!("{name}"), json!("part missing"));
                }
            }
        }
        out.insert(key.to_string(), serde_json::Value::Object(fields));
    }
    serde_json::Value::Object(out)
}

fn capture(shell: &Shell, dir: &Path) {
    let p = PARTITION;
    let mut text = String::new();
    for (component, name) in [
        ("ltm virtual", "vs"),
        ("ltm pool", "web"),
        ("ltm node", "web1"),
        ("ltm node", "web2"),
        ("ltm rule", "r"),
        ("net vlan", "eqvlan"),
        ("ltm pool", "absent"),
    ] {
        let command = format!("cd / ; list {component} {p}/{name} all-properties");
        let (out, err) = shell.run(&format!(
            "tmsh -q -c {} 2>&1; echo \"exit $?\"\n",
            quote(&command)
        ));
        let _ = writeln!(text, "--- {command}\n{out}{err}");
    }
    std::fs::write(dir.join("tmsh-list.txt"), text).expect("write the capture");
    let mut rest = String::new();
    for path in [
        "ltm/virtual/~eq_carriers~vs",
        "ltm/pool/~eq_carriers~web?expandSubcollections=true",
        "ltm/node/~eq_carriers~web2",
        "ltm/rule/~eq_carriers~r",
        "net/vlan/~eq_carriers~eqvlan",
    ] {
        let (out, _) = shell.run(&format!(
            "curl -s -u admin: {}\n",
            quote(&format!("http://localhost:8100/mgmt/tm/{path}"))
        ));
        let _ = writeln!(rest, "--- {path}\n{out}");
    }
    std::fs::write(dir.join("rest-replies.txt"), rest).expect("write the capture");
}

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("OUT_DIR"));
    std::fs::create_dir_all(&dir).expect("the output folder");
    let shell = Shell::from_env();
    let ssh = std::env::var("BIGIP_SSH").expect("BIGIP_SSH is host:port");
    let (host, port) = ssh.rsplit_once(':').expect("host:port");
    let digest = || {
        shell
            .run("sha256sum /config/bigip.conf\n")
            .0
            .trim()
            .to_owned()
    };
    let before = digest();
    record("digest-before", &json!(before));
    let (bash, tmsh) = (password(), password());
    setup(&shell, &bash, &tmsh);
    capture(&shell, &dir);
    let known_hosts = dir.join("known_hosts");
    let connection = |user: &str, password: &str| SshConnection {
        host: host.into(),
        username: user.into(),
        password: password.into(),
        known_hosts: known_hosts.clone(),
        port: port.parse().expect("a port"),
    };
    let rest = || RestCodec::new(CurlExchange::local(&shell));
    let carriers: Vec<(&str, Bound)> = vec![
        ("rest", Bound::Codec(Arc::new(rest()))),
        (
            "ssh-bash",
            Bound::Codec(Arc::new(TmshCodec::new(connection("eq_bash", &bash)))),
        ),
        (
            "ssh-tmsh",
            Bound::Codec(Arc::new(TmshCodec::new(connection("eq_tmsh", &tmsh)))),
        ),
        (
            "shell-over-rest",
            Bound::Codec(Arc::new(TmshCodec::new(ShellOverRest::new(RestDriver::new(
                CurlExchange::https(&shell, "eq_bash", &bash),
            ))))),
        ),
    ];
    let call = Call::default();
    let mut views = Vec::new();
    for (name, bound) in &carriers {
        match load(&call, "lab1", bound, &Read::keys(keys())) {
            Ok(view) => {
                std::fs::write(dir.join(format!("view-{name}.txt")), format!("{view:#?}"))
                    .expect("write the view");
                views.push((*name, view));
            }
            Err(problem) => record(
                &format!("load-{name}"),
                &json!({"class": problem.class.as_str(), "code": problem.code, "message": problem.message}),
            ),
        }
    }
    if let Some((_, reference)) = views.first() {
        for (name, view) in &views[1..] {
            record(
                &format!("same-as-rest-{name}"),
                &json!({"same": view.same_facts(reference), "differences": differences(reference, view)}),
            );
        }
    }
    teardown(&shell);
    let after = digest();
    record(
        "digest-after",
        &json!({"value": after, "unchanged": after == before}),
    );
}

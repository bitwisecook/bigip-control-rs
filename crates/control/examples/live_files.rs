// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! File transfers of an administrator and of a partition manager against a
//! lab device, and text with line breaks through REST.
//!
//! `BIGIP_SHELL` opens a root shell on the device. The administrator
//! transfers through iControl REST on the local port and through the shell
//! of the device. The manager is a temporary account in a test partition:
//! its role has no file utility, so each transfer is refused before any
//! send. The example removes each file, the account and the partition, and
//! never saves the configuration.
//!
//! ```text
//! BIGIP_SHELL='ssh lab bash -s' cargo run -p bigip-control --example live_files -- JOURNAL_DIR
//! ```

mod support;

use std::fmt::Write as _;
use std::sync::Arc;

use bigip_adaptor::access::{Access, AccountRef};
use bigip_adaptor::files::serve::SourceUrl;
use bigip_adaptor::files::{Area, Bytes, Digest, FileName, FileTransfer, Transfer};
use bigip_control::blocking::{Adaptor, Providers};
use bigip_control::transport::Connection;
use bigip_control::{Call, Problem, Value, pool};
use bigip_driver_rest::RestDriver;
use bigip_transport::{HttpExchange, HttpRequest, ShellCarrier, ShellReply, ShellRequest};
use serde_json::json;
use support::{CurlExchange, Shell, digest, error_json, record, tmsh};

const PARTITION: &str = "bigip_files_test";
const POOL: &str = "/bigip_files_test/web";
const USER: &str = "r_mgr12b";

/// The root shell of the device as a shell carrier: the input goes as
/// base64 on standard input of the command.
struct RootShell(Shell);

impl ShellCarrier for RootShell {
    fn run(&self, _call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        use base64::Engine as _;
        let input = request.input.clone().unwrap_or_default();
        let script = format!(
            "printf %s {} | base64 -d | bash -c {}\n",
            support::quote(&base64::engine::general_purpose::STANDARD.encode(input)),
            support::quote(&request.command)
        );
        let (out, err, status) = self.0.run(&script).map_err(|e| {
            Problem::new(
                bigip_adaptor::ProblemClass::Unavailable,
                "bigip.shell.carrier",
                e.to_string(),
            )
        })?;
        Ok(ShellReply {
            stdout: out.into_bytes(),
            stderr: err.into_bytes(),
            exit: Some(status),
        })
    }
}

fn content(size: usize, seed: u8) -> Vec<u8> {
    (0..size)
        .map(|i| u8::try_from((i * 31 + usize::from(seed)) % 251).unwrap_or(0))
        .collect()
}

fn problem_json(p: &Problem) -> serde_json::Value {
    json!({"class": p.class.as_str(), "code": p.code, "message": p.message})
}

/// One upload, a download where the area has a read carrier, and the
/// removal. Records the carrier and the proof.
fn round_trip(call: &Call, transfer: &Transfer, step: &str, area: &str, size: usize) {
    let area = Area::new(area);
    let name = FileName::new(&format!("bigip-12b-{step}.bin")).expect("name");
    let bytes = content(size, 7);
    let digest = Digest::of(&bytes);
    let staged = transfer.upload(call, &area, &name, &mut Bytes::new(&bytes), &digest);
    let file = transfer.file(&area, &name);
    let fetched = file
        .as_ref()
        .ok()
        .filter(|_| staged.is_ok())
        .map(|file| transfer.download(call, file, 1 << 24));
    let described = file
        .as_ref()
        .ok()
        .filter(|_| staged.is_ok())
        .map(|file| transfer.describe(call, file));
    let removed = file
        .as_ref()
        .ok()
        .filter(|_| staged.is_ok())
        .map(|file| transfer.remove(call, file));
    record(
        step,
        json!({
            "area": area.as_str(),
            "size": size,
            "upload": staged.as_ref().map(|s| json!({"carrier": format!("{:?}", s.carrier), "verified": format!("{:?}", s.verified), "size": s.size})).map_err(problem_json).err().unwrap_or(json!(null)),
            "staged": staged.as_ref().ok().map(|s| json!({"carrier": format!("{:?}", s.carrier), "verified": format!("{:?}", s.verified), "size": s.size, "path": s.file.path.as_ref()})),
            "download": fetched.map(|f| f.map_or_else(|p| problem_json(&p), |f| json!({"same": f.digest == digest, "size": f.bytes.len()}))),
            "describe": described.map(|d| d.map_or_else(|p| problem_json(&p), |(size, d)| json!({"size": size, "same": d == digest}))),
            "remove": removed.map(|r| r.err().map(|p| problem_json(&p))),
        }),
    );
}

/// The partition manager: no file utility, so no carrier, and nothing
/// goes; then text with line breaks through REST.
fn manager(call: &Call, shell: &Shell, journal: &str, account: &dyn Fn(&str) -> AccountRef) {
    // The partition manager: no file utility, so no carrier; nothing goes.
    let manager = Arc::new(CurlExchange::as_user(shell.clone(), USER));
    let access = Access::read_rest(call, &RestDriver::new(manager.clone()), account(USER))
        .expect("manager access");
    let transfer = Transfer::new(&access).with_rest(manager.clone(), &access);
    let sent_before = manager.log.lock().unwrap().len();
    let name = FileName::new("bigip-12b-manager.bin").expect("name");
    let bytes = content(1000, 2);
    let refused = transfer.upload(
        call,
        &Area::new("upload"),
        &name,
        &mut Bytes::new(&bytes),
        &Digest::of(&bytes),
    );
    record(
        "manager-upload",
        json!({"upload": refused.err().map(|p| problem_json(&p)),
               "requests_sent": manager.log.lock().unwrap().len() - sent_before}),
    );

    source_url(call, &manager);

    // Text with line breaks: a description through REST as the manager.
    let adaptor = Adaptor::open(
        [(
            "manager",
            RestDriver::new(Connection::exchange(manager.clone()).with_account(USER)),
        )],
        Providers::journal(journal).expect("journal"),
    )
    .expect("adaptor");
    let device = adaptor.device("manager").expect("device");
    // A double quote is refused before any write: BIG-IP keeps none.
    let mut tx = device.transaction(None);
    tx.set(
        &pool(POOL),
        &["description"],
        Value::Text("a \"quoted\" word".into()),
    );
    let loaded = tx.load(call);
    let writes = |log: &[(String, String, u16)]| log.iter().filter(|(m, _, _)| m != "GET").count();
    let before = writes(&manager.log.lock().unwrap());
    let refused = loaded.and_then(|()| tx.qualify(call).map(|_| ()));
    record(
        "manager-description-quote",
        json!({"qualify": refused.err().map(|e| error_json(&e)),
               "writes_sent": writes(&manager.log.lock().unwrap()) - before}),
    );
    let text = "first line\nsecond 'single' line\n\ttabbed {braces} $dollar [b] \\ back";
    let mut tx = device.transaction(Some(&format!("12b-description-{}", std::process::id())));
    tx.set(&pool(POOL), &["description"], Value::Text(text.into()));
    let committed = tx.load(call).and_then(|()| tx.commit(call));
    let read = device
        .load(call, std::slice::from_ref(&pool(POOL)))
        .ok()
        .and_then(|view| {
            view.observation(&pool(POOL))
                .map(|o| o.field("description").value().map(ToString::to_string))
        })
        .flatten();
    let (native, _) = tmsh(shell, &format!("list ltm pool {POOL} description"));
    record(
        "manager-description",
        json!({"committed": committed.as_ref().map(bigip_control::blocking::CommitOutcome::is_committed).ok(),
               "error": committed.as_ref().err().map(error_json),
               "readback_same": read.as_deref() == Some(text),
               "native": native.trim()}),
    );
}

/// A source URL for the partition manager: the device fetches a data-group
/// file from the agent one time. `BIGIP_URL_HOST` is the address of the
/// agent as the device sees it, and `BIGIP_URL_LISTEN` where the agent
/// listens; a relay between them keeps the port.
fn source_url(call: &Call, manager: &CurlExchange) {
    let (Ok(host), Ok(listen)) = (
        std::env::var("BIGIP_URL_HOST"),
        std::env::var("BIGIP_URL_LISTEN"),
    ) else {
        record(
            "manager-source-url",
            json!({"skipped": "no BIGIP_URL_HOST"}),
        );
        return;
    };
    let content: Arc<[u8]> = Arc::from(&b"\"alpha\" := \"one\",\n\"beta\" := \"two\",\n"[..]);
    let digest = Digest::of(&content);
    let name = FileName::new("bigip-12b-records.txt").expect("name");
    let url = SourceUrl::serve(
        listen.parse().expect("listen address"),
        &host,
        &name,
        content.clone(),
        &digest,
        std::time::Duration::from_secs(60),
    )
    .expect("serve");
    let body = json!({"name": "dg12b", "partition": PARTITION, "type": "string",
                      "sourcePath": url.url()});
    let mut request = HttpRequest::new("POST", "/mgmt/tm/sys/file/data-group");
    request.body = body.to_string().into_bytes();
    request
        .headers
        .push(("Content-Type".into(), "application/json".into()));
    let created = manager.exchange(call, &request);
    let served = url.wait(std::time::Duration::from_secs(30));
    // A second fetch of the same URL gets nothing.
    let mut again = HttpRequest::new("POST", "/mgmt/tm/sys/file/data-group");
    again.body = json!({"name": "dg12b2", "partition": PARTITION, "type": "string",
                        "sourcePath": url.url()})
    .to_string()
    .into_bytes();
    again
        .headers
        .push(("Content-Type".into(), "application/json".into()));
    let second = manager.exchange(call, &again);
    let read = manager
        .exchange(
            call,
            &HttpRequest::new(
                "GET",
                format!("/mgmt/tm/sys/file/data-group/~{PARTITION}~dg12b"),
            ),
        )
        .ok()
        .and_then(|r| serde_json::from_slice::<serde_json::Value>(&r.body).ok());
    record(
        "manager-source-url",
        json!({
            "create": created.as_ref().map(|r| r.status).map_err(problem_json),
            "served": served.as_ref().map(|s| s.bytes).map_err(problem_json),
            "second_fetch": second.as_ref().map(|r| (r.status, String::from_utf8_lossy(&r.body).chars().take(160).collect::<String>())).map_err(problem_json),
            "content_sha256": digest.as_str(),
            "device_checksum": read.as_ref().and_then(|r| r["checksum"].as_str()),
        }),
    );
}

fn main() {
    let journal = std::env::args().nth(1).expect("a journal directory");
    let shell = Shell::from_env();
    let call = Call::new();
    record("config-before", json!(digest(&shell)));
    let cleanup = || {
        let mut script = format!("tmsh -q delete auth user {USER} 2>&1\n");
        let _ = write!(
            script,
            "tmsh -q -c 'cd /{PARTITION}; delete ltm pool all' 2>&1\n\
             for group in $(tmsh -q -c 'cd /{PARTITION}; list ltm data-group internal' 2>/dev/null | awk '/^ltm data-group internal/{{print $4}}'); do tmsh -q delete ltm data-group internal /{PARTITION}/$group 2>&1; done\n\
             tmsh -q -c 'cd /{PARTITION}; delete sys file data-group all' 2>&1\n\
             tmsh -q delete auth partition {PARTITION} 2>&1\n\
             rm -f /var/config/rest/downloads/bigip-12b-* /var/config/rest/bulk/bigip-12b-* /var/local/ucs/bigip-12b-* /var/local/scf/bigip-12b-* /shared/tmp/bigip-12b-*\n\
             ls /var/config/rest/downloads /var/config/rest/bulk /var/local/ucs /var/local/scf /shared/tmp 2>/dev/null | grep -c bigip-12b- || true\n"
        );
        let (out, _, _) = shell.run(&script).expect("shell");
        record("cleanup", json!({"output": out.trim()}));
    };
    cleanup();
    let (_, err) = tmsh(
        &shell,
        &format!(
            "create auth partition {PARTITION}\ncreate ltm pool {POOL}\ncreate auth user {USER} password {} partition-access add {{ {PARTITION} {{ role manager }} }} shell tmsh",
            support::random_text()
        ),
    );
    record("setup", json!({"stderr": err.trim()}));

    // The administrator: REST and the shell of the device.
    let admin = Arc::new(CurlExchange::new(shell.clone()));
    let account = |name: &str| AccountRef {
        name: name.into(),
        authority: "lab".into(),
    };
    let access = Access::read_rest(&call, &RestDriver::new(admin.clone()), account("admin"))
        .expect("admin access");
    let transfer = Transfer::new(&access)
        .with_rest(admin.clone(), &access)
        .with_shell(Arc::new(RootShell(shell.clone())), &access);
    record(
        "admin-areas",
        json!(transfer
            .areas()
            .iter()
            .map(|a| json!({"area": a.area.as_str(), "write": format!("{:?}", a.write), "read": format!("{:?}", a.read), "remove": a.remove}))
            .collect::<Vec<_>>()),
    );
    for (step, area, size) in [
        ("admin-upload-small", "upload", 1000),
        ("admin-upload-parts", "upload", 3 * 1024 * 1024 + 17),
        ("admin-bulk", "bulk", 200_000),
        ("admin-ucs", "ucs", 50_000),
        ("admin-scf", "scf", 4000),
        ("admin-shared-tmp", "shared-tmp", 300_000),
    ] {
        round_trip(&call, &transfer, step, area, size);
    }
    // A source that does not have its digest: refused, and nothing stays.
    let bytes = content(5000, 1);
    let wrong = Digest::of(b"other");
    let name = FileName::new("bigip-12b-wrong.bin").expect("name");
    let refused = transfer.upload(
        &call,
        &Area::new("upload"),
        &name,
        &mut Bytes::new(&bytes),
        &wrong,
    );
    let (left, _, _) = shell
        .run("ls /var/config/rest/downloads | grep -c bigip-12b-wrong || true\n")
        .expect("shell");
    record(
        "admin-wrong-digest",
        json!({"upload": refused.err().map(|p| problem_json(&p)), "left_on_device": left.trim()}),
    );

    manager(&call, &shell, &journal, &account);

    cleanup();
    record("config-after", json!(digest(&shell)));
}

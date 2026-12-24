// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A program that is killed during a change, and a new process that recovers
//! the run from the journal. This process is the device.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use bigip_adaptor::codec::rest::{RestCodec, pool};
use bigip_adaptor::{Appliance, Bound, Writes};
use bigip_call::{Call, Problem};
use bigip_execution::{Executor, FileStore, Gate, LATE_COMMIT, RunRecord, RunState, Store, run_id};
use bigip_object::Value;
use bigip_planner::{Edit, FieldPath};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, lost_reply};
use bigip_transport_fixture::Device;
use serde_json::json;

const POOL: &str = "/Payments/checkout";
const WEB1: &str = "/Payments/web1:8443";
const REQUEST: &str = "req-killed";
const MODE: &str = "BIGIP_TEST_PROCESS_MODE";
const DEVICE: &str = "BIGIP_TEST_PROCESS_DEVICE";
const JOURNAL: &str = "BIGIP_TEST_PROCESS_JOURNAL";

/// The device in the parent process: one line of JSON each way.
struct Remote(String);

impl HttpExchange for Remote {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let mut stream = TcpStream::connect(&self.0).unwrap();
        let line = json!([request.method, request.path, request.headers, request.body]);
        writeln!(stream, "{line}").unwrap();
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).unwrap();
        let (status, body) =
            serde_json::from_str(&reply).map_err(|_| lost_reply("the device sent no reply"))?;
        Ok(HttpReply {
            status,
            headers: vec![],
            body,
        })
    }
}

/// Where the program is killed: at a request with this method and this text
/// in its path, before or after the device handles it.
#[derive(Clone, Copy)]
struct Kill {
    method: &'static str,
    path: &'static str,
    handled: bool,
}

struct Host {
    device: Device,
    address: String,
    kill: Arc<Mutex<Option<Kill>>>,
    reached: mpsc::Receiver<TcpStream>,
}

impl Host {
    fn start(kill: Kill) -> Self {
        let device = Device::with_pool(POOL, &[(WEB1, 2)]);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let kill = Arc::new(Mutex::new(Some(kill)));
        let (reach, reached) = mpsc::channel();
        let (served, armed) = (device.clone(), Arc::clone(&kill));
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                reader.read_line(&mut line).unwrap();
                let (method, path, headers, body) = serde_json::from_str(&line).unwrap();
                let request = HttpRequest {
                    method,
                    path,
                    headers,
                    body,
                };
                let hit = armed
                    .lock()
                    .unwrap()
                    .take_if(|k| request.method == k.method && request.path.contains(k.path));
                if hit.is_none_or(|k| k.handled) {
                    let reply = served.exchange(&Call::new(), &request).unwrap();
                    if hit.is_none() {
                        writeln!(stream, "{}", json!([reply.status, reply.body])).unwrap();
                        continue;
                    }
                }
                // The open connection keeps the program in its request.
                reach.send(stream).unwrap();
            }
        });
        Self {
            device,
            address,
            kill,
            reached,
        }
    }

    fn process(&self, mode: &str, journal: &Path) -> Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_new_process_recovers_the_run_of_a_killed_one"])
            .env(MODE, mode)
            .env(DEVICE, &self.address)
            .env(JOURNAL, journal)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn commits_sent(&self) -> usize {
        let state = self.device.state();
        let commit =
            |(m, p): &&(String, String)| m == "PATCH" && p.starts_with("/mgmt/tm/transaction/");
        state.log.iter().filter(commit).count()
    }
}

/// The program: it writes, or it recovers what the journal holds.
fn program(mode: &str) {
    let remote = Remote(std::env::var(DEVICE).unwrap());
    let store = FileStore::open(&PathBuf::from(std::env::var(JOURNAL).unwrap())).unwrap();
    let codec = Arc::new(RestCodec::new(remote));
    let writes = Writes {
        transactions: codec.clone(),
        source: codec.clone(),
    };
    let appliance = Appliance::new("east-a", Bound::Codec(codec), Some(writes));
    let gate = Gate::default();
    let executor = Executor::new(&store, &appliance).gated(&gate);
    let call = Call::within(Duration::from_secs(30));
    if mode == "recover" {
        executor.recover(&call, LATE_COMMIT).unwrap();
        return;
    }
    let edits = [Edit::Set {
        key: pool(POOL),
        path: FieldPath::new(["members", WEB1, "ratio"]),
        value: Value::Integer(5),
    }];
    let view = appliance.load(&call, &[pool(POOL)]).unwrap();
    let preview = appliance.preview(&view, &edits);
    let run = executor.admit(REQUEST, &preview, &edits).unwrap();
    executor.drive(&call, &run).unwrap();
}

/// Kills the program at a point, and gives the run after a new process
/// recovered it, with the host.
fn killed_at(name: &str, kill: Kill) -> (RunRecord, Host) {
    let journal =
        std::env::temp_dir().join(format!("bigip-new-process-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&journal).ok();
    let host = Host::start(kill);
    let mut writer = host.process("write", &journal);
    let connection = host.reached.recv_timeout(Duration::from_secs(60));
    writer.kill().unwrap();
    writer.wait().unwrap();
    connection.expect("the program reached the point");
    assert!(host.kill.lock().unwrap().is_none());

    let output = host
        .process("recover", &journal)
        .wait_with_output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{name}: {text}");
    let store = FileStore::open(&journal).unwrap();
    let record = store.get(&run_id(REQUEST)).unwrap().unwrap();
    std::fs::remove_dir_all(&journal).unwrap();
    (record, host)
}

#[test]
fn a_new_process_recovers_the_run_of_a_killed_one() {
    if let Ok(mode) = std::env::var(MODE) {
        program(&mode);
        return;
    }
    let commit = |handled| Kill {
        method: "PATCH",
        path: "/mgmt/tm/transaction/",
        handled,
    };

    let (run, host) = killed_at("applied", commit(true));
    assert_eq!(run.state, RunState::Committed, "{run:#?}");
    assert_eq!((run.attempts.len(), host.commits_sent()), (1, 1));
    assert_eq!(host.device.ratio(POOL, WEB1), Some(5));

    // The new process deletes the open transaction, and sends no commit.
    let (run, host) = killed_at("not-applied", commit(false));
    assert_eq!(run.state, RunState::NotCommitted, "{run:#?}");
    assert_eq!((run.attempts.len(), host.commits_sent()), (1, 0));
    assert_eq!(host.device.ratio(POOL, WEB1), Some(2));

    // The commit was not sent, so a second attempt is safe.
    let queue = Kill {
        method: "PATCH",
        path: "/mgmt/tm/ltm/pool/",
        handled: true,
    };
    let (run, host) = killed_at("queued", queue);
    assert_eq!(run.state, RunState::Committed, "{run:#?}");
    assert_eq!((run.attempts.len(), host.commits_sent()), (2, 1));
    assert!(run.attempts[0].revoked);
    assert_eq!(host.device.ratio(POOL, WEB1), Some(5));
}

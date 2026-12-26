// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The parent owns the synthetic device. Original and later coordinators
//! start as separate processes and open the same on-disk journal.

use super::*;
use bigip_execution::{FileStore, RunState, Store, run_id};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const TEST: &str =
    "competing_writer::a_later_do_writer_settles_and_the_reopened_original_preview_is_stale";
const ROLE: &str = "BIGIP_TEST_DO_WRITER_ROLE";
const DIRECTORY: &str = "BIGIP_TEST_DO_WRITER_DIRECTORY";
const EXCHANGE: &str = "DO-FIXTURE ";
const ORIGINAL: &str = "do-original-writer";
const LATER: &str = "do-later-writer";

#[derive(Deserialize, Serialize)]
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

#[derive(Deserialize, Serialize)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    cancel: bool,
}

#[derive(Default)]
struct ParentExchange(Mutex<()>);

impl HttpExchange for ParentExchange {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let _exchange = self.0.lock().unwrap();
        call.check()?;
        let request = Request {
            method: request.method.clone(),
            path: request.path.clone(),
            headers: request.headers.clone(),
            body: request.body.clone(),
        };
        // Use the child's pipes so the synthetic device does not need a socket.
        println!("{EXCHANGE}{}", serde_json::to_string(&request).unwrap());
        std::io::stdout().flush().unwrap();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        let reply: Reply = serde_json::from_str(&line).expect("reply from the synthetic device");
        if reply.cancel {
            call.cancel();
        }
        Ok(HttpReply {
            status: reply.status,
            headers: reply.headers,
            body: reply.body,
        })
    }

    fn protects_secrets(&self) -> bool {
        true
    }
}

fn run_writer(role: &str, directory: &Path, exchange: &DeploymentExchange) {
    let binary = std::env::current_exe().unwrap();
    let mut child = Command::new(binary)
        .args(["--exact", TEST, "--nocapture", "--quiet"])
        .env(ROLE, role)
        .env(DIRECTORY, directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let mut task_and_mutation_requests = Vec::new();
    for line in output.lines() {
        let line = line.unwrap();
        let Some(payload) = line.strip_prefix(EXCHANGE) else {
            // The test runner writes its usual status to the same pipe.
            continue;
        };
        let request: Request = serde_json::from_str(payload).unwrap();
        if request.method != "GET" || request.path == TASK {
            task_and_mutation_requests.push((request.method.clone(), request.path.clone()));
        }
        let call = Call::new();
        let reply = exchange
            .exchange(
                &call,
                &HttpRequest {
                    method: request.method,
                    path: request.path,
                    headers: request.headers,
                    body: request.body,
                },
            )
            .unwrap();
        let reply = Reply {
            status: reply.status,
            headers: reply.headers,
            body: reply.body,
            cancel: call.check().is_err(),
        };
        serde_json::to_writer(&mut input, &reply).unwrap();
        writeln!(input).unwrap();
        input.flush().unwrap();
    }
    assert!(child.wait().unwrap().success(), "{role} coordinator failed");

    let actual = task_and_mutation_requests
        .iter()
        .map(|(method, path)| (method.as_str(), path.as_str()))
        .collect::<Vec<_>>();
    let expected: &[(&str, &str)] = if role == LATER {
        &[("POST", DEPLOY), ("GET", TASK), ("GET", TASK)]
    } else {
        &[]
    };
    assert_eq!(actual, expected, "{role} coordinator");
}

/// A complete baseline after the later writer has settled its task.
fn settled_baseline(document: &Json, observed: &Json) -> Vec<ScriptedReply> {
    let mut replies = vec![
        (
            INFO,
            200,
            json!({"version": "1.49.0", "schemaMinimum": "1.0.0", "schemaCurrent": "1.49.0"}),
        ),
        (
            LATEST,
            200,
            json!({"id": ID, "result": {"status": "OK", "code": 200}, "declaration": document}),
        ),
        (INSPECT, 200, observed.clone()),
        (CONFIG, 200, json!([])),
    ];
    replies.extend(empty_device());
    replies
}

fn document(timezone: &str) -> Json {
    let mut document = declaration(json!({
        "chunk3_ntp": {"class": "NTP", "timezone": timezone}
    }));
    document["async"] = json!(true);
    document
}

fn open(providers: Providers) -> Adaptor {
    let driver = RestDriver::new(Connection::exchange(ParentExchange::default()));
    Adaptor::open([("edge", Driver::from(driver))], providers).unwrap()
}

fn prepare(directory: &Path) {
    let adaptor = open(Providers::journal(&directory.join("journal")).unwrap());
    let device = adaptor.device("edge").unwrap();
    let token = bigip_control::secret::SecretToken::new("do-original-document")
        .unwrap()
        .with_version("v1")
        .unwrap();
    let mut tx = device
        .onboarding_deployment(&document("Europe/London"), token, Some(ORIGINAL))
        .unwrap();
    tx.load(&Call::new()).unwrap();
    let stored = tx.stored();
    // DO binds an ownerless typed intent. Each writer has its own request
    // and immutable document reference, even though they share a journal.
    assert!(stored["owner"].is_null());
    assert_eq!(stored["request_id"], ORIGINAL);
    assert!(!stored.to_string().contains("Europe/London"));
    std::fs::write(directory.join("original-preview.json"), stored.to_string()).unwrap();
}

fn settle_later(directory: &Path) {
    let later = document("Etc/UTC");
    let adaptor = open(
        Providers::journal(&directory.join("journal"))
            .unwrap()
            .secrets(document_resolver(later.clone())),
    );
    let device = adaptor.device("edge").unwrap();
    let mut tx = device
        .onboarding_deployment(&later, document_token(), Some(LATER))
        .unwrap();
    tx.accept_irreversible();
    let call = Call::new();
    let run = tx.submit(&call).unwrap();
    assert_eq!(
        run.outcome(&call).unwrap_err().problem().code,
        "bigip.commit.unknown"
    );
    let later_id = run.id().to_owned();
    assert_eq!(later_id, run_id(LATER));
    drop((run, tx, device, adaptor));

    // Reopen without the protected document. The recorded task must settle.
    let adaptor = open(Providers::journal(&directory.join("journal")).unwrap());
    let store = FileStore::open(&directory.join("journal")).unwrap();
    let pending = store.get(&later_id).unwrap().unwrap();
    assert!(pending.owner.is_none());
    assert!(pending.typed_intent.is_some());
    assert_eq!(pending.request_id, LATER);
    assert_eq!(pending.authority, "edge");
    assert_eq!(pending.state, RunState::InDoubt);
    assert_eq!(pending.attempts.len(), 1);
    let receipt = &pending.attempts[0].receipt.as_ref().unwrap()["onboarding"];
    assert_eq!(receipt["task"], ID);
    assert_eq!(receipt["sent"], true);
    assert!(receipt["device"].is_object());
    assert!(receipt["before"].is_string());
    let run = adaptor.run_for_request(LATER).unwrap();
    assert_eq!(run.id(), later_id);
    let call = Call::new();
    assert!(run.outcome(&call).unwrap().is_committed());
    let settled = store.get(&later_id).unwrap().unwrap();
    assert_eq!(settled.state, RunState::Committed);
    assert_eq!(settled.owner, pending.owner);
    assert_eq!(settled.typed_intent, pending.typed_intent);
    assert_eq!(settled.attempts.len(), 1);
    assert_eq!(settled.attempts[0].id, pending.attempts[0].id);
    assert_eq!(settled.attempts[0].receipt, pending.attempts[0].receipt);
    assert!(!serde_json::to_string(&settled).unwrap().contains("Etc/UTC"));
    let preview = adaptor
        .device("edge")
        .unwrap()
        .onboarding_preview(&call, &document("Europe/London"))
        .unwrap();
    let History::Applied(owned) = preview.previous else {
        panic!("expected the later writer's stored declaration");
    };
    assert_eq!(
        owned[&entry("chunk3_ntp", "NTP")],
        ["timezone".into()].into()
    );
}

fn refuse_original(directory: &Path) {
    let stored = std::fs::read(directory.join("original-preview.json")).unwrap();
    let stored: Json = serde_json::from_slice(&stored).unwrap();
    // Qualification requires a resolver but stale input must not use it.
    let resolver = Arc::new(|_: &bigip_control::secret::SecretLookup| {
        panic!("a stale preview must not resolve its document")
    });
    let adaptor = open(
        Providers::journal(&directory.join("journal"))
            .unwrap()
            .secrets(resolver),
    );
    let device = adaptor.device("edge").unwrap();
    let mut tx = device.restore(&stored).unwrap();
    assert!(tx.owner().is_none());
    assert_eq!(tx.request_id(), ORIGINAL);
    tx.accept_irreversible();
    let error = tx.submit(&Call::new()).unwrap_err();
    assert_eq!(error.problem().class, Class::Stale, "{error:?}");
    assert_eq!(error.problem().code, "bigip.preview.changed");
    assert!(tx.run().is_none());
}

#[test]
#[cfg_attr(not(fixture_do), ignore = "needs the DO deployment")]
fn a_later_do_writer_settles_and_the_reopened_original_preview_is_stale() {
    if let Ok(role) = std::env::var(ROLE) {
        let directory = std::env::var_os(DIRECTORY).unwrap();
        let directory = Path::new(&directory);
        match role.as_str() {
            "prepare" => prepare(directory),
            LATER => settle_later(directory),
            ORIGINAL => refuse_original(directory),
            _ => panic!("unknown DO writer role {role}"),
        }
        return;
    }

    let directory = FixtureDirectory(
        std::env::temp_dir().join(format!("bigip-do-competing-{}", std::process::id())),
    );
    let later = document("Etc/UTC");
    let observed = inspection(json!({"currentNTP": {"class": "NTP", "timezone": "Etc/UTC"}}));
    let mut replies = empty_baseline();
    replies.extend(public_run_replies(&later, &observed));
    // Each restored submit loads and requalifies the saved preview.
    replies.extend((0..4).flat_map(|_| settled_baseline(&later, &observed)));
    let exchange = deployment_exchange(replies, false, later);

    run_writer("prepare", &directory.0, &exchange);
    let store = FileStore::open(&directory.0.join("journal")).unwrap();
    assert!(store.all().unwrap().is_empty());
    assert_eq!(exchange.posts.load(SeqCst), 0);
    run_writer(LATER, &directory.0, &exchange);
    let settled = store.get(&run_id(LATER)).unwrap().unwrap();
    assert_eq!(settled.state, RunState::Committed);
    assert_eq!(store.all().unwrap(), vec![settled.clone()]);

    for _ in 0..2 {
        run_writer(ORIGINAL, &directory.0, &exchange);
        assert!(store.get(&run_id(ORIGINAL)).unwrap().is_none());
        assert_eq!(store.all().unwrap(), vec![settled.clone()]);
    }
    assert_eq!(exchange.posts.load(SeqCst), 1);
    assert_eq!(exchange.task_reads.load(SeqCst), 2);
    assert!(exchange.reads.0.lock().unwrap().is_empty());
}

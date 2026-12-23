// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod unproven;

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bigip_adaptor::{
    codec::rest::RestCodec,
    port::{Outcome, Receipt, Recorder, Transactions},
};
use bigip_control::baseline::extensions::{Action, PackageId};
use bigip_control::blocking::{Adaptor, Device, Drivers, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::files::Digest;
use bigip_control::transport::Connection;
use bigip_control::{Call, Change, Class, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const TASKS: &str = "/mgmt/shared/iapp/package-management-tasks";
const QUERY: &str =
    "/mgmt/shared/iapp/package-management-tasks/96167cfe-de71-4ef8-93e5-5171510a4d31";
const MUTATION: &str =
    "/mgmt/shared/iapp/package-management-tasks/53bb5df0-7d55-466f-89ae-c248d1bc0106";
const QUERY_ID: &str = "96167cfe-de71-4ef8-93e5-5171510a4d31";
const MUTATION_ID: &str = "53bb5df0-7d55-466f-89ae-c248d1bc0106";
const PACKAGE: &str = "example-worker-1.2.0-0001.noarch";
const PREVIOUS: &str = "example-worker-1.1.0-0001.noarch";
const DOWNLOADS: &str = "/var/config/rest/downloads";
const BLOCKS: &str = "/mgmt/shared/iapp/blocks";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    LostReply,
    WrongTask,
    NoEffect,
    RunningOnce,
    /// The caller cancels while the task runs.
    Interrupted,
    RetainPredecessor,
    /// Another writer changes the private copy after the send, and puts the
    /// same bytes back.
    RewriteCopy,
    /// Another writer replaces the upload after the send.
    ReplaceUpload,
    /// The device has no shell for the account.
    NoShell,
}

struct State {
    installed: bool,
    previous_installed: bool,
    fault: Fault,
    mutation_reads: usize,
    mutation: Option<&'static str>,
    mutation_posts: usize,
    inventory_posts: usize,
    staged: Option<&'static [u8]>,
    custody_runs: usize,
    /// The scratch folder that stands for the uploads of the device.
    downloads: PathBuf,
    blocks: Json,
    member: &'static str,
    build: &'static str,
}

impl State {
    fn version_reply(&self) -> HttpReply {
        reply(
            200,
            &json!({
                "entries": {"version": {"nestedStats": {"entries": {
                    "Version": {"description": "21.1.0.4"},
                    "Build": {"description": self.build}
                }}}}
            }),
        )
    }

    fn inventory_reply(&self) -> HttpReply {
        let mut entries = Vec::new();
        if self.installed {
            entries.push(
                json!({"name": "example-worker", "version": "1.2.0", "release": "0001",
                            "arch": "noarch", "packageName": PACKAGE, "tags": ["IAPP"]}),
            );
        }
        if self.previous_installed {
            entries.push(
                json!({"name": "example-worker", "version": "1.1.0", "release": "0001",
                            "arch": "noarch", "packageName": PREVIOUS, "tags": ["IAPP"]}),
            );
        }
        reply(
            200,
            &json!({"operation": "QUERY", "id": QUERY_ID, "status": "FINISHED", "queryResponse": entries}),
        )
    }

    /// Runs the real script on the scratch folder, so the test covers its guards.
    fn shell(&mut self, request: &HttpRequest) -> HttpReply {
        let body: Json = serde_json::from_slice(&request.body).unwrap();
        self.custody_runs += 1;
        if self.fault == Fault::NoShell {
            return reply(
                403,
                &json!({"code": 403, "message": "Authorization failed: private-fixture-value"}),
            );
        }
        let upload = self.downloads.join(format!("{PACKAGE}.rpm"));
        match self.staged {
            Some(bytes) => std::fs::write(&upload, bytes).unwrap(),
            None => drop(std::fs::remove_file(&upload)),
        }
        let script = body["utilCmdArgs"]
            .as_str()
            .unwrap()
            .strip_prefix("-c \"")
            .and_then(|script| script.strip_suffix('"'))
            .unwrap()
            .replace("\\\"", "\"")
            .replace(r"\\", r"\")
            .replace(DOWNLOADS, self.downloads.to_str().unwrap());
        let out = Command::new("bash").args(["-c", &script]).output().unwrap();
        reply(
            200,
            &json!({
                "kind": "tm:util:bash:runstate",
                "commandResult": String::from_utf8(out.stdout).unwrap()
            }),
        )
    }

    fn copy(&self) -> PathBuf {
        self.downloads.join(format!(
            "bigip-control-{}/{PACKAGE}.rpm",
            Digest::of(b"staged rpm")
        ))
    }

    /// What another writer does between the send and the end of the task.
    fn interfere(&mut self) {
        match self.fault {
            Fault::RewriteCopy => {
                let copy = self.copy();
                std::fs::remove_file(&copy).unwrap();
                std::fs::write(&copy, b"other rpm").unwrap();
                std::fs::write(&copy, b"staged rpm").unwrap();
            }
            Fault::ReplaceUpload => self.staged = Some(b"other rpm"),
            _ => {}
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.downloads);
    }
}

fn scratch() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("bigip-rpm-{}-{next}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    path
}

struct Exchange(Mutex<State>);

fn reply(status: u16, body: &Json) -> HttpReply {
    HttpReply {
        status,
        headers: vec![],
        body: serde_json::to_vec(body).unwrap(),
    }
}

impl HttpExchange for Exchange {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let mut state = self.0.lock().unwrap();
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/mgmt/tm/sys/version") => Ok(state.version_reply()),
            ("GET", "/mgmt/tm/cm/device") => Ok(reply(
                200,
                &json!({
                    "items": [{"selfDevice": "true", "machineId": state.member}]
                }),
            )),
            ("POST", "/mgmt/tm/util/bash") => Ok(state.shell(request)),
            ("GET", BLOCKS) => Ok(reply(200, &state.blocks)),
            ("POST", TASKS) => {
                let body: Json = serde_json::from_slice(&request.body).unwrap();
                let installing = body["operation"] == "INSTALL";
                match body["operation"].as_str() {
                    Some("QUERY") => {
                        assert_eq!(body, json!({"operation": "QUERY"}));
                        state.inventory_posts += 1;
                        return Ok(reply(
                            200,
                            &json!({
                                "operation": "QUERY", "id": QUERY_ID, "status": "CREATED",
                                "selfLink": "https://other.invalid/foreign-task"
                            }),
                        ));
                    }
                    Some("INSTALL") => assert_eq!(
                        body,
                        json!({
                            "operation": "INSTALL",
                            "packageFilePath": format!(
                                "{DOWNLOADS}/bigip-control-{}/{PACKAGE}.rpm",
                                Digest::of(b"staged rpm")
                            )
                        }),
                    ),
                    Some("UNINSTALL") => {
                        assert_eq!(
                            body,
                            json!({"operation": "UNINSTALL", "packageName": PACKAGE})
                        );
                    }
                    _ => panic!("unexpected package operation"),
                }
                let operation = if installing { "INSTALL" } else { "UNINSTALL" };
                state.mutation = Some(operation);
                state.mutation_posts += 1;
                state.interfere();
                if state.fault != Fault::NoEffect {
                    state.installed = installing;
                    if installing && state.fault != Fault::RetainPredecessor {
                        state.previous_installed = false;
                    }
                }
                if state.fault == Fault::LostReply {
                    return Err(bigip_transport::lost_reply(
                        "connection closed after the package submission",
                    ));
                }
                Ok(reply(
                    200,
                    &json!({"operation": operation, "id": MUTATION_ID, "status": "CREATED"}),
                ))
            }
            ("GET", QUERY) => Ok(state.inventory_reply()),
            ("GET", MUTATION) => {
                state.mutation_reads += 1;
                let id = if state.fault == Fault::WrongTask {
                    QUERY_ID
                } else {
                    MUTATION_ID
                };
                let running = matches!(state.fault, Fault::RunningOnce | Fault::Interrupted);
                let status = if running && state.mutation_reads == 1 {
                    if state.fault == Fault::Interrupted {
                        call.cancel();
                    }
                    "STARTED"
                } else {
                    "FINISHED"
                };
                Ok(reply(
                    200,
                    &json!({"operation": state.mutation, "id": id, "status": status, "packageName": PACKAGE}),
                ))
            }
            other => panic!("unexpected LX request: {other:?}"),
        }
    }
}

fn fixture(installed: bool, fault: Fault) -> (Device, Arc<Exchange>) {
    let exchange = Arc::new(Exchange(Mutex::new(State {
        installed,
        previous_installed: false,
        fault,
        mutation_reads: 0,
        mutation: None,
        mutation_posts: 0,
        inventory_posts: 0,
        staged: Some(b"staged rpm"),
        custody_runs: 0,
        downloads: scratch(),
        blocks: json!({"items": []}),
        member: "local",
        build: "0.0.3",
    })));
    let driver = RestDriver::new(Connection::exchange(Arc::clone(&exchange)));
    let adaptor = Adaptor::open([("edge", Drivers::from(driver))], Providers::in_memory()).unwrap();
    (adaptor.device("edge").unwrap(), exchange)
}

fn id() -> PackageId {
    PackageId::parse(PACKAGE).unwrap()
}

#[derive(Default)]
struct Receipts(Mutex<Vec<Receipt>>);

impl Recorder for Receipts {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        self.0.lock().unwrap().push(receipt.clone());
        Ok(())
    }
}

#[test]
fn queries_installed_versions_and_qualifies_a_device_scoped_package_preview() {
    let (device, exchange) = fixture(true, Fault::None);
    let call = Call::new();
    let packages = device.extension_packages(&call).unwrap();
    assert_eq!(packages[0].package_name, id());
    assert_eq!(packages[0].version, "1.2.0");
    assert!(PackageId::parse("../worker-1.0-1.noarch").is_err());
    assert!(PackageId::parse("worker-1.0-1.noarch.rpm").is_err());

    let mut removal = device.extension_package(&Action::Uninstall(id()), Some("remove-extension"));
    removal.load(&call).unwrap();
    let preview = removal.preview();
    unproven::check(&preview);
    assert_eq!(preview.units[0].writes, ["device.extension-packages"]);
    assert!(preview.units_for_execution()[0].device_wide());
    assert_eq!(preview.inverse()[0].change, Change::Irreversible);
    removal.accept_irreversible();
    let error = removal.submit(&call).unwrap_err();
    assert_eq!(error.problem().code, "bigip.qualify.capability");
    assert_eq!(exchange.0.lock().unwrap().mutation_posts, 0);

    let mut installed = device.extension_package(&Action::Install(id()), None);
    installed.load(&call).unwrap();
    assert_eq!(installed.preview().units, []);
}

#[test]
fn exact_install_and_uninstall_use_task_and_fresh_inventory() {
    let upgrade = Action::upgrade(PREVIOUS, PACKAGE).unwrap();
    for (action, old, fault) in [
        (Action::Install(id()), false, Fault::Interrupted),
        (Action::Install(id()), false, Fault::RunningOnce),
        (upgrade, false, Fault::RunningOnce),
        (Action::Uninstall(id()), true, Fault::None),
    ] {
        let call = Call::new();
        let (device, exchange) = fixture(old, fault);
        exchange.0.lock().unwrap().previous_installed = matches!(action, Action::Upgrade { .. });
        let mut transaction = if old {
            exchange.0.lock().unwrap().staged = None;
            device.extension_package(&action, None)
        } else {
            device
                .extension_package_with_digest(&action, &Digest::of(b"staged rpm"), None)
                .unwrap()
        };
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        let submitted = codec.submit(&call, unit, "run", "attempt", &receipts);
        if fault == Fault::Interrupted {
            assert!(
                matches!(submitted, Outcome::InDoubt { .. }),
                "{submitted:?}"
            );
        } else {
            assert!(
                matches!(submitted, Outcome::Committed { .. }),
                "{submitted:?}"
            );
        }
        let receipt = receipts.0.lock().unwrap();
        assert!(matches!(
            &receipt[0],
            Receipt::ExtensionPackage {
                sent: true,
                task: None,
                device: Some(_),
                custody
            } if custody.is_some() != old
        ));
        let stored = Receipt::from_json(&receipt[1].to_json()).unwrap();
        let reopened = RestCodec::new(Arc::clone(&exchange));
        let recovered = reopened.resolve(&Call::new(), unit, "run", "attempt", Some(&stored));
        let Outcome::Committed { readback, .. } = recovered else {
            panic!("{recovered:?}");
        };
        assert_eq!(readback.audit.unwrap().source, "iapps-lx-packages");
        let state = exchange.0.lock().unwrap();
        assert_eq!(state.mutation_posts, 1);
        // The copy is checked before the send, and each time the ended task
        // is checked.
        let checks = if fault == Fault::Interrupted { 1 } else { 2 };
        assert_eq!(state.custody_runs, if old { 0 } else { 1 + checks });
        assert_eq!(state.inventory_posts, 2 + checks);
        assert_eq!(state.installed, !old);
    }
}

#[test]
fn never_resends_an_unattributed_or_inconsistent_package_submission() {
    let call = Call::new();
    for fault in [Fault::LostReply, Fault::WrongTask, Fault::NoEffect] {
        let (device, exchange) = fixture(false, fault);
        let mut transaction = device
            .extension_package_with_digest(&Action::Install(id()), &Digest::of(b"staged rpm"), None)
            .unwrap();
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        assert!(matches!(
            codec.submit(&call, unit, "run", "attempt", &receipts),
            Outcome::InDoubt { .. }
        ));
        let receipt =
            Receipt::from_json(&receipts.0.lock().unwrap().last().unwrap().to_json()).unwrap();
        let reopened = RestCodec::new(Arc::clone(&exchange));
        assert!(matches!(
            reopened.resolve(&call, unit, "run", "attempt", Some(&receipt)),
            Outcome::InDoubt { .. }
        ));
        assert_eq!(exchange.0.lock().unwrap().mutation_posts, 1);
    }
}

#[test]
fn recovery_requires_the_original_package_member_and_build() {
    let call = Call::new();
    let (device, exchange) = fixture(false, Fault::Interrupted);
    let mut transaction = device
        .extension_package_with_digest(&Action::Install(id()), &Digest::of(b"staged rpm"), None)
        .unwrap();
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    let unit = &preview.units_for_execution()[0];
    let receipts = Receipts::default();
    let codec = RestCodec::new(Arc::clone(&exchange));
    assert!(matches!(
        codec.submit(&call, unit, "run", "attempt", &receipts),
        Outcome::InDoubt { .. }
    ));
    let call = Call::new();
    let persisted = receipts.0.lock().unwrap().last().unwrap().to_json();
    assert_eq!(
        persisted["extension_package"]["device"],
        json!({
            "member": "machineId:local", "version": "21.1.0.4", "build": "0.0.3"
        })
    );
    let receipt = Receipt::from_json(&persisted).unwrap();
    let mut legacy = persisted;
    legacy["extension_package"]
        .as_object_mut()
        .unwrap()
        .remove("device");
    let legacy = Receipt::from_json(&legacy).unwrap();
    let reopened = RestCodec::new(Arc::clone(&exchange));
    for (member, build, stored) in [
        ("other", "0.0.3", &receipt),
        ("local", "0.0.4", &receipt),
        ("local", "0.0.3", &legacy),
    ] {
        let before = {
            let mut state = exchange.0.lock().unwrap();
            state.member = member;
            state.build = build;
            (state.mutation_reads, state.inventory_posts)
        };
        assert!(matches!(
            reopened.resolve(&call, unit, "run", "attempt", Some(stored)),
            Outcome::InDoubt { .. }
        ));
        let state = exchange.0.lock().unwrap();
        assert_eq!((state.mutation_reads, state.inventory_posts), before);
        assert_eq!(state.mutation_posts, 1);
    }
    assert!(matches!(
        reopened.resolve(&call, unit, "run", "attempt", Some(&receipt)),
        Outcome::Committed { .. }
    ));
    assert_eq!(exchange.0.lock().unwrap().mutation_posts, 1);
}

#[test]
fn a_changed_inventory_stops_the_submission_before_a_mutation_task_exists() {
    let call = Call::new();
    let (device, exchange) = fixture(false, Fault::None);
    let mut transaction = device.extension_package(&Action::Install(id()), None);
    transaction.load(&call).unwrap();
    let preview = transaction.preview();
    exchange.0.lock().unwrap().installed = true;
    let codec = RestCodec::new(Arc::clone(&exchange));
    let result = codec.submit(
        &call,
        &preview.units_for_execution()[0],
        "run",
        "attempt",
        &Receipts::default(),
    );
    assert!(matches!(result, Outcome::NotCommitted { cause, .. } if cause.class == Class::Stale));
    assert_eq!(exchange.0.lock().unwrap().mutation_posts, 0);
}

#[test]
fn install_requires_digest_evidence_before_it_records_a_possible_submission() {
    let call = Call::new();
    let action = Action::Install(id());
    let digest = Digest::of(b"staged rpm");
    for (reviewed, staged, code) in [
        (
            false,
            Some(b"staged rpm".as_slice()),
            "bigip.file.digest-form",
        ),
        (true, Some(b"altered rpm".as_slice()), "bigip.file.digest"),
        (true, None, "bigip.file.shell"),
    ] {
        let (device, exchange) = fixture(false, Fault::None);
        let mut transaction = if reviewed {
            device
                .extension_package_with_digest(&action, &digest, None)
                .unwrap()
        } else {
            device.extension_package(&action, None)
        };
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        assert_eq!(
            preview.to_json().to_string().contains(digest.as_str()),
            reviewed
        );
        exchange.0.lock().unwrap().staged = staged;
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        let outcome = codec.submit(
            &call,
            &preview.units_for_execution()[0],
            "run",
            "attempt",
            &receipts,
        );
        assert!(
            matches!(outcome, Outcome::NotCommitted { ref cause, .. } if cause.code == code),
            "{outcome:?}"
        );
        assert!(receipts.0.lock().unwrap().is_empty());
        let state = exchange.0.lock().unwrap();
        assert_eq!(state.mutation_posts, 0);
        assert_eq!(state.custody_runs, usize::from(reviewed));
        assert!(!state.copy().exists());
    }
}

#[test]
fn upgrade_has_exact_preconditions_and_a_distinct_capability() {
    let (device, exchange) = fixture(false, Fault::None);
    let call = Call::new();
    for invalid in [
        PACKAGE,
        "some-worker-1.1.0-0001.noarch",
        "example-worker-1.1.0-0001.x86_64",
    ] {
        assert!(Action::upgrade(invalid, PACKAGE).is_err());
    }
    let action = Action::upgrade(PREVIOUS, PACKAGE).unwrap();
    let mut tx = device.extension_package(&action, None);
    tx.load(&call).unwrap();
    assert_eq!(tx.preview().blockers[0].code, "bigip.preview.changed");

    exchange.0.lock().unwrap().previous_installed = true;
    let mut install = device.extension_package(&Action::Install(id()), None);
    install.load(&call).unwrap();
    assert_eq!(install.preview().blockers[0].code, "bigip.preview.changed");

    tx.load(&call).unwrap();
    let preview = tx.preview();
    let [unit] = preview.units_for_execution() else {
        panic!("expected one upgrade unit")
    };
    assert_eq!(unit.needs[0].operation, "upgrade");
    let shown = preview.to_json().to_string();
    assert!(shown.contains(PREVIOUS) && shown.contains(PACKAGE));
    tx.accept_irreversible();
    assert_eq!(
        tx.submit(&call).unwrap_err().problem().code,
        "bigip.qualify.capability"
    );
    assert_eq!(exchange.0.lock().unwrap().mutation_posts, 0);
}

#[test]
fn existing_workload_blocks_stop_package_replacement_in_preview_and_before_send() {
    let call = Call::new();
    for action in [
        Action::Uninstall(id()),
        Action::upgrade(PREVIOUS, PACKAGE).unwrap(),
    ] {
        let uninstall = matches!(action, Action::Uninstall(_));
        let (device, exchange) = fixture(uninstall, Fault::None);
        let catalogue = |state| {
            json!({"totalItems": 1, "items": [{
                "id": QUERY_ID, "name": "fixture-workload", "state": state,
                "inputProperties": [{"id": "endpoint", "value": "private-fixture-value"}]
            }]})
        };
        {
            let mut state = exchange.0.lock().unwrap();
            state.previous_installed = !uninstall;
            state.blocks = catalogue("TEMPLATE");
        }
        let mut transaction = if uninstall {
            device.extension_package(&action, None)
        } else {
            device
                .extension_package_with_digest(&action, &Digest::of(b"staged rpm"), None)
                .unwrap()
        };
        transaction.load(&call).unwrap();
        let preview = transaction.preview();
        let [unit] = preview.units_for_execution() else {
            panic!("expected template-only catalogue to permit preview: {preview:?}")
        };
        let codec = RestCodec::new(Arc::clone(&exchange));
        for (blocks, code) in [
            (catalogue("UNBOUND"), "bigip.ownership.other"),
            (catalogue("BOUND"), "bigip.ownership.other"),
            (catalogue("UNKNOWN"), "bigip.ownership.other"),
            (
                json!({"items": [], "nextLink": "https://other.invalid/more"}),
                "bigip.preview.incomplete-baseline",
            ),
        ] {
            exchange.0.lock().unwrap().blocks = blocks;
            let receipts = Receipts::default();
            let outcome = codec.submit(&call, unit, "run", "attempt", &receipts);
            assert!(
                matches!(outcome, Outcome::NotCommitted { ref cause, .. } if cause.code == code),
                "{outcome:?}"
            );
            assert!(receipts.0.lock().unwrap().is_empty());
            transaction.load(&call).unwrap();
            let blocked = transaction.preview();
            assert_eq!(blocked.blockers[0].code, code);
            assert!(
                !blocked
                    .to_json()
                    .to_string()
                    .contains("private-fixture-value")
            );
        }
        assert_eq!(exchange.0.lock().unwrap().mutation_posts, 0);
    }
}

#[test]
fn upgrade_recovery_requires_the_attributed_task_and_replacement_inventory() {
    let action = Action::upgrade(PREVIOUS, PACKAGE).unwrap();
    for (fault, expected) in [
        (Fault::Interrupted, true),
        (Fault::RetainPredecessor, false),
        (Fault::LostReply, false),
    ] {
        let call = Call::new();
        let (device, exchange) = fixture(false, fault);
        exchange.0.lock().unwrap().previous_installed = true;
        let mut tx = device
            .extension_package_with_digest(&action, &Digest::of(b"staged rpm"), None)
            .unwrap();
        tx.load(&call).unwrap();
        let preview = tx.preview();
        let unit = &preview.units_for_execution()[0];
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        assert!(matches!(
            codec.submit(&call, unit, "run", "upgrade", &receipts),
            Outcome::InDoubt { .. }
        ));
        let call = Call::new();
        let last = receipts.0.lock().unwrap().last().unwrap().to_json();
        let receipt = Receipt::from_json(&last).unwrap();
        let reopened = RestCodec::new(Arc::clone(&exchange));
        let outcome = reopened.resolve(&call, unit, "run", "upgrade", Some(&receipt));
        assert_eq!(
            matches!(outcome, Outcome::Committed { .. }),
            expected,
            "{outcome:?}"
        );
        if let Outcome::Committed { readback, .. } = outcome {
            let audit = readback.audit.unwrap();
            assert_eq!(audit.fields[0].path, PREVIOUS);
            assert_eq!(audit.fields[0].current, "absent");
            assert_eq!(audit.fields[1].path, PACKAGE);
            assert_eq!(audit.fields[1].current, "installed");
        }
        assert_eq!(exchange.0.lock().unwrap().mutation_posts, 1);
        tx.load(&call).unwrap();
        if fault == Fault::RetainPredecessor {
            assert_eq!(tx.preview().blockers[0].code, "bigip.preview.changed");
        } else {
            assert_eq!(tx.preview().units, []);
        }
    }
}

fn install_unit(device: &Device) -> bigip_adaptor::port::Unit {
    let mut tx = device
        .extension_package_with_digest(&Action::Install(id()), &Digest::of(b"staged rpm"), None)
        .unwrap();
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    assert!(
        preview.irreversible[0].message.contains(
            "a private copy of the RPM stays in /var/config/rest/downloads/bigip-control-"
        )
    );
    preview.units_for_execution()[0].clone()
}

#[test]
fn a_change_after_the_digest_check_never_settles_as_the_reviewed_bytes() {
    let call = Call::new();
    for (fault, committed) in [(Fault::ReplaceUpload, true), (Fault::RewriteCopy, false)] {
        let (device, exchange) = fixture(false, fault);
        let unit = install_unit(&device);
        let receipts = Receipts::default();
        let codec = RestCodec::new(Arc::clone(&exchange));
        let first = codec.submit(&call, &unit, "run", "attempt", &receipts);
        let receipt =
            Receipt::from_json(&receipts.0.lock().unwrap().last().unwrap().to_json()).unwrap();
        let again = codec.resolve(&call, &unit, "run", "attempt", Some(&receipt));
        for outcome in [first, again] {
            assert_eq!(
                matches!(outcome, Outcome::Committed { .. }),
                committed,
                "{outcome:?}"
            );
            assert_eq!(matches!(outcome, Outcome::InDoubt { .. }), !committed);
        }
        assert_eq!(exchange.0.lock().unwrap().mutation_posts, 1);
    }
}

#[test]
fn an_older_receipt_without_custody_evidence_stays_in_doubt() {
    let call = Call::new();
    let (device, exchange) = fixture(false, Fault::None);
    let unit = install_unit(&device);
    let receipts = Receipts::default();
    let codec = RestCodec::new(Arc::clone(&exchange));
    assert!(matches!(
        codec.submit(&call, &unit, "run", "attempt", &receipts),
        Outcome::Committed { .. }
    ));
    let mut older = receipts.0.lock().unwrap().last().unwrap().to_json();
    older["extension_package"]
        .as_object_mut()
        .unwrap()
        .remove("custody");
    let older = Receipt::from_json(&older).unwrap();
    assert!(matches!(
        codec.resolve(&call, &unit, "run", "attempt", Some(&older)),
        Outcome::InDoubt { .. }
    ));
    assert_eq!(exchange.0.lock().unwrap().mutation_posts, 1);
}

#[cfg(unix)]
#[test]
fn a_private_folder_that_others_can_use_or_a_missing_shell_stops_the_send() {
    use std::os::unix::fs::{DirBuilderExt, symlink};

    let call = Call::new();
    let refused = |exchange: &Arc<Exchange>, unit| {
        let receipts = Receipts::default();
        let outcome =
            RestCodec::new(Arc::clone(exchange)).submit(&call, unit, "run", "attempt", &receipts);
        let Outcome::NotCommitted { cause, .. } = outcome else {
            panic!("{outcome:?}");
        };
        assert!(!format!("{cause:?}").contains("private-fixture-value"));
        assert!(receipts.0.lock().unwrap().is_empty());
        assert_eq!(exchange.0.lock().unwrap().mutation_posts, 0);
        cause
    };
    let (device, exchange) = fixture(false, Fault::None);
    let unit = install_unit(&device);
    let copy = exchange.0.lock().unwrap().copy();
    let folder = copy.parent().unwrap().to_owned();

    std::fs::DirBuilder::new()
        .mode(0o755)
        .create(&folder)
        .unwrap();
    assert_eq!(refused(&exchange, &unit).code, "bigip.file.shell");
    std::fs::remove_dir(&folder).unwrap();
    let elsewhere = folder.with_file_name("elsewhere");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&elsewhere)
        .unwrap();
    symlink(&elsewhere, &folder).unwrap();
    assert_eq!(refused(&exchange, &unit).code, "bigip.file.shell");
    std::fs::remove_file(&folder).unwrap();

    // An earlier copy with other bytes is refused and stays for review.
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&folder)
        .unwrap();
    std::fs::write(&copy, b"other rpm").unwrap();
    assert_eq!(refused(&exchange, &unit).code, "bigip.file.digest");
    assert_eq!(std::fs::read(&copy).unwrap(), b"other rpm");

    let (device, exchange) = fixture(false, Fault::NoShell);
    let unit = install_unit(&device);
    assert_eq!(refused(&exchange, &unit).class, Class::Denied);
}

#[test]
fn a_name_that_looks_like_the_package_is_no_evidence_of_ownership() {
    let (device, exchange) = fixture(true, Fault::None);
    let call = Call::new();
    // The block, its template and its processor all have the name of another
    // package or of this one. The device does not say which RPM owns them.
    for name in ["example-worker", "unrelated-worker"] {
        exchange.0.lock().unwrap().blocks = json!({"items": [
            {"id": QUERY_ID, "name": name, "state": "TEMPLATE"},
            {"id": MUTATION_ID, "name": format!("{name}-instance"), "state": "BOUND",
             "baseReference": {"link": format!("https://localhost{BLOCKS}/{QUERY_ID}")},
             "configProcessorReference": {
                 "link": format!("https://localhost/mgmt/shared/iapp/processors/{name}")
             }}
        ]});
        let mut tx = device.extension_package(&Action::Uninstall(id()), None);
        tx.load(&call).unwrap();
        let blocked = tx.preview().blockers[0].clone();
        assert_eq!(blocked.code, "bigip.ownership.other");
        assert!(blocked.message.contains("cannot be ruled out"));
    }
}

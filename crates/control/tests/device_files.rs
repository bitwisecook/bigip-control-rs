// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::io::{self, Write};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bigip_control::blocking::{Adaptor, CacheOptions, Device, Driver, Providers};
use bigip_control::driver::archive::{Format, Open};
use bigip_control::driver::rest::RestDriver;
use bigip_control::files::{
    Area, Bytes, Carrier, Digest, FileName, FileTransfer, Permit, Verified,
    artefact::{Artefact, ArtefactRef},
};
use bigip_control::secret::{SecretLookup, SecretResolver, SecretToken, SecretValue};
use bigip_control::transport::Connection;
use bigip_control::{Call, Class, Delivery, DeviceIdentity, Problem, Read};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value as Json, json};

const SCF: &[u8] = include_bytes!("../../../fixtures/estate/checkout.scf");

#[derive(Clone, Copy, PartialEq, Eq)]
enum UcsReply {
    Confirm,
    Lost,
    Refused,
    /// The program that packs the UCS stops, as with a socket in a home folder.
    Stopped,
    WrongName,
    PeerChanged,
}

const PASSPHRASE: &str = "fixture value, partitions (x) #1";
/// The passphrase as one word of a command.
const WORD: &str = "\"fixture value, partitions (x) #1\"";
const UCS: &[u8] = b"fixture saved UCS";
const SOCKET: &str = "/home/ops/.gnupg/S.gpg-agent";

struct Disk {
    role: &'static str,
    reads: u32,
    commands: u32,
    saves: u32,
    bytes: Vec<u8>,
    fail_digest: bool,
    forbids_export: bool,
    /// The db variable of FIPS mode.
    fips: &'static str,
    ucs_reply: UcsReply,
    /// The sockets of `gpg-agent` on the device.
    sockets: &'static str,
    verified: bool,
    ucs_downloads: Vec<String>,
}

struct Exchange(Mutex<Disk>);

/// The reply to a write that takes longer than the REST service waits.
fn slow() -> HttpReply {
    HttpReply {
        status: 400,
        headers: vec![],
        body: br#"{"code":400,"message":"remoteSender:192.0.2.1, method:POST "}"#.to_vec(),
    }
}

fn is_whole(request: &HttpRequest) -> bool {
    let range = format!("0-{}/{}", request.body.len() - 1, request.body.len());
    let mut headers = request.headers.iter();
    headers.any(|(key, value)| key == "Content-Range" && *value == range)
}

impl HttpExchange for Exchange {
    fn protects_secrets(&self) -> bool {
        self.0.lock().unwrap().verified
    }

    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, bigip_call::Problem> {
        let mut disk = self.0.lock().unwrap();
        let reply = match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/mgmt/tm/auth/user/fixture-user") => {
                disk.reads += 1;
                json!({"shell": "tmsh", "partitionAccess": [{
                    "name": if disk.role == "admin" { "all-partitions" } else { "tenant-a" },
                    "role": disk.role,
                }]})
            }
            ("GET", "/mgmt/tm/sys/version") => {
                json!({"entries": {"version": {"nestedStats": {"entries": {
                    "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}
                }}}}})
            }
            ("GET", "/mgmt/tm/sys/db/security.fips140.compliance") => {
                json!({"value": disk.fips})
            }
            ("GET", "/mgmt/tm/sys/db/security.commoncriteria") => json!({"value": "false"}),
            ("GET", "/mgmt/tm/cm/device") => {
                json!({"items": [{"selfDevice": true, "machineId": disk.current_peer()}]})
            }
            ("GET", path) if path.starts_with("/mgmt/tm/ltm/pool?") => json!({"items": []}),
            ("GET", "/mgmt/shared/file-transfer/ucs-downloads/checkout.ucs") => {
                return Ok(disk.download_ucs(request));
            }
            ("POST", "/mgmt/tm/sys/ucs") => {
                assert_eq!(
                    serde_json::from_slice::<Json>(&request.body).unwrap(),
                    json!({
                        "command": "save", "name": "checkout.ucs", "options": [{"passphrase": WORD}],
                    })
                );
                disk.saves += 1;
                assert_eq!(disk.saves, 1, "a save must be sent only once");
                match disk.ucs_reply {
                    UcsReply::Lost => {
                        return Err(Problem::new(
                            Class::Unavailable,
                            "bigip.transport.failed",
                            format!("lost {PASSPHRASE}"),
                        )
                        .delivered(Delivery::MaybeDelivered));
                    }
                    UcsReply::Refused | UcsReply::Stopped => {
                        let text = if disk.ucs_reply == UcsReply::Stopped {
                            "UCS saving process failed."
                        } else {
                            "unknown property"
                        };
                        return Ok(HttpReply {
                            status: 400,
                            headers: vec![],
                            body: json!({"code": 400, "message": format!("{WORD} {PASSPHRASE} {text}")})
                                .to_string()
                                .into_bytes(),
                        });
                    }
                    _ => disk.bytes = UCS.to_vec(),
                }
                let name = if disk.ucs_reply == UcsReply::WrongName {
                    "other.ucs"
                } else {
                    "checkout.ucs"
                };
                json!({"kind": "tm:sys:ucs:savestate", "command": "save", "name": name, "options": [{"passphrase": WORD}]})
            }
            ("POST", "/mgmt/tm/sys/config") => {
                disk.saves += 1;
                disk.bytes.clone_from(&request.body);
                if disk.ucs_reply == UcsReply::Refused {
                    return Ok(slow());
                }
                json!({"kind": "tm:sys:config:savestate", "command": "save"})
            }
            ("POST", "/mgmt/tm/util/bash") => {
                disk.commands += 1;
                let body: Json = serde_json::from_slice(&request.body).unwrap();
                let script = body["utilCmdArgs"].as_str().unwrap();
                let (text, exit) = disk.shell(script);
                json!({"kind": "tm:util:bash:runstate", "commandResult": format!("{text}\n__bigip_shell_status={exit}\n")})
            }
            ("POST", "/mgmt/shared/file-transfer/uploads/review.txt") => {
                assert!(is_whole(request));
                disk.bytes.clone_from(&request.body);
                json!({})
            }
            _ => panic!(
                "unexpected fixture request: {} {}",
                request.method, request.path
            ),
        };
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: serde_json::to_vec(&reply).unwrap(),
        })
    }
}

impl Disk {
    fn current_peer(&self) -> &'static str {
        if (self.saves > 0 || !self.ucs_downloads.is_empty())
            && self.ucs_reply == UcsReply::PeerChanged
        {
            "west"
        } else {
            "east"
        }
    }

    fn download_ucs(&mut self, request: &HttpRequest) -> HttpReply {
        let range = request.header_value("Content-Range").unwrap();
        self.ucs_downloads.push(range.to_owned());
        let (span, "0") = range.split_once('/').unwrap() else {
            panic!("expected request range")
        };
        let (start, end) = span.split_once('-').unwrap();
        let start: usize = start.parse().unwrap();
        let end: usize = end.parse().unwrap();
        let part = &self.bytes[start..=end];
        HttpReply {
            status: 200,
            headers: vec![(
                "Content-Range".into(),
                format!("{start}-{end}/{}", self.bytes.len()),
            )],
            body: part.to_vec(),
        }
    }

    fn shell(&mut self, script: &str) -> (String, u32) {
        if script.contains("| base64 -d | tmsh -q") {
            let input = script
                .split("printf %s '")
                .nth(1)
                .unwrap()
                .split('\'')
                .next()
                .unwrap();
            assert_eq!(
                STANDARD.decode(input).unwrap(),
                b"save sys config file checkout.scf no-passphrase\n"
            );
            self.saves += 1;
            self.bytes = SCF.to_vec();
            return (String::new(), 0);
        }
        if script.contains("security.configexport") {
            let value = if self.forbids_export { "false" } else { "true" };
            return (
                format!("sys db security.configexport {{\n    value \"{value}\"\n}}"),
                0,
            );
        }
        if script.contains("list sys db security.") {
            let value = if script.contains("fips140") {
                self.fips
            } else {
                "false"
            };
            return (
                format!("sys db security.mode {{\n    value \"{value}\"\n}}"),
                0,
            );
        }
        if script.contains("[ ! -S ") {
            return (self.sockets.into(), 0);
        }
        if script.contains("[ -e ") {
            let paths = script
                .lines()
                .flat_map(|line| line.split("|| echo ").skip(1));
            let path = |rest: &str| rest.split('\'').nth(1).unwrap().to_owned() + "\n";
            return (paths.map(path).collect(), 0);
        }
        if script
            .contains("rm -f -- '/var/local/scf/checkout.tar' '/var/local/scf/checkout.scf.tar'")
        {
            return (String::new(), 0);
        }
        let path = if script.contains("'/var/config/rest/downloads/review.txt'") {
            "/var/config/rest/downloads/review.txt"
        } else if script.contains("'/var/local/ucs/checkout.ucs'") {
            "/var/local/ucs/checkout.ucs"
        } else {
            assert!(script.contains("'/var/local/scf/checkout.scf'"));
            "/var/local/scf/checkout.scf"
        };
        if script.contains("sha256sum") {
            if self.fail_digest {
                return ("file could not be read".into(), 1);
            }
            let digest = format!("{}  {path}", Digest::of(&self.bytes));
            let output = if script.contains("stat -L -c %s") {
                format!("{}\n{digest}", self.bytes.len())
            } else {
                digest
            };
            (output, 0)
        } else if script.contains("stat -L -c %s") {
            (self.bytes.len().to_string(), 0)
        } else if script.contains("dd if=") {
            (STANDARD.encode(&self.bytes), 0)
        } else if script.contains("rm -f -- ") {
            self.bytes.clear();
            (String::new(), 0)
        } else {
            panic!("unexpected fixture file command: {script}");
        }
    }
}

fn fixture(role: &'static str) -> (Device, Arc<Exchange>) {
    fixture_with(role, true, UcsReply::Confirm, Providers::in_memory())
}

fn fixture_with(
    role: &'static str,
    verified: bool,
    ucs_reply: UcsReply,
    providers: Providers,
) -> (Device, Arc<Exchange>) {
    let disk = Arc::new(Exchange(Mutex::new(Disk {
        role,
        reads: 0,
        commands: 0,
        saves: 0,
        bytes: vec![],
        fail_digest: false,
        forbids_export: false,
        fips: "false",
        ucs_reply,
        sockets: "",
        verified,
        ucs_downloads: Vec::new(),
    })));
    let connection = Connection::exchange(Arc::clone(&disk)).with_account("fixture-user");
    let cache = CacheOptions::new(Duration::from_mins(5));
    let driver = Driver::from(RestDriver::new(connection)).cached(cache);
    let adaptor = Adaptor::open([("edge", driver)], providers).unwrap();
    (adaptor.device("edge").unwrap(), disk)
}

fn snapshot() -> Artefact {
    Artefact::Scf {
        name: FileName::new("checkout.scf").unwrap(),
        passphrase: None,
    }
}

#[test]
fn a_change_of_a_file_and_a_save_empty_the_caches_of_the_device() {
    let (device, _) = fixture("admin");
    let call = Call::new();
    let entries = || {
        let [cache] = device.caches().unwrap()[..] else {
            panic!("one cache")
        };
        assert_eq!(cache.writes, 0);
        cache.entries
    };
    let load = || device.load(&call, Read::kind("ltm/pool")).unwrap();
    let transfer = device.files(&call).unwrap();
    load();
    assert_eq!(entries(), 1);
    let source = b"reviewed file";
    let staged = transfer
        .upload(
            &call,
            &Area::new("upload"),
            &FileName::new("review.txt").unwrap(),
            &mut Bytes::new(source),
            &Digest::of(source),
        )
        .unwrap();
    assert_eq!(entries(), 0);
    load();
    assert_eq!(entries(), 1);
    transfer.remove(&call, &staged.file).unwrap();
    assert_eq!(entries(), 0);
    load();
    device.save_partitions(&call, &["tenant-a"]).unwrap();
    assert_eq!(entries(), 0);
}

#[test]
fn device_stages_by_rest_and_verifies_the_same_file_through_its_shell() {
    let (device, disk) = fixture("admin");
    let call = Call::new();
    let transfer = device.files(&call).unwrap();
    let source = b"reviewed file";
    let digest = Digest::of(source);
    let staged = transfer
        .upload(
            &call,
            &Area::new("upload"),
            &FileName::new("review.txt").unwrap(),
            &mut Bytes::new(source),
            &digest,
        )
        .unwrap();
    assert_eq!(staged.carrier, Carrier::Rest);
    assert_eq!(staged.verified, Verified::Digest);
    assert_eq!(
        transfer.download(&call, &staged.file, 32).unwrap().bytes,
        source
    );
    transfer.remove(&call, &staged.file).unwrap();
    let disk = disk.0.lock().unwrap();
    assert_eq!(disk.reads, 1);
    assert_eq!(disk.bytes.as_slice(), b"");
}

#[test]
fn device_opens_a_verified_snapshot_through_the_qualified_file_session() {
    let (device, disk) = fixture("admin");
    let call = Call::new();
    let transfer = device.files(&call).unwrap();
    let area = transfer.area(&Area::new("scf")).unwrap();
    assert_eq!(area.read, [Carrier::Shell]);
    let ucs = Artefact::Ucs {
        name: FileName::new("checkout.ucs").unwrap(),
        passphrase: None,
    };
    assert_eq!(
        device
            .make_artefact(&call, &ucs, false)
            .unwrap_err()
            .problem()
            .code,
        "bigip.artefact.save"
    );
    assert_eq!(disk.0.lock().unwrap().commands, 0);
    let reference = device.make_artefact(&call, &snapshot(), false).unwrap();
    assert_eq!(reference.digest, Digest::of(SCF));
    assert_eq!(reference.size, SCF.len() as u64);
    let archive = device
        .artefact_archive(&call, &reference, reference.size)
        .unwrap();
    let opened = archive
        .open(
            &call,
            Open {
                format: Some(Format::Scf),
                passphrase: None,
            },
        )
        .unwrap();
    assert_eq!(opened.name, "checkout.scf");

    disk.0.lock().unwrap().bytes[0] ^= 1;
    assert_eq!(
        device
            .fetch_artefact(&call, &reference, reference.size)
            .unwrap_err()
            .problem()
            .code,
        "bigip.file.digest"
    );
    let mut invalid = reference.file.clone();
    invalid.path = "/shared/tmp/foreign.scf".into();
    let commands = disk.0.lock().unwrap().commands;
    assert_eq!(
        transfer.remove(&call, &invalid).unwrap_err().code,
        "bigip.file.area"
    );
    assert_eq!(
        transfer.describe(&call, &invalid).unwrap_err().code,
        "bigip.file.area"
    );
    assert_eq!(
        transfer.download(&call, &invalid, 1024).unwrap_err().code,
        "bigip.file.area"
    );
    assert_eq!(disk.0.lock().unwrap().commands, commands);
    transfer.remove(&call, &reference.file).unwrap();
    let disk = disk.0.lock().unwrap();
    assert_eq!(disk.bytes.as_slice(), b"");
    assert_eq!(disk.saves, 1);
    assert_eq!(disk.reads, 1);
}

#[test]
fn device_refuses_unqualified_artefacts_and_does_not_retry_an_unverified_save() {
    let call = Call::new();
    let (device, disk) = fixture("manager");
    let transfer = device.files(&call).unwrap();
    assert_eq!(
        transfer.area(&Area::new("scf")).unwrap().read,
        [] as [Carrier; 0]
    );
    assert_eq!(
        device
            .make_artefact(&call, &snapshot(), false)
            .unwrap_err()
            .problem()
            .code,
        "bigip.access.utility"
    );
    assert_eq!(disk.0.lock().unwrap().commands, 0);

    let (device, disk) = fixture("admin");
    disk.0.lock().unwrap().forbids_export = true;
    let error = device.make_artefact(&call, &snapshot(), false).unwrap_err();
    assert_eq!(error.problem().code, "bigip.artefact.passphrase");
    assert_eq!(disk.0.lock().unwrap().saves, 0);

    let (device, disk) = fixture("admin");
    disk.0.lock().unwrap().fips = "true";
    let error = device.make_artefact(&call, &snapshot(), false).unwrap_err();
    assert_eq!(error.problem().code, "bigip.artefact.unencrypted");
    assert_eq!(disk.0.lock().unwrap().saves, 0);
    let permit = Permit {
        unencrypted_export: true,
        ..Permit::default()
    };
    let made = device.make_artefact(&call, &snapshot(), permit).unwrap();
    assert!(made.unencrypted_export);
    let fetched = device.fetch_artefact(&call, &made, made.size).unwrap();
    assert!(fetched.unencrypted_export);

    let (device, disk) = fixture("admin");
    disk.0.lock().unwrap().fail_digest = true;
    let error = device.make_artefact(&call, &snapshot(), false).unwrap_err();
    assert_eq!(error.problem().code, "bigip.read.failed");
    assert_eq!(error.problem().class, bigip_call::Class::Integrity);
    assert_eq!(error.problem().delivery, bigip_call::Delivery::Answered);
    assert_eq!(
        error.problem().target.as_deref(),
        Some("/var/local/scf/checkout.scf")
    );
    assert!(!error.retryable());
    let disk = disk.0.lock().unwrap();
    assert_eq!(disk.saves, 1);
    assert_eq!(disk.bytes, SCF);
}

#[test]
fn encrypted_ucs_over_rest_requires_approval_and_proves_the_file_after_one_save() {
    let lookups = Arc::new(AtomicUsize::new(0));
    let resolver = |value: &str| -> Arc<dyn SecretResolver> {
        let count = Arc::clone(&lookups);
        let value = value.to_owned();
        Arc::new(move |_: &SecretLookup| {
            count.fetch_add(1, Ordering::Relaxed);
            Ok(Some(SecretValue::from(value.clone())))
        })
    };
    let providers = || Providers::in_memory().secrets(resolver(PASSPHRASE));
    let ucs = Artefact::Ucs {
        name: FileName::new("checkout.ucs").unwrap(),
        passphrase: Some(SecretToken::new("archive-passphrase").unwrap()),
    };
    let call = Call::new();
    for (role, approved, verified, code) in [
        ("manager", true, true, "bigip.access.utility"),
        ("admin", false, true, "bigip.artefact.save"),
        ("admin", true, false, "bigip.secret.not-allowed"),
    ] {
        let (device, exchange) = fixture_with(role, verified, UcsReply::Confirm, providers());
        let error = device.make_artefact(&call, &ucs, approved).unwrap_err();
        assert_eq!(error.problem().code, code);
        assert_eq!(exchange.0.lock().unwrap().saves, 0);
        assert_eq!(lookups.load(Ordering::Relaxed), 0);
    }
    let artefact = "bigip.artefact.passphrase";
    for (value, code) in [
        ("", "bigip.secret.invalid-value"),
        ("fixture\"value", artefact),
        ("fixture'value", artefact),
        ("fixture\\value", artefact),
        ("fixture$value", artefact),
        ("fixture`value", artefact),
        ("fixture\nvalue", artefact),
        ("fixture value ", artefact),
    ] {
        let secrets = Providers::in_memory().secrets(resolver(value));
        let (device, exchange) = fixture_with("admin", true, UcsReply::Confirm, secrets);
        let error = device.make_artefact(&call, &ucs, true).unwrap_err();
        assert_eq!(error.problem().code, code);
        assert_eq!(error.problem().delivery, Delivery::NotSent);
        assert!(!format!("{error:?} {error}").contains("fixture"));
        assert_eq!(exchange.0.lock().unwrap().saves, 0);
    }

    let (device, exchange) = fixture_with("admin", true, UcsReply::Confirm, providers());
    let made = device.make_artefact(&call, &ucs, true).unwrap();
    assert_eq!(made.file.path.as_ref(), "/var/local/ucs/checkout.ucs");
    assert_eq!(made.size, UCS.len() as u64);
    assert_eq!(made.digest, Digest::of(UCS));
    assert_eq!(exchange.0.lock().unwrap().saves, 1);

    for (reply, class, delivery, sockets) in [
        (
            UcsReply::Lost,
            Class::Unavailable,
            Delivery::MaybeDelivered,
            "",
        ),
        (UcsReply::Refused, Class::Refused, Delivery::Answered, ""),
        (UcsReply::Stopped, Class::Refused, Delivery::Answered, ""),
        (
            UcsReply::Stopped,
            Class::Refused,
            Delivery::Answered,
            SOCKET,
        ),
        (
            UcsReply::WrongName,
            Class::Integrity,
            Delivery::Answered,
            "",
        ),
        (
            UcsReply::PeerChanged,
            Class::Integrity,
            Delivery::Answered,
            "",
        ),
    ] {
        let (device, exchange) = fixture_with("admin", true, reply, providers());
        exchange.0.lock().unwrap().sockets = sockets;
        let error = device.make_artefact(&call, &ucs, true).unwrap_err();
        assert_eq!(error.problem().delivery, delivery);
        assert_eq!(error.problem().class, class);
        assert!(!format!("{error:?} {error}").contains("fixture value"));
        let names_the_socket = error.problem().message.contains(SOCKET);
        assert_eq!(names_the_socket, !sockets.is_empty());
        let code = "bigip.artefact.agent-socket";
        assert_eq!(error.problem().code == code, !sockets.is_empty());
        assert!(!error.retryable());
        assert_eq!(exchange.0.lock().unwrap().saves, 1);
    }
}

#[test]
fn a_save_names_its_partitions_and_goes_once() {
    let call = Call::new();
    let (device, exchange) = fixture("admin");
    device
        .save_partitions(&call, &["tenant-b", "tenant-a"])
        .unwrap();
    {
        let disk = exchange.0.lock().unwrap();
        assert_eq!(disk.saves, 1);
        assert_eq!(
            serde_json::from_slice::<Json>(&disk.bytes).unwrap(),
            json!({"command": "save", "options": [{"partitions": "{ tenant-a tenant-b }"}]})
        );
    }

    // A manager of one partition, and calls that name no partition to save.
    for (role, call, partitions, code) in [
        ("admin", Call::new(), &[][..], "bigip.save.partitions"),
        (
            "admin",
            Call::new(),
            &["tenant-a", "Common"],
            "bigip.save.partitions",
        ),
        (
            "manager",
            Call::new(),
            &["tenant-a", "tenant-b"],
            "bigip.access.partition",
        ),
        (
            "admin",
            Call::new().forbid_irreversible(),
            &["tenant-a"],
            "bigip.preview.irreversible",
        ),
    ] {
        let (device, exchange) = fixture(role);
        let error = device.save_partitions(&call, partitions).unwrap_err();
        assert_eq!(error.problem().code, code);
        assert_eq!(exchange.0.lock().unwrap().saves, 0);
    }
    let (device, exchange) = fixture("manager");
    device.save_partitions(&call, &["tenant-a"]).unwrap();
    assert_eq!(exchange.0.lock().unwrap().saves, 1);

    // A slow save goes on after this reply.
    let (device, exchange) = fixture_with("admin", true, UcsReply::Refused, Providers::in_memory());
    let error = device.save_partitions(&call, &["tenant-a"]).unwrap_err();
    assert_eq!(error.problem().delivery, Delivery::MaybeDelivered);
    assert_eq!(exchange.0.lock().unwrap().saves, 1);
}

const UCS_PART: usize = 1_048_576;
const UCS_STREAM_SIZE: usize = 1_048_593;

fn ucs_stream_fixture() -> (Device, Arc<Exchange>, DeviceIdentity, ArtefactRef, Vec<u8>) {
    let (device, wire) = fixture("admin");
    let file = device
        .files(&Call::new())
        .unwrap()
        .file(&Area::new("ucs"), &FileName::new("checkout.ucs").unwrap())
        .unwrap();
    // A synthetic encrypted-format prefix. There is no key or real archive in this fixture.
    let mut bytes = vec![0x11; UCS_STREAM_SIZE];
    bytes[0] = 0x8c;
    wire.0.lock().unwrap().bytes.clone_from(&bytes);
    let identity = DeviceIdentity {
        member: "machineId:east".into(),
        version: "21.1.0.4".into(),
        build: "0.0.3".into(),
    };
    let reference = ArtefactRef {
        file,
        size: UCS_STREAM_SIZE as u64,
        digest: Digest::of(&bytes),
        warnings: vec![],
        unencrypted_export: false,
    };
    (device, wire, identity, reference, bytes)
}

#[derive(Default)]
struct StagedOutput {
    bytes: Vec<u8>,
    chunks: Vec<usize>,
    flushed: bool,
    cancel: Option<Call>,
    refuse: bool,
}

impl Write for StagedOutput {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.refuse {
            return Err(io::Error::other("private output path"));
        }
        self.chunks.push(data.len());
        self.bytes.extend_from_slice(data);
        if let Some(call) = &self.cancel {
            call.cancel();
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushed = true;
        Ok(())
    }
}

#[test]
fn an_encrypted_ucs_streams_in_bounded_parts_before_receiving_a_receipt() {
    let (device, wire, identity, reference, bytes) = ucs_stream_fixture();
    let mut output = StagedOutput::default();
    let verified = device
        .fetch_encrypted_ucs_to(
            &Call::new(),
            &identity,
            &reference,
            reference.size,
            &mut output,
        )
        .unwrap();
    assert_eq!(verified.device, identity);
    assert_eq!(verified.size, 1_048_593);
    assert_eq!(verified.digest, reference.digest);
    assert_eq!(output.bytes, bytes);
    assert_eq!(output.chunks, [UCS_PART, 17]);
    assert!(output.flushed);
    let disk = wire.0.lock().unwrap();
    assert_eq!(disk.ucs_downloads, ["0-1048575/0", "1048576-1048592/0"]);
    assert_eq!((disk.saves, disk.commands), (0, 0));
}

#[test]
fn an_encrypted_ucs_checks_limit_and_member_before_downloading() {
    let (device, wire, mut identity, reference, _) = ucs_stream_fixture();
    let mut output = StagedOutput::default();
    let call = Call::new();
    let too_large = device
        .fetch_encrypted_ucs_to(
            &call,
            &identity,
            &reference,
            reference.size - 1,
            &mut output,
        )
        .unwrap_err();
    assert_eq!(too_large.problem().code, "bigip.file.limit");
    assert_eq!(too_large.problem().delivery, Delivery::NotSent);
    wire.0.lock().unwrap().verified = false;
    let unverified = device
        .fetch_encrypted_ucs_to(&call, &identity, &reference, reference.size, &mut output)
        .unwrap_err();
    assert_eq!(unverified.problem().code, "bigip.secret.not-allowed");
    assert_eq!(unverified.problem().delivery, Delivery::NotSent);
    wire.0.lock().unwrap().verified = true;
    identity.member = "machineId:other".into();
    let wrong_member = device
        .fetch_encrypted_ucs_to(&call, &identity, &reference, reference.size, &mut output)
        .unwrap_err();
    assert_eq!(wrong_member.problem().code, "bigip.device.identity-changed");
    assert_eq!(wire.0.lock().unwrap().ucs_downloads, [] as [String; 0]);
    assert_eq!(output.bytes, [] as [u8; 0]);
    assert!(!output.flushed);
}

#[test]
fn an_encrypted_ucs_refuses_plaintext_before_writing() {
    let (device, wire, identity, reference, _) = ucs_stream_fixture();
    wire.0.lock().unwrap().bytes[0] = b'A';
    let mut output = StagedOutput::default();
    let refused = device
        .fetch_encrypted_ucs_to(
            &Call::new(),
            &identity,
            &reference,
            reference.size,
            &mut output,
        )
        .unwrap_err();
    assert_eq!(refused.problem().code, "bigip.artefact.unencrypted");
    assert_eq!(wire.0.lock().unwrap().ucs_downloads, ["0-1048575/0"]);
    assert_eq!(output.bytes, [] as [u8; 0]);
    assert!(!output.flushed);
}

#[test]
fn a_partial_or_changed_download_has_no_verified_ucs_receipt() {
    for case in ["cancel", "sink", "size", "digest", "peer"] {
        let (device, wire, identity, mut reference, _) = ucs_stream_fixture();
        let call = Call::new();
        let mut output = StagedOutput::default();
        let expected = match case {
            "cancel" => {
                output.cancel = Some(call.clone());
                ("bigip.call.cancelled", UCS_PART, 1)
            }
            "sink" => {
                output.refuse = true;
                ("bigip.file.sink", 0, 1)
            }
            "size" => {
                reference.size += 1;
                ("bigip.file.range", 0, 1)
            }
            "digest" => {
                *wire.0.lock().unwrap().bytes.last_mut().unwrap() = 0xaa;
                ("bigip.file.digest", UCS_STREAM_SIZE, 2)
            }
            "peer" => {
                wire.0.lock().unwrap().ucs_reply = UcsReply::PeerChanged;
                ("bigip.device.identity-changed", UCS_STREAM_SIZE, 2)
            }
            _ => unreachable!("each case is listed above"),
        };
        let refused = device
            .fetch_encrypted_ucs_to(&call, &identity, &reference, reference.size, &mut output)
            .unwrap_err();
        assert_eq!(refused.problem().code, expected.0, "{case}");
        assert_eq!(output.bytes.len(), expected.1, "{case}");
        assert_eq!(
            wire.0.lock().unwrap().ucs_downloads.len(),
            expected.2,
            "{case}"
        );
        assert!(!output.flushed, "{case}");
        assert!(!refused.to_string().contains("private output path"));
    }
}

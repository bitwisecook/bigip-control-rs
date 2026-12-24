// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bigip_call::secret::SecretToken;
use bigip_call::{Call, Class, Problem};
use bigip_secrets::SecretValue;
use bigip_transport::{
    FileCarrier, HttpExchange, HttpReply, HttpRequest, SHELL_PART, ShellCarrier, ShellReply,
    ShellRequest, TmshCarrier, TmshReply, TmshRequest,
};
use sha2::Sha256;

use super::artefact::{self, Artefact};
use super::serve::SourceUrl;
use super::*;
use crate::access::{Access, AccountRef, LoginShell, Partition};

const SOCKET: &str = "/home/u/.gnupg/S.gpg-agent";

/// The files of one fixture device, by path.
#[derive(Default)]
struct Disk {
    /// Also the socket that an encrypted save leaves.
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// The shell drops the last byte of each part it writes.
    corrupt: std::sync::atomic::AtomicBool,
    /// Overrides the initial size to simulate a file changing before the read.
    stat_size: Mutex<Option<usize>>,
    /// The tmsh input that the device got.
    inputs: Mutex<Vec<(String, bool)>>,
    /// The part of a file for one shell command, if not the default.
    part: Option<usize>,
    /// The shell commands, and whether each came as a read.
    shell: Mutex<Vec<(String, bool)>>,
}

#[expect(clippy::unnecessary_wraps, reason = "the form of a carrier reply")]
fn ok(stdout: &str) -> Result<ShellReply, Problem> {
    Ok(ShellReply {
        stdout: stdout.as_bytes().to_vec(),
        stderr: vec![],
        exit: Some(0),
    })
}

fn quoted(command: &str) -> &str {
    command.split('\'').nth(1).unwrap_or_default()
}

impl HttpExchange for Disk {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let header = |name: &str| {
            request
                .headers
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.clone())
        };
        let (route, name) = request.path.rsplit_once('/').unwrap();
        let catalogue = files();
        let area = |routes: for<'a> fn(&'a Files, &'a Area) -> Option<&'a str>| {
            catalogue
                .areas()
                .iter()
                .find(|a| routes(catalogue, &a.area) == Some(route))
                .map(|a| format!("{}/{name}", a.path))
        };
        let range = header("content-range").unwrap();
        let (span, total) = range.split_once('/').unwrap();
        let (start, end) = span.split_once('-').unwrap();
        let (start, end): (usize, usize) = (start.parse().unwrap(), end.parse().unwrap());
        let mut files = self.files.lock().unwrap();
        if request.method == "POST" {
            let path = area(Files::upload_route).unwrap();
            let file = files.entry(path).or_default();
            file.resize(total.parse().unwrap(), 0);
            file[start..=end].copy_from_slice(&request.body);
            return Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: b"{}".to_vec(),
            });
        }
        let Some(file) = area(Files::download_route).and_then(|p| files.get(&p)) else {
            return Ok(HttpReply {
                status: 404,
                headers: vec![],
                body: br#"{"code":404,"message":"absent"}"#.to_vec(),
            });
        };
        let last = end.min(file.len() - 1);
        Ok(HttpReply {
            status: 200,
            headers: vec![(
                "Content-Range".into(),
                format!("{start}-{last}/{}", file.len()),
            )],
            body: file[start..=last].to_vec(),
        })
    }
}

impl FileCarrier for Disk {
    fn put(&self, _call: &Call, path: &str, bytes: &[u8]) -> Result<(), Problem> {
        self.files
            .lock()
            .unwrap()
            .insert(path.into(), bytes.to_vec());
        Ok(())
    }

    fn get(&self, _call: &Call, path: &str, limit: u64) -> Result<Vec<u8>, Problem> {
        let files = self.files.lock().unwrap();
        let file = files
            .get(path)
            .ok_or_else(|| Problem::new(Class::NotFound, "bigip.file.absent", "absent"))?;
        if file.len() as u64 > limit {
            return Err(Problem::new(Class::Invalid, "bigip.file.limit", "large"));
        }
        Ok(file.clone())
    }

    fn remove(&self, _call: &Call, path: &str) -> Result<(), Problem> {
        self.files.lock().unwrap().remove(path);
        Ok(())
    }
}

impl ShellCarrier for Disk {
    fn run(&self, _call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        let entry = (request.command.clone(), false);
        self.shell.lock().unwrap().push(entry);
        self.shell_reply(request)
    }

    fn read(&self, _call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        let entry = (request.command.clone(), true);
        self.shell.lock().unwrap().push(entry);
        self.shell_reply(request)
    }

    fn part_size(&self) -> usize {
        self.part.unwrap_or(SHELL_PART)
    }
}

impl Disk {
    fn shell_reply(&self, request: &ShellRequest) -> Result<ShellReply, Problem> {
        let command = request.command.as_str();
        let path = quoted(command).to_owned();
        let mut files = self.files.lock().unwrap();
        let digest = |bytes: &[u8]| hex::encode(<Sha256 as sha2::Digest>::digest(bytes));
        if command.starts_with("umask 077; : > ") {
            files.insert(path, vec![]);
            ok("")
        } else if command.starts_with("cat >> ") {
            let mut part = request.input.clone().unwrap();
            if self.corrupt.load(std::sync::atomic::Ordering::SeqCst) {
                part.pop();
            }
            files.entry(path).or_default().extend_from_slice(&part);
            ok("")
        } else if command.starts_with("stat -c %s -- ") {
            match files.get(&path) {
                Some(file) if command.contains("sha256sum") => {
                    ok(&format!("{}\n{}  {path}\n", file.len(), digest(file)))
                }
                Some(file) => ok(&format!(
                    "{}\n",
                    self.stat_size.lock().unwrap().unwrap_or(file.len())
                )),
                None => Ok(ShellReply {
                    stdout: vec![],
                    stderr: b"stat: cannot stat".to_vec(),
                    exit: Some(1),
                }),
            }
        } else if command.starts_with("sha256sum -- ") {
            ok(&format!("{}  {path}\n", digest(&files[&path])))
        } else if command.starts_with("dd if=") {
            let skip: usize = command
                .split("skip=")
                .nth(1)
                .and_then(|w| w.split_whitespace().next())
                .unwrap()
                .parse()
                .unwrap();
            let file = &files[&path];
            let start = (skip * self.part_size()).min(file.len());
            let end = (start + self.part_size()).min(file.len());
            assert!(command.contains(&format!("bs={} ", self.part_size())));
            ok(&base64::engine::general_purpose::STANDARD.encode(&file[start..end]))
        } else if command.starts_with("rm -f -- ") {
            for path in command.split('\'').skip(1).step_by(2) {
                files.remove(path);
            }
            ok("")
        } else if command.starts_with("[ -e ") {
            let mut absent = String::new();
            for path in command.split('\'').skip(1).step_by(4) {
                if !files.contains_key(path) {
                    absent.extend([path, "\n"]);
                }
            }
            ok(&absent)
        } else {
            panic!("the fixture shell has no {command}");
        }
    }
}

impl TmshCarrier for Disk {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let Some(input) = request.input.clone() else {
            // This version does not have the db variable of the export.
            return Ok(TmshReply {
                stdout: String::new(),
                stderr: "01020036:3: The requested database variable was not found.".into(),
                exit: Some(1),
            });
        };
        self.inputs
            .lock()
            .unwrap()
            .push((input.clone(), request.secret));
        let mut words = input.split_whitespace();
        let mut files = self.files.lock().unwrap();
        match (words.next(), words.next(), words.next()) {
            (Some("save"), Some("sys"), Some("ucs")) => {
                files.insert(words.next().unwrap().into(), b"ucs archive".to_vec());
                if words.next() == Some("passphrase") {
                    files.insert(SOCKET.into(), vec![]);
                }
            }
            (Some("save"), Some("sys"), Some("config")) => {
                let name = words.nth(1).unwrap();
                files.insert(format!("/var/local/scf/{name}"), b"scf text".to_vec());
                files.insert(format!("/var/local/scf/{name}.tar"), b"files".to_vec());
            }
            (Some("run"), Some("util"), Some("tcpdump")) => {
                let path = input.split("-w ").nth(1).unwrap().split_whitespace().next();
                files.insert(path.unwrap().into(), b"pcap".to_vec());
            }
            _ => {}
        }
        Ok(TmshReply {
            stdout: String::new(),
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

/// A device with the db variable `security.configexport`, on which other
/// programs also write to the error output of a save.
struct Saver {
    disk: Arc<Disk>,
    export: &'static str,
    stderr: &'static str,
    /// Whether the save makes its file, and not only the one beside it.
    makes: bool,
}

impl TmshCarrier for Saver {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        if let Some(command) = &request.command {
            assert_eq!(command, "list sys db security.configexport value");
            return Ok(TmshReply {
                stdout: format!(
                    "sys db security.configexport {{\n    value \"{}\"\n}}\n",
                    self.export
                ),
                stderr: String::new(),
                exit: Some(0),
            });
        }
        let before = self.disk.files.lock().unwrap().clone();
        let reply = TmshCarrier::run(&*self.disk, call, request)?;
        if !self.makes {
            let mut files = self.disk.files.lock().unwrap();
            let tar = |path: &str| {
                std::path::Path::new(path)
                    .extension()
                    .is_some_and(|e| e == "tar")
            };
            files.retain(|path, _| tar(path) || before.contains_key(path));
        }
        Ok(TmshReply {
            stderr: self.stderr.into(),
            ..reply
        })
    }
}

/// tmsh that refuses each input and repeats it.
struct Echo;

impl TmshCarrier for Echo {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let Some(input) = &request.input else {
            return Ok(TmshReply {
                exit: Some(0),
                ..TmshReply::default()
            });
        };
        Ok(TmshReply {
            stdout: String::new(),
            stderr: format!("01070734:3: not valid: {input}"),
            exit: Some(1),
        })
    }
}

fn access(shell: LoginShell, partition: Partition, role: &str) -> Access {
    let account = AccountRef {
        name: "u".into(),
        authority: "lab".into(),
    };
    Access::new(account, shell, BTreeMap::from([(partition, role.into())]))
}

fn admin_bash() -> Access {
    access(LoginShell::Bash, Partition::All, "admin")
}

fn admin_tmsh() -> Access {
    access(LoginShell::Tmsh, Partition::All, "admin")
}

fn manager() -> Access {
    access(LoginShell::Tmsh, Partition::named("P"), "manager")
}

fn every_carrier(disk: &Arc<Disk>, access: &Access) -> Transfer {
    Transfer::new(access)
        .with_rest(disk.clone(), access)
        .with_sftp(disk.clone(), access)
        .with_shell(disk.clone(), access)
}

fn content(size: usize) -> Vec<u8> {
    (0..size).map(|i| u8::try_from(i % 251).unwrap()).collect()
}

fn upload(transfer: &Transfer, area: &str, name: &str, bytes: &[u8]) -> Result<Staged, Problem> {
    transfer.upload(
        &Call::default(),
        &Area::new(area),
        &FileName::new(name).unwrap(),
        &mut Bytes::new(bytes),
        &Digest::of(bytes),
    )
}

#[test]
fn the_catalogue_gives_the_areas_and_the_readers() {
    let files = files();
    assert!(
        files
            .areas()
            .iter()
            .any(|a| a.area.as_str() == "shared-tmp")
    );
    assert_eq!(
        files.upload_route(&Area::new("ucs")),
        Some("/mgmt/shared/file-transfer/ucs-uploads")
    );
    assert_eq!(files.download_route(&Area::new("upload")), None);
    let merge = files.reader("load sys config merge").unwrap();
    assert!(!merge.url);
    assert!(!merge.administrator.contains(&Area::new("upload")));
    let source = files.reader("source-path").unwrap();
    assert!(source.url);
    assert_eq!(source.partition, [Area::new("shared-tmp")]);
}

#[test]
fn each_account_gets_the_carriers_of_its_roles() {
    let disk = Arc::new(Disk::default());
    let by_bash = every_carrier(&disk, &admin_bash());
    let ucs = by_bash.area(&Area::new("ucs")).unwrap();
    assert_eq!(ucs.write, [Carrier::Sftp, Carrier::Rest, Carrier::Shell]);
    // A tmsh login has no SFTP.
    let by_tmsh = every_carrier(&disk, &admin_tmsh());
    let ucs = by_tmsh.area(&Area::new("ucs")).unwrap();
    assert_eq!(ucs.write, [Carrier::Rest, Carrier::Shell]);
    let shared = by_tmsh.area(&Area::new("shared-tmp")).unwrap();
    assert_eq!(shared.write, [Carrier::Shell]);
    // A partition manager can put no file on the device: only a URL.
    let tenant = every_carrier(&disk, &manager());
    assert!(
        tenant
            .areas()
            .iter()
            .all(|a| a.write.is_empty() && !a.remove)
    );
    assert_eq!(tenant.area_for("source-path"), None);
    // The merge reads the SCF folder, which REST cannot write.
    assert_eq!(
        by_tmsh.area_for("load sys config merge").unwrap().area,
        Area::new("scf")
    );
}

#[test]
fn an_upload_checks_the_digest_on_the_device() {
    let disk = Arc::new(Disk::default());
    let call = Call::default();
    let bytes = content(2 * REST_PART + 1000);

    // REST in three parts, verified through the shell.
    let transfer = every_carrier(&disk, &admin_tmsh());
    let staged = upload(&transfer, "ucs", "a.ucs", &bytes).unwrap();
    assert_eq!(staged.carrier, Carrier::Rest);
    assert_eq!(staged.verified, Verified::Digest);
    assert_eq!(staged.file.path.as_ref(), "/var/local/ucs/a.ucs");
    assert_eq!(disk.files.lock().unwrap()["/var/local/ucs/a.ucs"], bytes);
    let fetched = transfer.download(&call, &staged.file, u64::MAX).unwrap();
    assert_eq!(fetched.digest, staged.digest);

    // The shell in parts, and back in parts.
    let small = content(3 * SHELL_PART + 7);
    let staged = upload(&transfer, "shared-tmp", "b.bin", &small).unwrap();
    assert_eq!(staged.carrier, Carrier::Shell);
    let fetched = transfer.download(&call, &staged.file, u64::MAX).unwrap();
    assert_eq!(fetched.bytes, small);
    let refused = transfer.download(&call, &staged.file, 10).unwrap_err();
    assert_eq!(refused.code, "bigip.file.limit");

    // SFTP for a bash login.
    let by_bash = every_carrier(&disk, &admin_bash());
    let staged = upload(&by_bash, "shared-tmp", "c.bin", &small).unwrap();
    assert_eq!(staged.carrier, Carrier::Sftp);
    assert_eq!(staged.verified, Verified::Digest);
    by_bash.remove(&call, &staged.file).unwrap();
    assert!(!disk.files.lock().unwrap().contains_key("/shared/tmp/c.bin"));
}

#[test]
fn a_rest_download_rejects_a_changed_total_between_parts() {
    struct Parts(Mutex<std::collections::VecDeque<(String, HttpReply)>>);

    impl HttpExchange for Parts {
        fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let (range, reply) = self.0.lock().unwrap().pop_front().expect("extra request");
            assert_eq!(request.method, "GET");
            assert_eq!(
                request.path,
                "/mgmt/shared/file-transfer/ucs-downloads/snapshot.ucs"
            );
            assert_eq!(request.headers, [("Content-Range".into(), range)]);
            Ok(reply)
        }
    }

    let initial = REST_PART + 8;
    for (changed, limit, code, class) in [
        (REST_PART + 4, initial, "bigip.file.range", Class::Integrity),
        (
            REST_PART + 16,
            REST_PART + 16,
            "bigip.file.range",
            Class::Integrity,
        ),
        (REST_PART + 16, initial, "bigip.file.limit", Class::Invalid),
    ] {
        let part = |start, end, total| HttpReply {
            status: 200,
            headers: vec![("Content-Range".into(), format!("{start}-{end}/{total}"))],
            body: vec![0; end - start + 1],
        };
        let parts = Arc::new(Parts(Mutex::new(
            [
                (
                    format!("0-{}/0", REST_PART - 1),
                    part(0, REST_PART - 1, initial),
                ),
                (
                    format!("{REST_PART}-{}/0", 2 * REST_PART - 1),
                    part(REST_PART, changed - 1, changed),
                ),
            ]
            .into(),
        )));
        let access = admin_tmsh();
        let transfer = Transfer::new(&access).with_rest(parts.clone(), &access);
        let file = transfer
            .file(&Area::new("ucs"), &FileName::new("snapshot.ucs").unwrap())
            .unwrap();
        let result = transfer.download(&Call::default(), &file, limit as u64);
        let Err(refused) = result else {
            panic!("a download that changed size returned a file and digest");
        };
        assert_eq!(
            refused.code, code,
            "total changed to {changed}, limit {limit}"
        );
        assert_eq!(refused.class, class);
        assert_eq!(refused.delivery, Delivery::Answered);
        assert!(parts.0.lock().unwrap().is_empty());
    }
}

#[test]
fn a_shell_download_rejects_growth_after_reading_the_size() {
    let disk = Arc::new(Disk::default());
    let transfer = every_carrier(&disk, &admin_tmsh());
    let staged = upload(&transfer, "shared-tmp", "grew.bin", &content(12)).unwrap();
    assert_eq!(staged.carrier, Carrier::Shell);
    *disk.stat_size.lock().unwrap() = Some(10);

    let refused = transfer
        .download(&Call::default(), &staged.file, 10)
        .unwrap_err();
    assert_eq!(refused.code, "bigip.file.range");
}

#[test]
fn an_upload_without_a_digest_on_the_device_is_not_verified() {
    let disk = Arc::new(Disk::default());
    let access = admin_tmsh();
    let rest_only = Transfer::new(&access).with_rest(disk.clone(), &access);
    let staged = upload(&rest_only, "bulk", "d.json", b"{}").unwrap();
    assert_eq!(staged.verified, Verified::NotVerified);
    let refused = rest_only
        .remove(&Call::default(), &staged.file)
        .unwrap_err();
    assert_eq!(refused.code, "bigip.file.remove");
    assert_eq!(refused.class, Class::Denied);
}

#[test]
fn a_wrong_source_or_a_wrong_copy_leaves_no_file() {
    let disk = Arc::new(Disk::default());
    let transfer = every_carrier(&disk, &admin_tmsh());
    let bytes = content(100);
    let refused = transfer
        .upload(
            &Call::default(),
            &Area::new("shared-tmp"),
            &FileName::new("e.bin").unwrap(),
            &mut Bytes::new(&bytes),
            &Digest::of(b"other"),
        )
        .unwrap_err();
    assert_eq!(refused.code, "bigip.file.source");
    assert!(disk.files.lock().unwrap().is_empty());

    disk.corrupt
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let refused = upload(&transfer, "shared-tmp", "e.bin", &bytes).unwrap_err();
    assert_eq!(refused.code, "bigip.file.digest");
    assert_eq!(refused.class, Class::Integrity);
    assert!(disk.files.lock().unwrap().is_empty(), "the copy is removed");
}

#[test]
fn a_partition_role_has_no_carrier() {
    let disk = Arc::new(Disk::default());
    let tenant = every_carrier(&disk, &manager());
    let refused = upload(&tenant, "shared-tmp", "f.txt", b"x").unwrap_err();
    assert_eq!(refused.code, "bigip.file.carrier");
    assert_eq!(refused.class, Class::Denied);
    assert!(!refused.retryable());
}

#[test]
fn a_file_name_never_names_a_folder() {
    for name in ["", "../x", ".hidden", "-x", "a/b", "a b", &"x".repeat(129)] {
        assert_eq!(FileName::new(name).unwrap_err().code, "bigip.file.name");
    }
    assert!(FileName::new("ctrl-rs_1.ucs").is_ok());
    assert!(Digest::from_hex("zz").is_err());
}

#[test]
fn an_artefact_states_its_command_and_its_limits() {
    let name = |n: &str| FileName::new(n).unwrap();
    let ucs = Artefact::Ucs {
        name: name("a"),
        passphrase: None,
    };
    assert_eq!(ucs.plan().unwrap_err().code, "bigip.artefact.name");
    let ucs = Artefact::Ucs {
        name: name("a.ucs"),
        passphrase: None,
    };
    let plan = ucs.plan().unwrap();
    assert!(plan.saves);
    assert_eq!(plan.command, "save sys ucs /var/local/ucs/a.ucs");
    let scf = Artefact::Scf {
        name: name("s"),
        passphrase: None,
    };
    assert_eq!(
        scf.plan().unwrap().command,
        "save sys config file s no-passphrase"
    );
    let scf = Artefact::Scf {
        name: name("s"),
        passphrase: Some(SecretToken::new("scf-pass").unwrap()),
    };
    let refused = scf.plan().unwrap_err();
    assert_eq!(refused.code, "bigip.artefact.passphrase");
    assert!(refused.message.contains("use the UCS"));
    let capture = |count, filter: &str| Artefact::Capture {
        name: name("p.pcap"),
        interface: "0.0".into(),
        count,
        snaplen: 128,
        seconds: 10,
        filter: Some(filter.into()),
    };
    assert_eq!(
        capture(0, "port 443").plan().unwrap_err().code,
        "bigip.artefact.limits"
    );
    for filter in ["port 443; rm -rf /", "-w /shared/x", "port 1 -w /shared/x"] {
        let refused = capture(10, filter).plan().unwrap_err();
        assert_eq!(refused.code, "bigip.artefact.filter");
    }
    for interface in ["", "-w", "0.0 -w /shared/x"] {
        let Artefact::Capture { name, .. } = capture(10, "port 443") else {
            unreachable!()
        };
        let capture = Artefact::Capture {
            name,
            interface: interface.into(),
            count: 10,
            snaplen: 128,
            seconds: 10,
            filter: None,
        };
        assert_eq!(capture.plan().unwrap_err().code, "bigip.artefact.filter");
    }
    assert_eq!(
        capture(10, "host 192.0.2.5 and port 443")
            .plan()
            .unwrap()
            .command,
        "run util tcpdump -i 0.0 -c 10 -s 128 -G 10 -W 1 -w /shared/tmp/p.pcap \"host 192.0.2.5 and port 443\""
    );
}

#[test]
fn an_artefact_gives_its_file_size_and_digest() {
    let disk = Arc::new(Disk::default());
    let call = Call::default();
    let admin = admin_tmsh();
    let transfer = every_carrier(&disk, &admin);
    let ucs = Artefact::Ucs {
        name: FileName::new("b.ucs").unwrap(),
        passphrase: None,
    };
    let run = |artefact: &Artefact, access: &Access, permit: bool| {
        artefact::make(
            &call,
            artefact,
            disk.clone(),
            &transfer,
            access,
            None,
            permit,
        )
    };
    assert_eq!(
        run(&ucs, &admin, false).unwrap_err().code,
        "bigip.artefact.save"
    );
    assert!(disk.inputs.lock().unwrap().is_empty(), "nothing is sent");
    assert_eq!(
        run(&ucs, &manager(), true).unwrap_err().code,
        "bigip.access.utility"
    );
    let made = run(&ucs, &admin, true).unwrap();
    assert_eq!(made.file.path.as_ref(), "/var/local/ucs/b.ucs");
    assert_eq!(made.size, 11);
    assert_eq!(made.digest, Digest::of(b"ucs archive"));
    let fetched = artefact::fetch(&call, &transfer, &made, 1024).unwrap();
    assert_eq!(fetched.bytes, b"ucs archive");
    transfer.remove(&call, &made.file).unwrap();
}

#[test]
fn a_passphrase_goes_only_in_the_input_and_never_shows() {
    let disk = Arc::new(Disk::default());
    let call = Call::default();
    let admin = admin_tmsh();
    let transfer = every_carrier(&disk, &admin);
    let ucs = |name: &str| Artefact::Ucs {
        name: FileName::new(name).unwrap(),
        passphrase: Some(SecretToken::new("ucs-pass").unwrap()),
    };
    let resolver = |_: &bigip_call::secret::SecretLookup| {
        Ok::<_, bigip_secrets::ResolverError>(Some(SecretValue::from(String::from("dummy pass"))))
    };
    let made = artefact::make(
        &call,
        &ucs("c.ucs"),
        disk.clone(),
        &transfer,
        &admin,
        Some(&resolver),
        true,
    )
    .unwrap();
    assert_eq!(made.file.path.as_ref(), "/var/local/ucs/c.ucs");
    // A file that was beside an SCF stays.
    let names = |disk: &Disk| {
        disk.files
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&disk), ["/var/local/ucs/c.ucs"]);
    let mine = "/var/local/scf/mine.scf.tar";
    disk.files.lock().unwrap().insert(mine.into(), vec![]);
    let scf = Artefact::Scf {
        name: FileName::new("mine.scf").unwrap(),
        passphrase: None,
    };
    let sent = disk.inputs.lock().unwrap().len();
    let taken =
        artefact::make(&call, &scf, disk.clone(), &transfer, &admin, None, false).unwrap_err();
    assert_eq!(taken.code, "bigip.artefact.exists");
    assert_eq!(taken.target.as_deref(), Some(mine));
    assert_eq!(disk.inputs.lock().unwrap().len(), sent);
    assert_eq!(names(&disk), [mine, "/var/local/ucs/c.ucs"]);
    disk.files.lock().unwrap().clear();
    let (input, secret) = disk.inputs.lock().unwrap()[0].clone();
    assert_eq!(
        input,
        "save sys ucs /var/local/ucs/c.ucs passphrase \"dummy pass\"\n"
    );
    assert!(secret);

    // A line break would start a second command, and the device refuses the
    // other characters.
    for text in ["a\nb", "a'b", "a\"b", "a$b", "a\\b", "a`b", " ab", "ab "] {
        let broken = |_: &bigip_call::secret::SecretLookup| {
            Ok::<_, bigip_secrets::ResolverError>(Some(SecretValue::from(String::from(text))))
        };
        let refused = artefact::make(
            &call,
            &ucs("two.ucs"),
            disk.clone(),
            &transfer,
            &admin,
            Some(&broken),
            true,
        )
        .unwrap_err();
        assert_eq!(refused.code, "bigip.artefact.passphrase");
        assert!(!format!("{refused:?}").contains(text));
        assert_eq!(disk.inputs.lock().unwrap().len(), sent);
    }
    let shell = ShellRequest::new("tmsh -q").input("dummy pass").secret();
    assert_eq!(
        format!("{shell:?}"),
        "ShellRequest { command: \"tmsh -q\", secret: true, .. }"
    );
    // A refusal that repeats the line does not show the passphrase.
    let refusing = |artefact: &Artefact| {
        let carrier = Arc::new(Echo);
        let resolver = Some(&resolver as &dyn bigip_secrets::SecretResolver);
        artefact::make(&call, artefact, carrier, &transfer, &admin, resolver, true).unwrap_err()
    };
    let hidden = refusing(&ucs("d.ucs"));
    assert!(!format!("{hidden:?}").contains("dummy pass"), "{hidden:?}");
    assert_eq!(hidden.code, "bigip.tmsh.error");
    assert_eq!(hidden.native.message_id.as_deref(), Some("01070734"));
    let shown = refusing(&Artefact::Scf {
        name: FileName::new("d").unwrap(),
        passphrase: None,
    });
    assert!(shown.native.text.unwrap().contains("save sys config"));
}

#[test]
fn the_shell_reads_a_file_as_reads_in_the_parts_of_the_carrier() {
    const PART: usize = 1024 * 1024;
    let disk = Arc::new(Disk {
        part: Some(PART),
        ..Disk::default()
    });
    let admin = admin_tmsh();
    let transfer = Transfer::new(&admin).with_shell(disk.clone(), &admin);
    let bytes = content(2 * PART + 5);
    let staged = upload(&transfer, "shared-tmp", "b.bin", &bytes).unwrap();
    let fetched = transfer
        .download(&Call::default(), &staged.file, u64::MAX)
        .unwrap();
    assert_eq!(fetched.bytes, bytes);
    let commands = disk.shell.lock().unwrap();
    let count = |word: &str, read| {
        let same = |entry: &&(String, bool)| entry.0.starts_with(word) && entry.1 == read;
        commands.iter().filter(same).count()
    };
    assert_eq!(
        [
            count("umask", false),
            count("cat >>", false),
            count("sha256sum", true),
            count("stat", true),
            count("dd if=", true),
        ],
        [1, 3, 1, 1, 3]
    );
    assert_eq!(commands.len(), 9);
}

#[test]
fn an_encrypted_save_removes_only_the_socket_that_it_left() {
    let call = Call::default();
    let admin = admin_tmsh();
    let resolver = |_: &bigip_call::secret::SecretLookup| {
        Ok::<_, bigip_secrets::ResolverError>(Some(SecretValue::from(String::from("dummy pass"))))
    };
    let ucs = Artefact::Ucs {
        name: FileName::new("c.ucs").unwrap(),
        passphrase: Some(SecretToken::new("ucs-pass").unwrap()),
    };
    // The socket before the save, whether there is a shell, and the socket after.
    for (before, shell, after) in [
        (false, true, false),
        (true, true, true),
        (false, false, true),
    ] {
        let disk = Arc::new(Disk::default());
        if before {
            disk.files.lock().unwrap().insert(SOCKET.into(), vec![]);
        }
        let mut transfer = Transfer::new(&admin).with_sftp(disk.clone(), &admin);
        transfer = if shell {
            transfer.with_shell(disk.clone(), &admin)
        } else {
            transfer.with_rest(disk.clone(), &admin)
        };
        let tmsh = disk.clone();
        let made =
            artefact::make(&call, &ucs, tmsh, &transfer, &admin, Some(&resolver), true).unwrap();
        assert_eq!(made.warnings, [""; 0]);
        assert_eq!(disk.files.lock().unwrap().contains_key(SOCKET), after);
    }
    for (account, socket) in [
        ("root", Some("/root/.gnupg/S.gpg-agent")),
        ("ops.1", Some("/home/ops.1/.gnupg/S.gpg-agent")),
        ("../etc", None),
        ("", None),
    ] {
        assert_eq!(agent_socket(account).as_deref(), socket);
    }
}

#[test]
fn an_archive_is_judged_by_its_file_and_not_by_the_text_of_other_programs() {
    const IGNORED: &str = "tar: home/admin/.gnupg/S.gpg-agent: socket ignored\n";
    let call = Call::default();
    let admin = admin_bash();
    let resolver = |_: &bigip_call::secret::SecretLookup| {
        Ok::<_, bigip_secrets::ResolverError>(Some(SecretValue::from(String::from("dummy pass"))))
    };
    let artefact = |secret: bool| {
        if secret {
            Artefact::Ucs {
                name: FileName::new("a.ucs").unwrap(),
                passphrase: Some(SecretToken::new("ucs-pass").unwrap()),
            }
        } else {
            Artefact::Scf {
                name: FileName::new("a.scf").unwrap(),
                passphrase: None,
            }
        }
    };
    let archive = "/var/local/scf/a.scf";
    // The export variable, a passphrase, the text, whether the save makes
    // the file, and the file before it.
    let run = |export, secret: bool, stderr, makes, earlier: Option<&[u8]>| {
        let disk = Arc::new(Disk::default());
        if let Some(earlier) = earlier {
            let mut files = disk.files.lock().unwrap();
            files.insert(archive.into(), earlier.to_vec());
        }
        let saver = Arc::new(Saver {
            disk: disk.clone(),
            export,
            stderr,
            makes,
        });
        let transfer = every_carrier(&disk, &admin);
        let made = artefact::make(
            &call,
            &artefact(secret),
            saver,
            &transfer,
            &admin,
            Some(&resolver),
            true,
        );
        let files: Vec<_> = disk.files.lock().unwrap().keys().cloned().collect();
        (made, files, disk.inputs.lock().unwrap().len())
    };

    let (forbidden, files, sent) = run("false", false, "", true, None);
    let forbidden = forbidden.unwrap_err();
    assert_eq!(forbidden.code, "bigip.artefact.passphrase");
    assert!(!forbidden.retryable());
    assert!(files.is_empty() && sent == 0, "nothing is made");
    assert!(run("true", false, "", true, None).0.is_ok());

    let (made, files, _) = run("false", true, IGNORED, true, None);
    assert_eq!(made.unwrap().warnings, [""; 0]);
    assert_eq!(files, ["/var/local/ucs/a.ucs"]);
    let (made, ..) = run("true", false, "gpg: a new line\n", true, None);
    assert_eq!(made.unwrap().warnings, ["gpg: a new line"]);
    let (made, ..) = run("false", true, "gpg: dummy pass\n", true, None);
    let made = made.unwrap();
    assert_eq!(made.warnings.len(), 1);
    assert!(!format!("{made:?}").contains("dummy pass"));

    // Text without a new file is a refusal, and nothing new stays.
    for earlier in [None, Some(&b"scf text"[..])] {
        let (refused, files, _) = run("true", false, "tar: disk full\n", false, earlier);
        let refused = refused.unwrap_err();
        assert_eq!(refused.code, "bigip.tmsh.error");
        assert_eq!(refused.native.text.as_deref(), Some("tar: disk full"));
        assert_eq!(files.len(), usize::from(earlier.is_some()));
    }
    // A message of the device is a refusal, also beside a file.
    let refusal = "01071234:3: The save failed.\n";
    let (refused, files, _) = run("true", false, refusal, true, None);
    assert_eq!(
        refused.unwrap_err().native.message_id.as_deref(),
        Some("01071234")
    );
    assert!(files.is_empty(), "{files:?}");
}

#[test]
fn a_source_url_serves_its_content_one_time() {
    let bytes: Arc<[u8]> = Arc::from(&b"ifile content"[..]);
    let digest = Digest::of(&bytes);
    let name = FileName::new("data.txt").unwrap();
    let listen = "127.0.0.1:0".parse().unwrap();
    let wrong = SourceUrl::serve(
        listen,
        "127.0.0.1",
        &name,
        bytes.clone(),
        &Digest::of(b"x"),
        Duration::from_secs(5),
    );
    assert_eq!(wrong.unwrap_err().code, "bigip.file.source");

    let url = SourceUrl::serve(
        listen,
        "127.0.0.1",
        &name,
        bytes,
        &digest,
        Duration::from_secs(5),
    )
    .unwrap();
    let address = url.url().trim_start_matches("http://");
    let (authority, path) = address.split_once('/').unwrap();
    let get = |path: &str| {
        let mut stream = std::net::TcpStream::connect(authority).ok()?;
        write!(stream, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").ok()?;
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).ok()?;
        Some(String::from_utf8_lossy(&reply).into_owned())
    };
    assert!(get("/other/data.txt").unwrap().starts_with("HTTP/1.1 404"));
    let reply = get(&format!("/{path}")).unwrap();
    assert!(reply.starts_with("HTTP/1.1 200") && reply.ends_with("ifile content"));
    let served = url.wait(Duration::from_secs(5)).unwrap();
    assert_eq!(served.bytes, 13);
    // The use is spent: the listener is gone.
    assert!(!get(&format!("/{path}")).is_some_and(|r| r.starts_with("HTTP/1.1 200")));
    assert!(!format!("{url:?}").contains(path));
}

/// Keeps each tmsh command, and gives one reply.
struct Commands(Mutex<Vec<String>>, &'static str);

impl TmshCarrier for Commands {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.clone().unwrap();
        self.0.lock().unwrap().push(command);
        Ok(TmshReply {
            stdout: String::new(),
            stderr: self.1.into(),
            exit: Some(i32::from(!self.1.is_empty())),
        })
    }
}

#[test]
fn a_save_over_tmsh_names_its_partitions() {
    let refusal = "01070822:3: Access Denied: not permitted";
    for reply in ["", refusal] {
        let carrier = Arc::new(Commands(Mutex::default(), reply));
        let session = FileSession::tmsh(carrier.clone(), None, None);
        let saved = session.save(&Call::new(), &manager(), &["P".into()].into());
        assert_eq!(saved.is_ok(), reply.is_empty());
        assert_eq!(
            *carrier.0.lock().unwrap(),
            ["save sys config partitions { P }"]
        );
    }
}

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
    /// The account cannot read a file that is not in `files`.
    denies: std::sync::atomic::AtomicBool,
    /// Overrides the initial size to simulate a file changing before the read.
    stat_size: Mutex<Option<usize>>,
    /// The target of each link. The shell follows it, but for `rm` and a `stat` without `-L`.
    links: Mutex<BTreeMap<String, String>>,
    /// The tmsh input that the device got.
    inputs: Mutex<Vec<(String, bool)>>,
    /// The part of a file for one shell command, if not the default.
    part: Option<usize>,
    /// The db variables of the modes. A version without one refuses its read.
    db: Mutex<BTreeMap<&'static str, &'static str>>,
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
        if let Some(variable) = request.path.strip_prefix("/mgmt/tm/sys/db/") {
            return Ok(self.db_reply(variable));
        }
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
                // As the lab saw it for a missing file of a bulk area.
                status: 400,
                headers: vec![],
                body: br#"{"code":400,"message":"absent"}"#.to_vec(),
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
    /// Why the shell cannot read a file that is not in `files`.
    fn why(&self) -> &'static str {
        if self.denies.load(std::sync::atomic::Ordering::SeqCst) {
            "Permission denied"
        } else {
            "No such file or directory"
        }
    }

    fn db_text(&self, command: &str) -> TmshReply {
        let variable = command.split(' ').nth(3).unwrap();
        let Some(value) = self.db.lock().unwrap().get(variable).copied() else {
            return TmshReply {
                stdout: String::new(),
                stderr: "01020036:3: The requested database variable was not found.".into(),
                exit: Some(1),
            };
        };
        TmshReply {
            stdout: format!("sys db {variable} {{\n    value \"{value}\"\n}}\n"),
            stderr: String::new(),
            exit: Some(0),
        }
    }

    fn db_reply(&self, variable: &str) -> HttpReply {
        let value = self.db.lock().unwrap().get(variable).copied();
        let (status, body) = value.map_or_else(
            || {
                let message = "01020036:3: The requested database variable was not found.";
                (404, serde_json::json!({"code": 404, "message": message}))
            },
            |value| (200, serde_json::json!({"value": value})),
        );
        HttpReply {
            status,
            headers: vec![],
            body: body.to_string().into_bytes(),
        }
    }

    fn shell_reply(&self, request: &ShellRequest) -> Result<ShellReply, Problem> {
        let command = request.command.as_str();
        let mut path = quoted(command).to_owned();
        if let Some(list) = command.strip_prefix("tmsh -q -c '") {
            let reply = self.db_text(list.trim_end_matches('\''));
            return Ok(ShellReply {
                stdout: reply.stdout.into(),
                stderr: reply.stderr.into(),
                exit: reply.exit,
            });
        }
        if let Some(target) = self.links.lock().unwrap().get(&path)
            && !command.starts_with("rm ")
        {
            if command.starts_with("stat -c ") {
                return ok(&format!("{}\n", target.len()));
            }
            path.clone_from(target);
        }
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
        } else if command.starts_with("stat -L -c %s -- ") {
            match files.get(&path) {
                Some(file) if command.contains("sha256sum") => {
                    ok(&format!("{}\n{}  {path}\n", file.len(), digest(file)))
                }
                Some(file) => ok(&format!(
                    "{}\n",
                    self.stat_size.lock().unwrap().unwrap_or(file.len())
                )),
                None => Ok(ShellReply {
                    stdout: format!("stat: cannot stat '{path}': {}\n", self.why()).into(),
                    stderr: vec![],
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
            // `dd` gives nothing for a missing file, and its error is thrown away.
            let file = &files.get(&path).cloned().unwrap_or_default();
            // The start of a UCS shows if it is encrypted.
            let part = if command.contains("bs=512 ") {
                512
            } else {
                self.part_size()
            };
            let start = (skip * part).min(file.len());
            let end = (start + part).min(file.len());
            assert!(command.contains(&format!("bs={part} ")));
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
            return Ok(self.db_text(request.command.as_deref().unwrap()));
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
            if command != "list sys db security.configexport value" {
                return Ok(self.disk.db_text(command));
            }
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
            return Ok(Disk::default().db_text(request.command.as_deref().unwrap()));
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
fn a_bulk_rest_download_accepts_the_exact_limit_and_refuses_one_byte_less() {
    #[derive(Default)]
    struct Bulk {
        disk: Disk,
        requests: Mutex<Vec<HttpRequest>>,
    }

    impl HttpExchange for Bulk {
        fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            self.requests.lock().unwrap().push(request.clone());
            self.disk.exchange(call, request)
        }
    }

    const NAME: &str = "boundary.bin";
    const SIZE: usize = 1_048_577;
    const UPLOAD: &str = "/mgmt/shared/file-transfer/bulk/uploads/boundary.bin";
    const DOWNLOAD: &str = "/mgmt/shared/file-transfer/bulk/boundary.bin";

    let wire = Arc::new(Bulk::default());
    let access = admin_tmsh();
    let transfer = Transfer::new(&access).with_rest(wire.clone(), &access);
    let bytes = content(SIZE);
    let digest = Digest::of(&bytes);
    let check = |method: &str, path: &str, ranges: &[&str]| {
        let requests = std::mem::take(&mut *wire.requests.lock().unwrap());
        assert_eq!(requests.len(), ranges.len());
        for (request, range) in requests.iter().zip(ranges) {
            assert_eq!(request.method, method);
            assert_eq!(request.path, path);
            assert_eq!(request.header_value("Content-Range"), Some(*range));
        }
    };

    let staged = upload(&transfer, "bulk", NAME, &bytes).unwrap();
    assert_eq!(staged.carrier, Carrier::Rest);
    assert_eq!(staged.verified, Verified::NotVerified);
    assert_eq!(
        staged.file.path.as_ref(),
        "/var/config/rest/bulk/boundary.bin"
    );
    assert_eq!(staged.size, SIZE as u64);
    assert_eq!(staged.digest, digest);
    assert_eq!(
        wire.disk.files.lock().unwrap()[staged.file.path.as_ref()],
        bytes
    );
    check(
        "POST",
        UPLOAD,
        &["0-1048575/1048577", "1048576-1048576/1048577"],
    );

    let call = Call::new();
    let fetched = transfer.download(&call, &staged.file, SIZE as u64).unwrap();
    assert_eq!(fetched.bytes, bytes);
    assert_eq!(fetched.digest, digest);
    check("GET", DOWNLOAD, &["0-1048575/0", "1048576-2097151/0"]);

    let problem = transfer
        .download(&call, &staged.file, (SIZE - 1) as u64)
        .unwrap_err();
    assert_eq!(problem.code, "bigip.file.limit");
    assert_eq!(problem.class, Class::Invalid);
    assert_eq!(problem.delivery, Delivery::Answered);
    check("GET", DOWNLOAD, &["0-1048575/0"]);
}

#[test]
fn a_rest_download_rejects_a_changed_total_between_parts() {
    struct Parts(Mutex<std::collections::VecDeque<(String, HttpReply)>>);

    impl HttpExchange for Parts {
        fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            if let Some(variable) = request.path.strip_prefix("/mgmt/tm/sys/db/") {
                return Ok(Disk::default().db_reply(variable));
            }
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
    let long = "a".repeat(257);
    let others = "'\"$\\`;[]{}<>|&~:/\u{fc}\n"
        .chars()
        .map(|c| format!("a{c}b"));
    let others = others.chain([" ab".into(), "ab ".into(), long]);
    for text in others {
        let broken = |_: &bigip_call::secret::SecretLookup| {
            Ok::<_, bigip_secrets::ResolverError>(Some(SecretValue::from(text.clone())))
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
        assert!(!format!("{refused:?}").contains(text.as_str()));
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

/// The transfers of a device over each kind of connection.
fn each_carrier(disk: &Arc<Disk>, access: &Access) -> [(&'static str, Transfer); 3] {
    let new = || Transfer::new(access);
    [
        ("rest", new().with_rest(disk.clone(), access)),
        ("shell", new().with_shell(disk.clone(), access)),
        (
            "sftp",
            new()
                .with_sftp(disk.clone(), access)
                .with_shell(disk.clone(), access),
        ),
    ]
}

const FIPS: &str = "security.fips140.compliance";

#[test]
fn a_device_in_fips_mode_gives_out_only_an_encrypted_archive() {
    const OPEN: &[u8] = b"\x1f\x8b\x08\x00 open";
    // As BIG-IP writes it.
    const ENCRYPTED: &[u8] =
        b"-----BEGIN PGP MESSAGE-----\nVersion: GnuPG v2.0.22 (GNU/Linux)\n\njA0EBwMC5F0x\n";
    let access = admin_bash();
    let call = Call::default();
    for (variable, value, refused) in [
        (FIPS, "true", true),
        ("security.commoncriteria", "true", true),
        (FIPS, "", true),
        (FIPS, "false", false),
        ("other", "", false),
    ] {
        let disk = Arc::new(Disk::default());
        disk.db.lock().unwrap().insert(variable, value);
        for (path, bytes) in [
            ("/var/local/ucs/open.ucs", OPEN),
            ("/var/local/ucs/closed.ucs", ENCRYPTED),
            ("/var/local/scf/open.scf", b"ltm pool"),
            ("/shared/tmp/open.ucs", OPEN),
        ] {
            let mut files = disk.files.lock().unwrap();
            files.insert(path.into(), bytes.to_vec());
        }
        for (carrier, transfer) in each_carrier(&disk, &access) {
            let get = |transfer: &Transfer, area: &str, name: &str| {
                let file = transfer.file(&Area::new(area), &FileName::new(name).unwrap());
                transfer.download(&call, &file.unwrap(), 1024)
            };
            let closed = get(&transfer, "ucs", "closed.ucs").unwrap();
            assert_eq!(closed.bytes, ENCRYPTED);
            assert!(!closed.unencrypted_export);
            let mut cases = vec![("ucs", "open.ucs")];
            if carrier != "rest" {
                cases.push(("scf", "open.scf"));
                assert!(get(&transfer, "shared-tmp", "open.ucs").is_ok());
            }
            for (area, name) in &cases {
                let got = get(&transfer, area, name);
                if refused {
                    let problem = got.unwrap_err();
                    assert_eq!(problem.code, "bigip.artefact.unencrypted", "{carrier}");
                    assert_eq!(problem.class, Class::Denied);
                    assert!(problem.message.contains("permit_unencrypted_export"));
                } else {
                    assert!(!got.unwrap().unencrypted_export);
                }
            }
            disk.shell.lock().unwrap().clear();
            let transfer = transfer.permit_unencrypted_export();
            for (area, name) in cases {
                let got = get(&transfer, area, name).unwrap();
                assert_eq!(got.unencrypted_export, refused, "{carrier} {name}");
            }
            // A permitted file comes through the shell.
            let shell = disk.shell.lock().unwrap();
            let parts = format!("bs={SHELL_PART} ");
            let by_shell = shell.iter().any(|(command, _)| command.contains(&parts));
            assert_eq!(by_shell, carrier == "shell" || carrier == "sftp" && refused);
        }
    }
}

#[test]
fn a_mode_that_no_carrier_can_read_counts_as_fips_mode() {
    let disk = Arc::new(Disk::default());
    let path = "/var/local/ucs/open.ucs";
    disk.files.lock().unwrap().insert(path.into(), vec![0x1f]);
    let access = admin_bash();
    let transfer = Transfer::new(&access).with_sftp(disk, &access);
    let file = transfer
        .file(&Area::new("ucs"), &FileName::new("open.ucs").unwrap())
        .unwrap();
    let refused = transfer
        .download(&Call::default(), &file, 1024)
        .unwrap_err();
    assert_eq!(refused.code, "bigip.artefact.unencrypted");
    assert!(refused.message.starts_with("the SDK cannot read"));
}

#[test]
fn an_unencrypted_artefact_in_fips_mode_needs_its_own_permission() {
    let call = Call::default();
    let admin = admin_tmsh();
    let disk = Arc::new(Disk::default());
    disk.db.lock().unwrap().insert(FIPS, "true");
    let transfer = every_carrier(&disk, &admin);
    let name = |name| FileName::new(name).unwrap();
    for artefact in [
        Artefact::Ucs {
            name: name("open.ucs"),
            passphrase: None,
        },
        Artefact::Scf {
            name: name("open.scf"),
            passphrase: None,
        },
    ] {
        let run = |permit: Permit| {
            let tmsh = disk.clone();
            artefact::make(&call, &artefact, tmsh, &transfer, &admin, None, permit)
        };
        let refused = run(true.into()).unwrap_err();
        assert_eq!(refused.code, "bigip.artefact.unencrypted");
        assert_eq!(refused.delivery, Delivery::NotSent);
        assert!(disk.inputs.lock().unwrap().is_empty(), "nothing is saved");
        let made = run(Permit {
            save: true,
            unencrypted_export: true,
        })
        .unwrap();
        disk.inputs.lock().unwrap().clear();
        assert!(made.unencrypted_export);
        assert!(made.warnings[0].starts_with("permit_unencrypted_export was used"));
        // The reference has the permission for its own file only.
        let fetched = artefact::fetch(&call, &transfer, &made, 1024).unwrap();
        assert!(fetched.unencrypted_export);
        let refused = transfer.download(&call, &made.file, 1024).unwrap_err();
        assert_eq!(refused.code, "bigip.artefact.unencrypted");
    }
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

/// Makes an SCF, or a UCS with a passphrase: the export variable, the text,
/// whether the save makes the file, and the file before it. Gives also the
/// files after it, and the number of saves.
fn save_judged(
    export: &'static str,
    secret: bool,
    stderr: &'static str,
    makes: bool,
    earlier: Option<&[u8]>,
    permit: Permit,
) -> (Result<artefact::ArtefactRef, Problem>, Vec<String>, usize) {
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
        permit,
    );
    let files: Vec<_> = disk.files.lock().unwrap().keys().cloned().collect();
    (made, files, disk.inputs.lock().unwrap().len())
}

#[test]
fn with_the_permission_the_device_decides_about_an_export() {
    let permit = Permit {
        save: false,
        unencrypted_export: true,
    };
    let (made, ..) = save_judged("false", false, "", true, None, permit);
    assert!(made.unwrap().unencrypted_export);
    let (made, ..) = save_judged("true", false, "", true, None, permit);
    assert!(!made.unwrap().unencrypted_export, "it was not necessary");
    for (stderr, makes) in [
        ("01071234:3: This export is not permitted.\n", true),
        ("no export\n", false),
    ] {
        let (refused, files, sent) = save_judged("false", false, stderr, makes, None, permit);
        let refused = refused.unwrap_err();
        assert_eq!(refused.class, Class::Refused);
        assert!(
            refused
                .message
                .contains("security.configexport of the device is false")
        );
        assert!(files.is_empty() && sent == 1);
    }
    let (refused, ..) = save_judged(
        "false",
        false,
        "6.plc does not exist\n",
        false,
        None,
        permit,
    );
    assert!(!refused.unwrap_err().message.contains("configexport"));
}

#[test]
fn an_archive_is_judged_by_its_file_and_not_by_the_text_of_other_programs() {
    const IGNORED: &str = "tar: home/admin/.gnupg/S.gpg-agent: socket ignored\n";
    let run = |export, secret, stderr, makes, earlier| {
        save_judged(export, secret, stderr, makes, earlier, true.into())
    };

    let (forbidden, files, sent) = run("false", false, "", true, None);
    let forbidden = forbidden.unwrap_err();
    assert!(forbidden.message.contains("security.configexport"));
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

#[test]
fn the_shell_shows_a_missing_file_and_a_refused_one() {
    let disk = Arc::new(Disk::default());
    let access = admin_tmsh();
    let transfer = Transfer::new(&access).with_shell(disk.clone(), &access);
    let file = transfer
        .file(&Area::new("ucs"), &FileName::new("none.ucs").unwrap())
        .unwrap();
    let call = Call::default();
    for (denies, code, class) in [
        (false, "bigip.file.absent", Class::NotFound),
        (true, "bigip.file.shell", Class::Invalid),
    ] {
        disk.denies
            .store(denies, std::sync::atomic::Ordering::SeqCst);
        let one = transfer.describe(&call, &file).unwrap_err();
        let other = transfer.download(&call, &file, 100).unwrap_err();
        for problem in [one, other] {
            assert_eq!((&*problem.code, problem.class), (code, class));
            assert!(problem.message.contains(disk.why()), "{problem}");
        }
    }
}

#[test]
fn a_missing_file_wins_over_the_refusal_of_a_download() {
    let disk = Arc::new(Disk::default());
    disk.db.lock().unwrap().insert(FIPS, "true");
    let access = admin_bash();
    let over_rest = || Transfer::new(&access).with_rest(disk.clone(), &access);
    let get = |transfer: &Transfer, area: &str| {
        let name = FileName::new("none.ucs").unwrap();
        let file = transfer.file(&Area::new(area), &name).unwrap();
        let got = transfer.download(&Call::default(), &file, 100);
        got.unwrap_err().code
    };
    let with_shell = over_rest().with_shell(disk.clone(), &access);
    for (area, refusal) in [
        ("ucs", "bigip.artefact.unencrypted"),
        ("bulk", "bigip.rest.400"),
    ] {
        assert_eq!(get(&with_shell, area), "bigip.file.absent");
        // Without a proof, the problem stays.
        assert_eq!(get(&over_rest(), area), "bigip.rest.400");
        disk.denies.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(get(&with_shell, area), refusal);
        disk.denies
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[test]
fn only_a_device_shell_gives_the_descriptions_of_the_variables() {
    let disk = Arc::new(Disk {
        part: Some(16),
        ..Disk::default()
    });
    let text =
        "# Rule\n\n#\n#  One of the lab.\n#\n[Lab.One]\nrealm=Common\n\n[Lab.Two]\ntype=string\n";
    // The device has a link there, which is shorter than the file.
    let (link, target) = (
        "/defaults/BigDB.dat",
        "/usr/share/defaults/BigDB.dat.virtual",
    );
    disk.links
        .lock()
        .unwrap()
        .insert(link.into(), target.into());
    disk.files
        .lock()
        .unwrap()
        .insert(target.into(), text.into());
    let call = Call::default();

    let found = every_carrier(&disk, &admin_tmsh())
        .variable_descriptions(&call)
        .unwrap();
    assert_eq!(found["lab.one"].text.as_deref(), Some("One of the lab."));
    assert_eq!(found["lab.one"].realm.as_deref(), Some("common"));
    assert_eq!(found["lab.two"], crate::variable::Description::default());
    assert!(disk.shell.lock().unwrap().iter().all(|(_, read)| *read));

    let sent = disk.shell.lock().unwrap().len();
    let refused = every_carrier(&disk, &manager()).variable_descriptions(&call);
    assert_eq!(refused.unwrap_err().class, Class::Denied);
    assert_eq!(disk.shell.lock().unwrap().len(), sent);
}

#[test]
fn the_size_and_the_limit_of_a_link_are_those_of_its_file() {
    let disk = Arc::new(Disk::default());
    let access = admin_tmsh();
    let transfer = Transfer::new(&access).with_shell(disk.clone(), &access);
    let file = transfer
        .file(&Area::new("ucs"), &FileName::new("latest.ucs").unwrap())
        .unwrap();
    let (target, content) = ("/var/local/ucs/a.ucs", vec![7; 100]);
    disk.links
        .lock()
        .unwrap()
        .insert(file.path.to_string(), target.into());
    disk.files
        .lock()
        .unwrap()
        .insert(target.into(), content.clone());
    let call = Call::default();

    let digest = Digest::of(&content);
    assert_eq!(transfer.describe(&call, &file).unwrap(), (100, digest));
    assert_eq!(transfer.download(&call, &file, 100).unwrap().bytes, content);
    let refused = transfer.download(&call, &file, 99).unwrap_err();
    assert_eq!(refused.code, "bigip.file.limit");
    transfer.remove(&call, &file).unwrap();
    assert!(disk.files.lock().unwrap().contains_key(target));

    disk.files.lock().unwrap().remove(target);
    let lost = transfer.download(&call, &file, 100).unwrap_err();
    assert_eq!(lost.code, "bigip.file.absent");
    let lost = transfer.describe(&call, &file).unwrap_err();
    assert_eq!(lost.code, "bigip.file.absent");
}

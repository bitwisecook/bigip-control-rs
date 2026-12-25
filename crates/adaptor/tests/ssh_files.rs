// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Copies of files from an appliance over SSH. The server is in this process,
//! and it has only the commands and the files that a save uses.

#![cfg(all(feature = "ssh", not(target_family = "wasm")))]

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    future::{Future, ready},
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bigip_adaptor::files::ssh_collection::{
    Collect, SecretValue, SshConnection, SshError, fetch, fetch_with,
};
use bigip_call::Call;
use bigip_transport::FileCarrier;
use russh::{
    Channel, ChannelId,
    keys::{PrivateKey, ssh_key::private::Ed25519Keypair},
    server::{self, Auth, ChannelOpenHandle, Msg, Server as _, Session},
};
use russh_sftp::protocol::{
    Attrs, Data, FileAttributes, Handle, OpenFlags, SftpHandle, SftpString, Status, StatusCode,
};

const ADMINISTRATOR_FILE: &str = "/var/local/ucs/bigip-a.ucs";

/// The encrypted fixture has this passphrase.
const PASSPHRASE: &str = "dummy pass 1";
/// The socket that an encrypted save leaves.
const SOCKET: &str = "/home/admin/.gnupg/S.gpg-agent";
const WORD: &str = "\"dummy pass 1\"";
const ENCRYPTED_UCS: &[u8] = include_bytes!("../../../fixtures/archives/encrypted.ucs");

/// The operation that does not succeed.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Fault {
    Save,
    /// The save of an SCF fails after its archive.
    PartialSave,
    Read,
    /// SFTP refuses the read, and the shell gives the file.
    SftpRead,
    SlowRead,
    Delete,
}

/// The script in the exec command for a tmsh login.
fn script(exec: &str) -> Option<String> {
    let encoded = exec
        .strip_prefix("run util bash -c 'bash <(echo ")?
        .strip_suffix(" | base64 -d)'")?;
    Some(String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap())
}

/// The parts of an appliance that an exchange can change.
#[derive(Default)]
struct State {
    files: BTreeMap<String, Vec<u8>>,
    /// The exec commands that contain a save, as the server got them.
    execs: Vec<String>,
    /// The tmsh commands that save a file.
    commands: Vec<String>,
    fault: Option<Fault>,
    forbids_export: bool,
    fips: bool,
    tmsh_login: bool,
}

#[derive(Clone, Default)]
struct Device(Arc<Mutex<State>>);

impl Device {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    fn files(&self) -> Vec<String> {
        self.state().files.keys().cloned().collect()
    }

    /// Returns the exit status and the output.
    fn run(&self, exec: &str, input: &str) -> (u32, Vec<u8>) {
        if !self.state().tmsh_login {
            return self.shell(exec, exec, input);
        }
        let Some(script) = script(exec) else {
            let word = exec.split(' ').next().unwrap();
            let text = format!("Syntax Error: unexpected argument \"{word}\"\n");
            return (1, text.into_bytes());
        };
        let (command, _) = script[2..].split_once("\n); printf").unwrap();
        let (status, mut output) = self.shell(exec, command, input);
        output.extend_from_slice(format!("\n__bigip_shell_status={status}\n").as_bytes());
        (0, output)
    }

    fn shell(&self, exec: &str, command: &str, input: &str) -> (u32, Vec<u8>) {
        let paths: Vec<&str> = command.split('\'').skip(1).step_by(2).collect();
        match command.split(' ').next().unwrap() {
            "true" => (0, Vec::new()),
            "stat" | "dd" => {
                let (status, bytes) = self.read(command, paths[0]);
                if command.ends_with("| base64") {
                    return (status, STANDARD.encode(bytes).into_bytes());
                }
                (status, bytes)
            }
            "[" => {
                let state = self.state();
                let found = paths.iter().filter(|path| state.files.contains_key(**path));
                let lines: BTreeSet<String> = found.map(|path| format!("{path}\n")).collect();
                (0, lines.into_iter().collect::<String>().into_bytes())
            }
            "rm" => {
                let mut state = self.state();
                if state.fault == Some(Fault::Delete) {
                    return (1, Vec::new());
                }
                state
                    .files
                    .retain(|path, _| !paths.contains(&path.as_str()));
                (0, Vec::new())
            }
            _ if input.is_empty() => self.tmsh(exec, paths[0]),
            _ => {
                // The input form of tmsh has no failure status.
                let (_, output) = self.tmsh(exec, input.strip_suffix('\n').unwrap());
                (0, output)
            }
        }
    }

    fn tmsh(&self, exec: &str, command: &str) -> (u32, Vec<u8>) {
        if command == "list sys db security.configexport value" {
            let value = !self.state().forbids_export;
            let text = format!("sys db security.configexport {{\n    value \"{value}\"\n}}\n");
            return (0, text.into_bytes());
        }
        for (variable, value) in [
            ("security.fips140.compliance", self.state().fips),
            ("security.commoncriteria", false),
        ] {
            if command == format!("list sys db {variable} value") {
                let text = format!("sys db {variable} {{\n    value \"{value}\"\n}}\n");
                return (0, text.into_bytes());
            }
        }
        self.state().execs.push(exec.into());
        (self.save(command), command.as_bytes().to_vec())
    }

    fn read(&self, command: &str, path: &str) -> (u32, Vec<u8>) {
        let state = self.state();
        if state.fault == Some(Fault::Read) {
            return (1, Vec::new());
        }
        let file = &state.files[path];
        let part = if command.ends_with("| base64") {
            1024 * 1024
        } else {
            4 * 1024 * 1024
        };
        let Some(skip) = command.split("skip=").nth(1) else {
            return (0, format!("{}\n", file.len()).into_bytes());
        };
        let skip: usize = skip.split(' ').next().unwrap().parse().unwrap();
        (0, file.chunks(part).nth(skip).unwrap().to_vec())
    }

    /// Returns the exit status.
    fn save(&self, command: &str) -> u32 {
        let mut state = self.state();
        state.commands.push(command.into());
        if state.fault == Some(Fault::Save) {
            return 1;
        }
        let encrypted = command.strip_suffix(&format!(" passphrase {WORD}"));
        let command = encrypted.unwrap_or(command);
        let words: Vec<_> = command.split(' ').collect();
        let files = match words.as_slice() {
            ["save", "sys", "ucs", name] => vec![format!("ucs/{name}.ucs")],
            // BIG-IP uses the name as it is.
            ["save", "sys", "config", "file", name, "no-passphrase"] => {
                vec![format!("scf/{name}.tar"), format!("scf/{name}")]
            }
            _ => return 1,
        };
        let partial = state.fault == Some(Fault::PartialSave);
        for file in files.into_iter().take(if partial { 1 } else { 2 }) {
            let path = format!("/var/local/{file}");
            let content = encrypted.map_or_else(|| file.into_bytes(), |_| ENCRYPTED_UCS.to_vec());
            state.files.insert(path, content);
        }
        if encrypted.is_some() {
            state.files.insert(SOCKET.into(), Vec::new());
        }
        if partial {
            return 1;
        }
        0
    }

    /// Starts the server, and returns a connection to it.
    fn serve(&self) -> (SshConnection, KnownHosts) {
        let device = self.clone();
        let (send, port) = mpsc::channel();
        std::thread::spawn(move || {
            let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
            let config = Arc::new(server::Config {
                keys: vec![key],
                ..server::Config::default()
            });
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let address = ("127.0.0.1", 0);
                let socket = tokio::net::TcpListener::bind(address).await.unwrap();
                send.send(socket.local_addr().unwrap().port()).unwrap();
                let mut server = Server(device);
                server.run_on_socket(config, &socket).await
            })
        });
        let port = port.recv().unwrap();
        let hosts = KnownHosts::new(port);
        let connection = SshConnection {
            host: "127.0.0.1".into(),
            username: "admin".into(),
            password: "fixture".into(),
            known_hosts: hosts.0.join("known_hosts"),
            port,
        };
        (connection, hosts)
    }
}

/// A directory that the test deletes.
struct KnownHosts(PathBuf);

impl KnownHosts {
    fn new(port: u16) -> Self {
        let name = format!("bigip-ssh-files-{}-{port}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for KnownHosts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Server(Device);

impl server::Server for Server {
    type Handler = Connection;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Connection {
        Connection {
            device: self.0.clone(),
            channels: HashMap::new(),
            waiting: HashMap::new(),
        }
    }
}

struct Connection {
    device: Device,
    channels: HashMap<ChannelId, Channel<Msg>>,
    /// The commands that read their input, and the input until now.
    waiting: HashMap<ChannelId, (String, String)>,
}

impl Connection {
    fn answer(
        &self,
        channel: ChannelId,
        (command, input): (&str, &str),
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let (status, output) = self.device.run(command, input);
        for part in output.chunks(32 * 1024) {
            session.data(channel, part.to_vec())?;
        }
        session.exit_status_request(channel, status)?;
        session.eof(channel)?;
        session.close(channel)
    }
}

impl server::Handler for Connection {
    type Error = russh::Error;

    fn auth_password(
        &mut self,
        _: &str,
        _: &str,
    ) -> impl Future<Output = Result<Auth, russh::Error>> + Send {
        ready(Ok(Auth::Accept))
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), russh::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> impl Future<Output = Result<(), russh::Error>> + Send {
        let command = String::from_utf8(command.to_vec()).unwrap();
        let reads_input = |text: &str| text.contains("tmsh -q") && !text.contains("tmsh -q -c");
        ready((|| {
            session.channel_success(channel)?;
            if reads_input(script(&command).as_deref().unwrap_or(&command)) {
                self.waiting.insert(channel, (command, String::new()));
                return Ok(());
            }
            self.answer(channel, (&command, ""), session)
        })())
    }

    fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _: &mut Session,
    ) -> impl Future<Output = Result<(), russh::Error>> + Send {
        if let Some((_, input)) = self.waiting.get_mut(&channel) {
            input.push_str(std::str::from_utf8(data).unwrap());
        }
        ready(Ok(()))
    }

    fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> impl Future<Output = Result<(), russh::Error>> + Send {
        let waiting = self.waiting.remove(&channel);
        ready(waiting.map_or(Ok(()), |(command, input)| {
            self.answer(channel, (&command, &input), session)
        }))
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        _: &str,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        session.channel_success(channel)?;
        let stream = self.channels.remove(&channel).unwrap().into_stream();
        russh_sftp::server::run(stream, Files(self.device.clone())).await;
        Ok(())
    }
}

struct Files(Device);

fn text(path: &SftpString) -> String {
    String::clone(path)
}

fn done(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl russh_sftp::server::Handler for Files {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    fn open(
        &mut self,
        id: u32,
        path: SftpString,
        _: OpenFlags,
        _: FileAttributes,
    ) -> impl Future<Output = Result<Handle, StatusCode>> + Send {
        let state = self.0.state();
        ready(
            if matches!(state.fault, Some(Fault::Read | Fault::SftpRead)) {
                Err(StatusCode::Failure)
            } else if state.files.contains_key(&text(&path)) {
                let handle = path.into();
                Ok(Handle { id, handle })
            } else {
                Err(StatusCode::NoSuchFile)
            },
        )
    }

    fn stat(
        &mut self,
        id: u32,
        path: SftpString,
    ) -> impl Future<Output = Result<Attrs, StatusCode>> + Send {
        let state = self.0.state();
        ready(
            state
                .files
                .get(&text(&path))
                .map(|file| Attrs {
                    id,
                    attrs: FileAttributes {
                        size: Some(file.len() as u64),
                        ..FileAttributes::empty()
                    },
                })
                .ok_or(StatusCode::NoSuchFile),
        )
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        _: u32,
    ) -> Result<Data, StatusCode> {
        if self.0.state().fault == Some(Fault::SlowRead) {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        let path = String::from_utf8(handle.into_bytes()).unwrap();
        let state = self.0.state();
        let offset = usize::try_from(offset).unwrap();
        // A client can ask for the part after the end when it already deletes
        // the file.
        match state.files.get(&path).and_then(|file| file.get(offset..)) {
            Some(data) if !data.is_empty() => Ok(Data {
                id,
                data: data.to_vec(),
            }),
            _ => Err(StatusCode::Eof),
        }
    }

    fn close(
        &mut self,
        id: u32,
        _: SftpHandle,
    ) -> impl Future<Output = Result<Status, StatusCode>> + Send {
        ready(Ok(done(id)))
    }

    fn remove(
        &mut self,
        id: u32,
        path: SftpString,
    ) -> impl Future<Output = Result<Status, StatusCode>> + Send {
        let mut state = self.0.state();
        ready(if state.fault == Some(Fault::Delete) {
            Err(StatusCode::PermissionDenied)
        } else if state.files.remove(&text(&path)).is_some() {
            Ok(done(id))
        } else {
            Err(StatusCode::NoSuchFile)
        })
    }
}

#[test]
fn a_fetch_leaves_no_file_on_the_appliance() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    let copied = fetch(&connection, Collect::Both, &name, None, None).unwrap();
    assert_eq!(copied.scf, "scf/snapshot.scf");
    assert_eq!(copied.ucs.as_deref(), Some(&b"ucs/snapshot.ucs"[..]));
    assert_eq!(device.state().commands.len(), 2);
    assert_eq!(device.files(), [""; 0]);
}

#[test]
fn a_copy_that_fails_or_is_too_slow_still_deletes_the_file() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    device.state().fault = Some(Fault::Read);
    let failed = fetch(&connection, Collect::Ucs, &name, None, None);
    assert!(matches!(failed, Err(SshError::Transfer(_))), "{failed:?}");
    assert_eq!(device.files(), [""; 0]);

    device.state().fault = Some(Fault::SlowRead);
    let limit = Duration::from_secs(1);
    let slow = fetch(&connection, Collect::Both, &name, None, Some(limit));
    assert!(matches!(slow, Err(SshError::Timeout(_))), "{slow:?}");
    assert_eq!(device.files(), [""; 0]);
    assert_eq!(
        device.state().commands,
        [
            "save sys ucs snapshot",
            "save sys config file snapshot.scf no-passphrase",
        ]
    );
}

#[test]
fn a_file_that_sftp_refuses_comes_through_the_shell() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    device.state().fault = Some(Fault::SftpRead);
    let name = "snapshot".parse().unwrap();
    let copied = fetch(&connection, Collect::Both, &name, None, None).unwrap();
    assert_eq!(copied.scf, "scf/snapshot.scf");
    assert_eq!(copied.ucs.as_deref(), Some(&b"ucs/snapshot.ucs"[..]));

    // More than one part, through the carrier of a session.
    let large: Vec<u8> = (0..5_000_000_u32).map(|n| n.to_le_bytes()[1]).collect();
    let path = ADMINISTRATOR_FILE.to_owned();
    device.state().files.insert(path, large.clone());
    let call = Call::new();
    let get = |limit| FileCarrier::get(&connection, &call, ADMINISTRATOR_FILE, limit);
    assert!(get(u64::MAX).unwrap() == large);
    assert_eq!(get(1024).unwrap_err().code, "bigip.file.limit");
    device.state().fault = Some(Fault::Read);
    assert_eq!(get(u64::MAX).unwrap_err().code, "bigip.transport.ssh");
}

#[test]
fn a_file_that_stays_on_the_appliance_is_in_the_error() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    device.state().fault = Some(Fault::Delete);
    let kept = fetch(&connection, Collect::Ucs, &name, None, None).unwrap_err();
    assert!(
        matches!(&kept, SshError::Kept { path, .. } if path == "/var/local/ucs/snapshot.ucs"),
        "{kept:?}"
    );
}

#[test]
fn a_file_with_the_same_name_stays() {
    let device = Device::default();
    let mine = b"mine".to_vec();
    device.state().files.insert(ADMINISTRATOR_FILE.into(), mine);
    let (connection, _hosts) = device.serve();
    let name = "bigip-a".parse().unwrap();
    for passphrase in [None, Some(&SecretValue::from(PASSPHRASE.to_owned()))] {
        let refused = fetch(&connection, Collect::Ucs, &name, passphrase, None);
        assert!(
            matches!(&refused, Err(SshError::Exists { path }) if path == ADMINISTRATOR_FILE),
            "{refused:?}"
        );
    }
    assert_eq!(device.state().commands, [""; 0]);
    assert_eq!(device.state().files[ADMINISTRATOR_FILE], b"mine");
}

#[test]
fn a_refused_save_is_an_error_without_the_passphrase() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    device.state().fault = Some(Fault::Save);
    let refused = fetch(&connection, Collect::Ucs, &name, None, None).unwrap_err();
    assert!(
        matches!(&refused, SshError::Command { status: 1, .. }),
        "{refused:?}"
    );

    // The input form repeats the command, and its exit status is 0.
    let passphrase = SecretValue::from(PASSPHRASE.to_owned());
    let refused = fetch(&connection, Collect::Ucs, &name, Some(&passphrase), None).unwrap_err();
    assert!(
        matches!(&refused, SshError::NotSaved { path, .. } if path == "/var/local/ucs/snapshot.ucs"),
        "{refused:?}"
    );
    assert!(!format!("{refused} {refused:?}").contains("dummy"));
}

#[test]
fn a_copied_ucs_stays_with_the_caller_when_it_cannot_be_read() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    let error = fetch(&connection, Collect::Ucs, &name, None, None).unwrap_err();
    assert!(!format!("{error:?}").contains("117, 99, 115"), "{error:?}");
    let SshError::Archive { copy, .. } = error else {
        panic!("{error:?}");
    };
    assert_eq!(copy.0, b"ucs/snapshot.ucs");
    assert_eq!(device.files(), [""; 0]);
}

#[test]
fn a_save_that_fails_leaves_no_file() {
    let device = Device::default();
    device.state().fault = Some(Fault::PartialSave);
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    let failed = fetch(&connection, Collect::Scf, &name, None, None);
    assert!(
        matches!(failed, Err(SshError::Command { .. })),
        "{failed:?}"
    );
    assert_eq!(device.state().commands.len(), 1);
    assert_eq!(device.files(), [""; 0]);
}

#[test]
fn a_passphrase_goes_only_in_the_input_and_opens_the_ucs() {
    let passphrase = SecretValue::from(PASSPHRASE.to_owned());
    let name = "snapshot".parse().unwrap();
    for tmsh_login in [false, true] {
        let device = Device::default();
        device.state().forbids_export = true;
        device.state().tmsh_login = tmsh_login;
        let (connection, _hosts) = device.serve();
        let ucs = fetch(&connection, Collect::Ucs, &name, Some(&passphrase), None).unwrap();
        assert!(ucs.scf.contains("/Common/from-ucs"), "{}", ucs.scf);
        assert_eq!(ucs.ucs.as_deref(), Some(ENCRYPTED_UCS));

        let state = device.state();
        assert_eq!(state.files.len(), 0);
        let sent = format!("save sys ucs snapshot passphrase {WORD}");
        assert_eq!(state.commands, [sent]);
        let [exec] = &state.execs[..] else {
            panic!("{:?}", state.execs);
        };
        let script = script(exec);
        assert_eq!(script.is_some(), tmsh_login);
        assert!(!exec.contains("dummy") && !script.unwrap_or_default().contains("dummy"));
    }
}

#[test]
fn an_scf_with_a_passphrase_sends_nothing() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    let passphrase = SecretValue::from(PASSPHRASE.to_owned());
    for collect in [Collect::Scf, Collect::Both] {
        let refused = fetch(&connection, collect, &name, Some(&passphrase), None);
        assert!(
            matches!(refused, Err(SshError::ScfPassphrase)),
            "{refused:?}"
        );
    }
    assert!(!connection.known_hosts.exists());
}

#[test]
fn a_passphrase_that_tmsh_cannot_take_sends_nothing() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    for text in [
        "",
        "one\nsave sys config",
        "a'b",
        "a\"b",
        "a$b",
        "a\\b",
        "a`b",
        " a",
    ] {
        let passphrase = SecretValue::from(text.to_owned());
        let refused = fetch(&connection, Collect::Scf, &name, Some(&passphrase), None);
        assert!(matches!(refused, Err(SshError::Passphrase)), "{refused:?}");
    }
    assert!(!connection.known_hosts.exists());
}

#[test]
fn a_tmsh_login_copies_through_the_device_shell() {
    let device = Device::default();
    device.state().tmsh_login = true;
    let (connection, _hosts) = device.serve();
    let name = "snapshot".parse().unwrap();
    let copied = fetch(&connection, Collect::Both, &name, None, None).unwrap();
    assert_eq!(copied.scf, "scf/snapshot.scf");
    assert_eq!(copied.ucs.as_deref(), Some(&b"ucs/snapshot.ucs"[..]));
    assert_eq!(device.files(), [""; 0]);
}

#[test]
fn a_device_that_forbids_the_export_saves_nothing() {
    let device = Device::default();
    device.state().forbids_export = true;
    let (connection, _hosts) = device.serve();
    let refused = fetch(
        &connection,
        Collect::Both,
        &"a".parse().unwrap(),
        None,
        None,
    );
    assert!(matches!(refused, Err(SshError::ExportForbidden)));
    assert_eq!(device.state().commands, [""; 0]);

    // With the permission, the device decides.
    let name = "a".parse().unwrap();
    let get = || fetch_with(&connection, Collect::Scf, &name, None, None, true);
    assert!(get().unwrap().unencrypted_export);
    device.state().fault = Some(Fault::Save);
    let refused = get().unwrap_err();
    // The text of this failure is not about the export.
    assert!(matches!(refused, SshError::Command { .. }), "{refused}");
}

#[test]
fn a_device_in_fips_mode_gives_an_unencrypted_file_only_with_the_permission() {
    for tmsh_login in [false, true] {
        let device = Device::default();
        device.state().fips = true;
        device.state().tmsh_login = tmsh_login;
        let (connection, _hosts) = device.serve();
        let name = "a".parse().unwrap();
        for collect in [Collect::Scf, Collect::Ucs, Collect::Both] {
            let refused = fetch(&connection, collect, &name, None, None).unwrap_err();
            assert!(matches!(refused, SshError::Unencrypted(_)), "{refused}");
            assert_eq!(device.state().commands, [""; 0]);
        }
        let got = fetch_with(&connection, Collect::Scf, &name, None, None, true).unwrap();
        assert!(got.unencrypted_export);
        assert_ne!(got.scf, "");
        assert_eq!(device.files(), [""; 0]);

        let passphrase = SecretValue::from(PASSPHRASE.to_owned());
        let got = fetch(&connection, Collect::Ucs, &name, Some(&passphrase), None).unwrap();
        assert!(!got.unencrypted_export);
        assert_eq!(got.ucs.as_deref(), Some(ENCRYPTED_UCS));
    }
}

#[test]
fn a_changed_host_key_prevents_a_save() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    let other_key = PrivateKey::from(Ed25519Keypair::from_seed(&[8; 32]));
    let entry = format!(
        "[{}]:{} {}\n",
        connection.host,
        connection.port,
        other_key.public_key().to_openssh().unwrap()
    );
    std::fs::write(&connection.known_hosts, &entry).unwrap();

    let result = fetch(
        &connection,
        Collect::Scf,
        &"snapshot".parse().unwrap(),
        None,
        None,
    );

    assert!(
        matches!(result, Err(SshError::HostKeyChanged { .. })),
        "{result:?}"
    );
    assert_eq!(device.state().commands, [] as [String; 0]);
    assert_eq!(
        std::fs::read_to_string(&connection.known_hosts).unwrap(),
        entry
    );
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Copies of files from an appliance over SSH. The server is in this process,
//! and it has only the commands and the files that a save uses.

#![cfg(all(feature = "ssh", not(target_family = "wasm")))]

use std::{
    collections::{BTreeMap, HashMap},
    future::{Future, ready},
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::Duration,
};

use bigip_adaptor::files::ssh_collection::{Collect, SshConnection, SshError, fetch};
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

/// The operation that does not succeed.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Fault {
    Save,
    Read,
    /// SFTP refuses the read, and the shell gives the file.
    SftpRead,
    SlowRead,
    Delete,
}

/// The parts of an appliance that an exchange can change.
#[derive(Default)]
struct State {
    files: BTreeMap<String, Vec<u8>>,
    commands: Vec<String>,
    fault: Option<Fault>,
    forbids_export: bool,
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
    fn run(&self, command: &str) -> (u32, Vec<u8>) {
        if let ("stat" | "dd", Some(path)) = (
            command.split(' ').next().unwrap(),
            command.split('\'').nth(1),
        ) {
            return self.read(command, path);
        }
        if command == "tmsh list sys db security.configexport value" {
            let value = !self.state().forbids_export;
            let text = format!("sys db security.configexport {{\n    value \"{value}\"\n}}\n");
            return (0, text.into_bytes());
        }
        (self.save(command), Vec::new())
    }

    fn read(&self, command: &str, path: &str) -> (u32, Vec<u8>) {
        let state = self.state();
        if state.fault == Some(Fault::Read) {
            return (1, Vec::new());
        }
        let file = &state.files[path];
        let Some(skip) = command.split("skip=").nth(1) else {
            return (0, format!("{}\n", file.len()).into_bytes());
        };
        let skip: usize = skip.split(' ').next().unwrap().parse().unwrap();
        (0, file.chunks(4 * 1024 * 1024).nth(skip).unwrap().to_vec())
    }

    /// Returns the exit status.
    fn save(&self, command: &str) -> u32 {
        let mut state = self.state();
        state.commands.push(command.into());
        if state.fault == Some(Fault::Save) {
            return 1;
        }
        let words: Vec<_> = command.split(' ').collect();
        let files = match words.as_slice() {
            ["tmsh", "save", "sys", "ucs", name] => vec![format!("ucs/{name}.ucs")],
            [
                "tmsh",
                "save",
                "sys",
                "config",
                "file",
                name,
                "no-passphrase",
            ] => {
                vec![
                    format!("scf/{name}.scf"),
                    format!("scf/{name}.scf.tar"),
                    format!("scf/{name}.tar"),
                ]
            }
            _ => return 1,
        };
        for file in files {
            let path = format!("/var/local/{file}");
            state.files.insert(path, file.into_bytes());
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
        }
    }
}

struct Connection {
    device: Device,
    channels: HashMap<ChannelId, Channel<Msg>>,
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
        let (status, output) = self.device.run(std::str::from_utf8(command).unwrap());
        ready((|| {
            session.channel_success(channel)?;
            for part in output.chunks(32 * 1024) {
                session.data(channel, part.to_vec())?;
            }
            session.exit_status_request(channel, status)?;
            session.eof(channel)?;
            session.close(channel)
        })())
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
    let copied = fetch(&connection, Collect::Both, &name, None).unwrap();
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
    let failed = fetch(&connection, Collect::Ucs, &name, None);
    assert!(matches!(failed, Err(SshError::Transfer(_))), "{failed:?}");
    assert_eq!(device.files(), [""; 0]);

    device.state().fault = Some(Fault::SlowRead);
    let limit = Duration::from_secs(1);
    let slow = fetch(&connection, Collect::Both, &name, Some(limit));
    assert!(matches!(slow, Err(SshError::Timeout(_))), "{slow:?}");
    assert_eq!(device.files(), [""; 0]);
    assert_eq!(
        device.state().commands,
        [
            "tmsh save sys ucs snapshot",
            "tmsh save sys config file snapshot no-passphrase",
        ]
    );
}

#[test]
fn a_file_that_sftp_refuses_comes_through_the_shell() {
    let device = Device::default();
    let (connection, _hosts) = device.serve();
    device.state().fault = Some(Fault::SftpRead);
    let name = "snapshot".parse().unwrap();
    let copied = fetch(&connection, Collect::Both, &name, None).unwrap();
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
    let kept = fetch(&connection, Collect::Ucs, &name, None).unwrap_err();
    assert!(
        matches!(&kept, SshError::Kept { path, .. } if path == "/var/local/ucs/snapshot.ucs"),
        "{kept:?}"
    );
}

#[test]
fn a_refused_save_deletes_nothing() {
    let device = Device::default();
    device.state().fault = Some(Fault::Save);
    let mine = b"mine".to_vec();
    device.state().files.insert(ADMINISTRATOR_FILE.into(), mine);
    let (connection, _hosts) = device.serve();
    let refused = fetch(&connection, Collect::Ucs, &"bigip-a".parse().unwrap(), None);
    assert!(matches!(refused, Err(SshError::Command { .. })));
    assert_eq!(device.files(), [ADMINISTRATOR_FILE]);
}

#[test]
fn a_device_that_forbids_the_export_saves_nothing() {
    let device = Device::default();
    device.state().forbids_export = true;
    let (connection, _hosts) = device.serve();
    let refused = fetch(&connection, Collect::Both, &"a".parse().unwrap(), None);
    assert!(matches!(refused, Err(SshError::ExportForbidden)));
    assert_eq!(device.state().commands, [""; 0]);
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

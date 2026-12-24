// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An SSH server in this process in front of the fixture device, which cuts
//! the exchange of a change at one point.

// The trait of the server has async methods, and not all of them wait.
#![allow(
    clippy::unused_async_trait_impl,
    reason = "the methods of the trait are async"
)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use bigip_call::Call;
use bigip_call::credential::{CredentialSlot, Password};
use bigip_transport::{TmshCarrier, TmshRequest};
use bigip_transport_fixture::Device;
use bigip_transport_ssh::Ssh;
use russh::keys::{PrivateKey, ssh_key::private::Ed25519Keypair};
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Server as _, Session};
use russh::{Channel, ChannelId, Disconnect};

/// What tmsh writes for a change in these tests, so that there is output to
/// cut.
const NOTE: &str = "[api-status-warning] this option is deprecated\n";

/// The login shell of the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    Bash,
    Tmsh,
}

/// Where the exchange of a change stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// Before the server gets the input.
    BeforeRequest,
    /// After the input, and the device does nothing with it.
    AfterRequest,
    /// After the input and its effect, with no output.
    AfterEffect,
    /// After a part of the output.
    PartOfOutput,
    /// After all the output, with no exit status.
    BeforeStatus,
    /// Nothing stops it.
    Never,
}

impl Point {
    /// Whether the device made the change.
    pub fn applies(self) -> bool {
        !matches!(self, Self::BeforeRequest | Self::AfterRequest)
    }
}

/// How the exchange stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    Connection,
    Channel,
    /// The connection stays open, and the server sends nothing more.
    Silence,
}

/// The part of the server that a test controls.
#[derive(Default)]
pub struct Control {
    /// The changes that arrived.
    pub changes: AtomicUsize,
    /// Whether a transaction arrived without its `submit`.
    pub rehearsed: AtomicBool,
    /// The logins.
    pub logins: AtomicUsize,
    /// Each read gives its output with no exit status.
    pub cut_reads: AtomicBool,
}

#[derive(Clone)]
pub struct Server {
    pub device: Device,
    pub login: Login,
    pub point: Point,
    pub close: Close,
    /// Whether the cut of the change also starts the cut of the reads.
    pub then_cut_reads: bool,
    pub control: Arc<Control>,
}

/// The directory for the known hosts, which the test deletes.
pub struct KnownHosts(PathBuf);

impl Drop for KnownHosts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Server {
    pub fn start(mut self) -> (Ssh, KnownHosts) {
        let (send, port) = mpsc::channel();
        std::thread::spawn(move || {
            let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
            let config = Arc::new(server::Config {
                keys: vec![key],
                auth_rejection_time: Duration::ZERO,
                ..server::Config::default()
            });
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let socket = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                    .await
                    .unwrap();
                send.send(socket.local_addr().unwrap().port()).unwrap();
                self.run_on_socket(config, &socket).await
            })
        });
        let port = port.recv().unwrap();
        let path =
            std::env::temp_dir().join(format!("bigip-execution-ssh-{}-{port}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let password = |_: &Call, _: &str, _: &str| Ok(Password::new("fixture"));
        let ssh = Ssh::new(
            &format!("127.0.0.1:{port}"),
            "admin",
            path.join("known_hosts"),
            CredentialSlot::with(Arc::new(password)),
        );
        (ssh.unwrap(), KnownHosts(path))
    }
}

impl server::Server for Server {
    type Handler = Connection;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Connection {
        Connection {
            server: self.clone(),
            inputs: HashMap::new(),
        }
    }
}

pub struct Connection {
    server: Server,
    inputs: HashMap<ChannelId, Vec<u8>>,
}

impl Connection {
    /// The reply of the device: the exit status, the output and the error
    /// output.
    fn tmsh(&self, command: Option<&str>, input: Option<&str>) -> (u32, String, String) {
        let request = TmshRequest {
            command: command.map(Into::into),
            input: input.map(Into::into),
            secret: false,
        };
        let reply = TmshCarrier::run(&self.server.device, &Call::new(), &request).unwrap();
        let status = reply.exit.unwrap().try_into().unwrap();
        (status, reply.stdout, reply.stderr)
    }

    async fn cut(&self, channel: ChannelId, session: &mut Session) -> Result<(), russh::Error> {
        let cut_reads = &self.server.control.cut_reads;
        cut_reads.store(self.server.then_cut_reads, Ordering::SeqCst);
        match self.server.close {
            Close::Connection => session.disconnect(Disconnect::ByApplication, "cut", "en"),
            Close::Channel => session.close(channel),
            Close::Silence => std::future::pending().await,
        }
    }

    /// A change arrives as input, which no read does.
    async fn open_input(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        session.channel_success(channel)?;
        let rehearsed = &self.server.control.rehearsed;
        if self.server.point == Point::BeforeRequest && rehearsed.load(Ordering::SeqCst) {
            self.server.control.changes.fetch_add(1, Ordering::SeqCst);
            return self.cut(channel, session).await;
        }
        self.inputs.insert(channel, Vec::new());
        Ok(())
    }

    async fn change(
        &self,
        channel: ChannelId,
        input: &str,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        if !input.contains("submit cli transaction") {
            self.server.control.rehearsed.store(true, Ordering::SeqCst);
            let (status, output, _) = self.tmsh(None, Some(input));
            session.data(channel, output.into_bytes())?;
            session.exit_status_request(channel, status)?;
            return session.close(channel);
        }
        self.server.control.changes.fetch_add(1, Ordering::SeqCst);
        if self.server.point.applies() {
            let (status, output, errors) = self.tmsh(None, Some(input));
            assert_eq!((status, errors.as_str()), (0, ""), "{input}");
            assert!(!output.contains("failed"), "{input}: {output}");
        }
        let shown = match self.server.point {
            Point::PartOfOutput => &NOTE[..NOTE.len() / 2],
            Point::BeforeStatus => NOTE,
            _ => "",
        };
        if !shown.is_empty() {
            session.data(channel, shown.as_bytes().to_vec())?;
        }
        if self.server.point == Point::Never {
            session.exit_status_request(channel, 0)?;
            return session.close(channel);
        }
        self.cut(channel, session).await
    }
}

/// The text of a word that the client put in single quotes for bash.
fn unquote(word: &str) -> String {
    word.trim_matches('\'').replace(r"'\''", "'")
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, russh::Error> {
        self.server.control.logins.fetch_add(1, Ordering::SeqCst);
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), russh::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let command = std::str::from_utf8(command).unwrap();
        if command == "tmsh -q" {
            return self.open_input(channel, session).await;
        }
        session.channel_success(channel)?;
        // The client asks the login shell with `true`.
        let probe = command == "true";
        let (status, output, errors) = match (self.server.login, probe) {
            (Login::Bash, true) => (0, String::new(), String::new()),
            (Login::Tmsh, true) => {
                let refusal = "Syntax Error: unexpected argument \"true\"\n";
                (1, String::new(), refusal.into())
            }
            (Login::Bash, false) => {
                let command = unquote(command.strip_prefix("tmsh -q -c ").unwrap());
                self.tmsh(Some(&command), None)
            }
            (Login::Tmsh, false) => self.tmsh(Some(command), None),
        };
        session.extended_data(channel, 1, errors.into_bytes())?;
        session.data(channel, output.into_bytes())?;
        if probe || !self.server.control.cut_reads.load(Ordering::SeqCst) {
            session.exit_status_request(channel, status)?;
        }
        session.close(channel)
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        self.open_input(channel, session).await
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _: &mut Session,
    ) -> Result<(), russh::Error> {
        if let Some(input) = self.inputs.get_mut(&channel) {
            input.extend_from_slice(data);
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        match self.inputs.remove(&channel) {
            Some(input) => {
                self.change(channel, &String::from_utf8(input).unwrap(), session)
                    .await
            }
            None => Ok(()),
        }
    }
}

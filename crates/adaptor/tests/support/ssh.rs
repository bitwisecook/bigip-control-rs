// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An SSH server in this process that answers as tmsh from one case. With a
//! bash login, a command is `tmsh -q -c '…'`; with a tmsh login, the command
//! goes to tmsh as it is, and the account gives its password only as an
//! answer to a prompt.

// The trait of the server has async methods, and not all of them wait.
#![allow(
    clippy::unused_async_trait_impl,
    reason = "the methods of the trait are async"
)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use bigip_transport_ssh::SshConnection;
use russh::keys::{PrivateKey, ssh_key::private::Ed25519Keypair};
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Response, Server as _, Session};
use russh::{Channel, ChannelId, Preferred, kex};

use super::{Case, unquote};

/// The login shell of the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    /// bash: tmsh runs as `tmsh -q -c`.
    Bash,
    /// tmsh: a command goes to tmsh.
    Tmsh,
}

/// A directory for the known hosts, which the test deletes.
pub struct KnownHosts(PathBuf);

impl Drop for KnownHosts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Each request that the server got: the command, or none for the shell form,
/// and the input.
pub type Log = Arc<Mutex<Vec<(Option<String>, String)>>>;

/// The entry of the log for a login with a wrong password.
pub const REFUSED: &str = "a refused login";

/// How a connection ends after a request arrives, with no reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// The connection drops.
    Connection,
    /// The channel closes without an exit status.
    Channel,
    /// As `Channel`, and also for the probe of the login shell.
    Probe,
}

/// Starts a server that cuts each request except the probe of the login
/// shell.
pub fn serve_cut(login: Login, cut: Cut, log: Log) -> (SshConnection, KnownHosts) {
    start(Arc::new(super::cases().remove(0)), login, log, Some(cut))
}

/// Starts a server for the case, and returns a connection to it.
pub fn serve(case: Arc<Case>, login: Login) -> (SshConnection, KnownHosts) {
    serve_logged(case, login, Log::default())
}

/// Starts a server as [`serve`] does, and keeps what it gets in the log.
pub fn serve_logged(case: Arc<Case>, login: Login, log: Log) -> (SshConnection, KnownHosts) {
    start(case, login, log, None)
}

fn start(case: Arc<Case>, login: Login, log: Log, cut: Option<Cut>) -> (SshConnection, KnownHosts) {
    let (send, port) = mpsc::channel();
    std::thread::spawn(move || {
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
        let config = Arc::new(server::Config {
            keys: vec![key],
            auth_rejection_time: Duration::ZERO,
            // Some BIG-IP systems accept only these.
            preferred: Preferred {
                kex: vec![kex::ECDH_SHA2_NISTP256, kex::ECDH_SHA2_NISTP384].into(),
                ..Preferred::DEFAULT
            },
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
            Server {
                case,
                login,
                log,
                cut,
            }
            .run_on_socket(config, &socket)
            .await
        })
    });
    let port = port.recv().unwrap();
    let path =
        std::env::temp_dir().join(format!("bigip-adaptor-ssh-{}-{port}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    let connection = SshConnection {
        host: "127.0.0.1".into(),
        username: "admin".into(),
        password: "fixture".into(),
        known_hosts: path.join("known_hosts"),
        port,
    };
    (connection, KnownHosts(path))
}

/// What tmsh writes for the lines of a transaction.
fn taken(input: &str) -> String {
    let lines = input.lines();
    let lines = lines.skip_while(|line| *line != "create cli transaction");
    let lines = lines
        .skip(1)
        .filter(|line| !line.starts_with("submit cli transaction"));
    "Command added to the current transaction\n".repeat(lines.count())
}

struct Server {
    case: Arc<Case>,
    login: Login,
    log: Log,
    cut: Option<Cut>,
}

impl server::Server for Server {
    type Handler = Connection;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Connection {
        Connection {
            case: self.case.clone(),
            login: self.login,
            log: self.log.clone(),
            cut: self.cut,
            waiting: HashMap::new(),
        }
    }
}

struct Connection {
    case: Arc<Case>,
    login: Login,
    log: Log,
    cut: Option<Cut>,
    /// The channels that wait for the end of their input: the command, and
    /// the input so far.
    waiting: HashMap<ChannelId, (Option<String>, Vec<u8>)>,
}

impl Connection {
    /// The answer to a command: the exit status, the output and the error
    /// output.
    fn run(&self, command: Option<&str>) -> (u32, String, String) {
        let Some(command) = command else {
            return (0, String::new(), String::new());
        };
        // The input form with a bash login.
        if command == "tmsh -q" && self.login == Login::Bash {
            return (0, String::new(), String::new());
        }
        // The library asks the login shell with `true`.
        if command == "true" {
            return match self.login {
                Login::Bash => (0, String::new(), String::new()),
                Login::Tmsh => (
                    1,
                    String::new(),
                    "Syntax Error: unexpected argument \"true\"\n".into(),
                ),
            };
        }
        let command = match (self.login, command.strip_prefix("tmsh -q -c ")) {
            (Login::Bash, Some(quoted)) => unquote(quoted),
            (Login::Tmsh, None) => command.to_owned(),
            _ => {
                let error = format!("Syntax Error: unexpected command {command:?}\n");
                return (1, String::new(), error);
            }
        };
        let (output, error, status) = self.case.tmsh(&command);
        (status, output, error)
    }

    fn answer(
        &self,
        channel: ChannelId,
        command: Option<&str>,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        match self
            .cut
            .filter(|cut| *cut == Cut::Probe || command != Some("true"))
        {
            Some(Cut::Connection) => return Err(russh::Error::Disconnect),
            Some(Cut::Channel | Cut::Probe) => return session.close(channel),
            None => {}
        }
        let (status, output, errors) = self.run(command);
        session.extended_data(channel, 1, errors.into_bytes())?;
        session.data(channel, output.into_bytes())?;
        session.exit_status_request(channel, status)?;
        session.eof(channel)?;
        session.close(channel)
    }
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, russh::Error> {
        if password != "fixture" {
            self.log.lock().unwrap().push((None, REFUSED.into()));
        }
        Ok(if self.login == Login::Bash && password == "fixture" {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _: &str,
        _: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, russh::Error> {
        Ok(match response.map(Iterator::collect::<Vec<_>>) {
            None => Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            },
            Some(answers) if answers == ["fixture"] => Auth::Accept,
            Some(_) => Auth::reject(),
        })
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
        session.channel_success(channel)?;
        if command == "tmsh -q" {
            let waiting = (Some(command.to_owned()), Vec::new());
            self.waiting.insert(channel, waiting);
            return Ok(());
        }
        self.log
            .lock()
            .unwrap()
            .push((Some(command.to_owned()), String::new()));
        self.answer(channel, Some(command), session)
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        session.channel_success(channel)?;
        self.waiting.insert(channel, (None, Vec::new()));
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _: &mut Session,
    ) -> Result<(), russh::Error> {
        if let Some((_, input)) = self.waiting.get_mut(&channel) {
            input.extend_from_slice(data);
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        match self.waiting.remove(&channel) {
            Some((command, input)) => {
                let input = String::from_utf8(input).unwrap();
                self.log
                    .lock()
                    .unwrap()
                    .push((command.clone(), input.clone()));
                let taken = taken(&input);
                session.data(channel, taken.into_bytes())?;
                if input.contains("create cli") && !input.contains("submit cli") {
                    session.exit_status_request(channel, 0)?;
                    return session.close(channel);
                }
                self.answer(channel, command.as_deref(), session)
            }
            None => Ok(()),
        }
    }
}

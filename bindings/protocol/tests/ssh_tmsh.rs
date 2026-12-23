// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! tmsh over SSH, for an account with a shell and for an account with tmsh. The
//! server is in this process. It gives the answer that a test sets.

#![cfg(all(feature = "ssh", not(target_family = "wasm")))]
// The trait of the server has async methods, and not all of them wait.
#![allow(clippy::unused_async_trait_impl)]

use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use bigip_control::{
    Call, Delivery, Report,
    credential::{CredentialSlot, Password},
    driver::tmsh::{
        change::{ChangeError, Command, Mode, Verb, Writer},
        query::Query,
    },
    transport::ssh::Ssh,
};
use bigip_control_protocol::{
    adaptor::{raw::Gate, session::Session as Reads},
    driver::tmsh::SshWriter,
};
use russh::{
    Channel, ChannelId, Preferred, kex,
    keys::{PrivateKey, ssh_key::private::Ed25519Keypair},
    server::{self, Auth, ChannelOpenHandle, Msg, Response, Server as _, Session},
};

const WARNING: &str = "[api-status-warning] ltm/pool is deprecated\n";

#[derive(Clone, Copy, PartialEq)]
enum Login {
    Shell,
    Tmsh,
    Other,
}

/// The exit status, the output and the error output of a command.
#[derive(Clone, Copy)]
struct Answer(Option<u32>, &'static str, &'static str);

const DONE: Answer = Answer(Some(0), "", "");

/// A command and its input. The login shell has no command.
type Received = (Option<String>, String);

#[derive(Clone)]
struct Device {
    login: Login,
    answer: Answer,
    received: Arc<Mutex<Vec<Received>>>,
    /// The call that ends when the device gets this command.
    ends: Option<(&'static str, Call)>,
}

impl Device {
    fn new(login: Login, answer: Answer) -> Self {
        Self {
            login,
            answer,
            received: Arc::default(),
            ends: None,
        }
    }

    fn received(&self) -> Vec<Received> {
        std::mem::take(&mut *self.received.lock().unwrap())
    }

    fn run(&self, command: Option<&str>, input: &str) -> Answer {
        if let Some((_, call)) = self.ends.as_ref().filter(|(at, _)| command == Some(*at)) {
            call.cancel();
        }
        if command == Some("true") {
            return match self.login {
                Login::Shell => DONE,
                Login::Tmsh => Answer(Some(1), "", "Syntax Error: unexpected argument \"true\"\n"),
                Login::Other => Answer(Some(1), "This account is not available.\n", ""),
            };
        }
        self.received
            .lock()
            .unwrap()
            .push((command.map(str::to_owned), input.into()));
        // A tmsh login shell runs a command as tmsh, which does not know the
        // command `tmsh`.
        let refuses = match self.login {
            Login::Shell => false,
            Login::Tmsh => command.is_some_and(|command| command.starts_with("tmsh ")),
            Login::Other => command.is_some(),
        };
        if refuses {
            return Answer(Some(1), "", "Syntax Error: unexpected argument \"tmsh\"\n");
        }
        if input.starts_with("create cli transaction") {
            let Answer(status, _, errors) = self.answer;
            return Answer(status, "Command added to the current transaction\n", errors);
        }
        self.answer
    }

    /// Starts the server, and returns a connection to it.
    fn serve(&self) -> (Arc<Ssh>, KnownHosts) {
        self.serve_with("fixture")
    }

    fn serve_with(&self, password: &'static str) -> (Arc<Ssh>, KnownHosts) {
        let device = self.clone();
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
                let address = ("127.0.0.1", 0);
                let socket = tokio::net::TcpListener::bind(address).await.unwrap();
                send.send(socket.local_addr().unwrap().port()).unwrap();
                Server(device).run_on_socket(config, &socket).await
            })
        });
        let port = port.recv().unwrap();
        let hosts = KnownHosts::new(port);
        (connect(port, &hosts, password), hosts)
    }
}

fn connect(port: u16, hosts: &KnownHosts, password: &'static str) -> Arc<Ssh> {
    let ssh = Ssh::new(
        &format!("127.0.0.1:{port}"),
        "admin",
        hosts.0.join("known_hosts"),
        CredentialSlot::with(Arc::new(move |_: &Call, _: &str, _: &str| {
            Ok(Password::new(password))
        })),
    );
    Arc::new(ssh.unwrap())
}

/// A directory that the test deletes.
struct KnownHosts(PathBuf);

impl KnownHosts {
    fn new(port: u16) -> Self {
        let name = format!("bigip-ssh-tmsh-{}-{port}", std::process::id());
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
            waiting: HashMap::new(),
        }
    }
}

struct Connection {
    device: Device,
    /// The channels that wait for the end of their input.
    waiting: HashMap<ChannelId, (Option<String>, Vec<u8>)>,
}

impl Connection {
    fn answer(
        &self,
        channel: ChannelId,
        command: Option<&str>,
        input: &[u8],
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let Answer(status, output, errors) = self
            .device
            .run(command, std::str::from_utf8(input).unwrap());
        session.extended_data(channel, 1, errors)?;
        session.data(channel, output)?;
        if let Some(status) = status {
            session.exit_status_request(channel, status)?;
        }
        session.eof(channel)?;
        session.close(channel)
    }
}

impl server::Handler for Connection {
    type Error = russh::Error;

    /// An account with tmsh as its shell gives its password only as an answer.
    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, russh::Error> {
        Ok(
            if self.device.login != Login::Tmsh && password == "fixture" {
                Auth::Accept
            } else {
                Auth::reject()
            },
        )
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
        // These commands of the library read their input.
        if self.device.login == Login::Shell && (command.starts_with('(') || command == "tmsh -q") {
            self.waiting
                .insert(channel, (Some(command.into()), Vec::new()));
            return Ok(());
        }
        self.answer(channel, Some(command), b"", session)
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
            Some((command, input)) => self.answer(channel, command.as_deref(), &input, session),
            None => Ok(()),
        }
    }
}

fn pools() -> Query {
    Query::list("ltm pool".parse().unwrap())
}

fn delete() -> Command {
    Command::new(Verb::Delete, "ltm pool".parse().unwrap()).named("/Common/web")
}

const LIST: &str = "tmsh -q -c 'cd /; list ltm pool all-properties recursive'";
const LIST_TMSH: &str = "cd /; list ltm pool all-properties recursive";

#[test]
fn a_query_reads_any_component_with_each_login_shell() {
    let answer = Answer(Some(0), "ltm pool Common/web { }\n", WARNING);
    for (login, expected) in [(Login::Shell, LIST), (Login::Tmsh, LIST_TMSH)] {
        let device = Device::new(login, answer);
        let (connection, _hosts) = device.serve();
        let output = pools().run(&Call::new(), connection.as_ref()).unwrap();
        assert_eq!(
            output.entries.unwrap()[0].name.as_deref(),
            Some("/Common/web")
        );
        assert_eq!(output.warnings, ["ltm/pool is deprecated"]);
        assert_eq!(device.received(), [(Some(expected.into()), String::new())]);
    }
}

#[test]
fn a_refused_read_has_the_message_of_tmsh() {
    let missing = "01020036:3: The requested Pool (/Common/web) was not found.\n";
    for (login, status) in [(Login::Shell, 1), (Login::Tmsh, 1)] {
        let device = Device::new(login, Answer(Some(status), "", missing));
        let (connection, _hosts) = device.serve();
        let error = pools()
            .named("/Common/web")
            .run(&Call::new(), connection.as_ref())
            .unwrap_err();
        assert_eq!(error.code, "bigip.tmsh.error");
        assert_eq!(error.native.text.as_deref(), Some(missing.trim()));
    }
}

/// The input of a merge.
const MERGE: &str = "load sys config merge from-terminal\nltm pool a { }\n";

#[test]
fn a_change_has_the_form_for_the_login_shell() {
    for login in [Login::Shell, Login::Tmsh] {
        let device = Device::new(login, Answer(Some(0), "done", WARNING));
        let (connection, _hosts) = device.serve();
        let writer = Writer::new(SshWriter::new(connection, Gate::default()));
        assert_eq!(writer.run(&delete()).unwrap(), "done");
        writer.transaction(&[delete()], Mode::Apply).unwrap();
        writer.merge("ltm pool a { }\n", Mode::Apply).unwrap();
        let mut received = device.received();
        assert_eq!(received.len(), 4, "only the transaction has a rehearsal");
        let rehearsal = received.remove(1);
        let transaction =
            "create cli transaction\ndelete ltm pool /Common/web\nsubmit cli transaction\n";
        assert_eq!(rehearsal.1 + "submit cli transaction\n", transaction);
        assert_eq!(received[1].1, transaction);
        if login == Login::Shell {
            let command = "tmsh -q delete ltm pool /Common/web";
            assert_eq!(received[0], (Some(command.into()), String::new()));
            assert_eq!(received[2].1, MERGE);
        } else {
            // tmsh gives an exit status for a command, so only the transaction
            // goes as input.
            let command = "delete ltm pool /Common/web";
            assert_eq!(received[0], (Some(command.into()), String::new()));
            assert_eq!(received[1].0, None);
            // The merge goes as input too: it needs no shell and no file.
            assert_eq!(received[2], (None, MERGE.into()));
        }
    }
}

#[test]
fn a_change_that_is_not_confirmed_has_its_delivery() {
    let refusal = "01070734:3: Configuration error";
    for (login, answer, delivery) in [
        (
            Login::Shell,
            Answer(Some(1), "", refusal),
            Delivery::Answered,
        ),
        (
            Login::Tmsh,
            Answer(Some(1), "", refusal),
            Delivery::Answered,
        ),
        (
            Login::Tmsh,
            Answer(Some(0), "", refusal),
            Delivery::Answered,
        ),
        (Login::Shell, Answer(None, "", ""), Delivery::MaybeDelivered),
        (Login::Tmsh, Answer(None, "", ""), Delivery::MaybeDelivered),
        (
            Login::Shell,
            Answer(Some(137), "", ""),
            Delivery::MaybeDelivered,
        ),
        (Login::Other, DONE, Delivery::NotSent),
    ] {
        let device = Device::new(login, answer);
        let (connection, _hosts) = device.serve();
        let error = Writer::new(SshWriter::new(connection, Gate::default()))
            .run(&delete())
            .unwrap_err();
        assert_eq!(error.delivery(), delivery, "{error}");
        if let ChangeError::Refused { message, .. } = error {
            assert_eq!(message, refusal);
        }
        let sent = usize::from(delivery != Delivery::NotSent);
        assert_eq!(device.received().len(), sent);
    }
}

#[test]
fn a_change_is_not_sent_after_the_end_of_its_call() {
    const DELETE: &str = "tmsh -q delete ltm pool /Common/web";
    // The first command of a login finds the login shell.
    for (ends, sent) in [("true", false), (DELETE, true)] {
        let call = Call::new();
        let device = Device {
            ends: Some((ends, call.clone())),
            ..Device::new(Login::Shell, DONE)
        };
        let (connection, _hosts) = device.serve();
        let gate = Gate::new(Call::new(), call.clone());
        let writer = Writer::new(SshWriter::new(connection.clone(), gate.clone()));
        let changed = writer.run(&delete());
        assert_eq!(gate.sent(), sent);
        assert_eq!(device.received().len(), usize::from(sent));
        assert_eq!(changed.is_ok(), sent);
        // The call ended, so nothing more goes to the device.
        let error = writer.run(&delete()).unwrap_err();
        assert_eq!(error.delivery(), Delivery::NotSent);
        let session = Reads::over_ssh(connection, call);
        assert!(session.read_tmsh(&pools()).is_err());
        assert_eq!(device.received(), []);
    }
}

#[test]
fn a_wrong_password_is_refused_with_each_login_method() {
    for login in [Login::Shell, Login::Tmsh] {
        let device = Device::new(login, DONE);
        let (connection, _hosts) = device.serve_with("wrong");
        let error = Writer::new(SshWriter::new(connection, Gate::default()))
            .run(&delete())
            .unwrap_err();
        assert_eq!(error.delivery(), Delivery::NotSent);
        let text = Report::new(&error).to_string();
        assert!(text.contains("refused the password"), "{text}");
        assert_eq!(device.received(), []);
    }
}

#[test]
fn a_large_merge_goes_as_input() {
    let device = Device::new(Login::Tmsh, DONE);
    let (connection, _hosts) = device.serve();
    // Input has no limit of an argument.
    let large = "a".repeat(200_000);
    Writer::new(SshWriter::new(connection, Gate::default()))
        .merge(&large, Mode::Apply)
        .unwrap();
    assert_eq!(device.received()[0].1.len(), 36 + 200_000 + 1);
}

#[test]
fn a_change_without_a_connection_is_not_sent() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let connection = connect(port, &KnownHosts::new(port), "fixture");
    let error = Writer::new(SshWriter::new(connection, Gate::default()))
        .within(Duration::from_secs(5))
        .run(&delete())
        .unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
}

#[test]
fn a_secret_and_a_line_break_have_a_safe_form_for_each_login_shell() {
    let user = Command::new(Verb::Modify, "auth user".parse().unwrap()).named("reader");
    let secret = user.clone().argument("password").argument("hunter2");
    let lines = user.argument("description").argument("a\nb");
    for login in [Login::Shell, Login::Tmsh] {
        let device = Device::new(login, DONE);
        let (connection, _hosts) = device.serve();
        let writer = Writer::new(SshWriter::new(connection, Gate::default()));
        writer.run(&secret).unwrap();
        writer.run(&lines).unwrap();
        let received = device.received();
        assert_eq!(received[0].1, "modify auth user reader password hunter2\n");
        assert!(!received[0].0.as_deref().unwrap_or("").contains("hunter2"));
        if login == Login::Tmsh {
            assert_eq!(received[0].0, None, "a secret goes only as input");
            let script = received[1].0.as_deref().unwrap();
            assert!(script.starts_with("run util bash -c "), "{script}");
            assert_eq!(script.lines().count(), 1);
        }
    }
}

#[test]
fn a_tmsh_login_shell_runs_a_folder_pattern_as_tmsh() {
    // tmsh stops at a folder that does not exist, so this does not need a
    // shell, which only an administrator can have.
    let device = Device::new(Login::Tmsh, DONE);
    let (connection, _hosts) = device.serve();
    let reset =
        Command::new(Verb::ResetStats, "ltm pool".parse().unwrap()).matching("/Tenant/web*");
    Writer::new(SshWriter::new(connection, Gate::default()))
        .run(&reset)
        .unwrap();
    let command = r#"cd /Tenant; reset-stats ltm pool "web*""#;
    assert_eq!(device.received(), [(Some(command.into()), String::new())]);
}

/// The carriers of the transport layer send each request in the form of the
/// login shell, and give the output and the exit status as they are.
#[test]
fn the_carriers_use_the_form_of_each_login_shell() {
    use bigip_transport::{ShellCarrier, ShellRequest, TmshCarrier, TmshRequest};

    let call = Call::within(Duration::from_secs(10));
    let list = TmshRequest {
        command: Some("list ltm pool".into()),
        input: None,
        secret: false,
    };
    let lines = TmshRequest {
        command: None,
        input: Some("create cli transaction\nsubmit cli transaction\n".into()),
        secret: false,
    };

    let shell = Device::new(Login::Shell, Answer(Some(0), "ltm pool p { }\n", WARNING));
    let (connection, _hosts) = shell.serve();
    let reply = TmshCarrier::run(connection.as_ref(), &call, &list).unwrap();
    assert_eq!(
        (reply.stdout.as_str(), reply.exit),
        ("ltm pool p { }\n", Some(0))
    );
    assert_eq!(reply.stderr, WARNING);
    TmshCarrier::run(connection.as_ref(), &call, &lines).unwrap();
    let reply =
        ShellCarrier::run(connection.as_ref(), &call, &ShellRequest::new("tmctl -a")).unwrap();
    assert_eq!(reply.exit, Some(0));
    assert_eq!(
        shell.received(),
        [
            (Some("tmsh -q -c 'list ltm pool'".into()), String::new()),
            (
                Some("tmsh -q".into()),
                "create cli transaction\nsubmit cli transaction\n".into()
            ),
            (Some("tmctl -a".into()), String::new()),
        ]
    );

    let tmsh = Device::new(Login::Tmsh, Answer(Some(0), "ltm pool p { }\n", ""));
    let (connection, _hosts) = tmsh.serve();
    TmshCarrier::run(connection.as_ref(), &call, &list).unwrap();
    TmshCarrier::run(connection.as_ref(), &call, &lines).unwrap();
    assert_eq!(
        tmsh.received(),
        [
            (Some("list ltm pool".into()), String::new()),
            (
                None,
                "create cli transaction\nsubmit cli transaction\n".into()
            ),
        ]
    );

    // `run util bash` gives status 0, so the status is the last line.
    let wrapped = Device::new(
        Login::Tmsh,
        Answer(Some(0), "rows\n\n__bigip_shell_status=3\n", ""),
    );
    let (connection, _hosts) = wrapped.serve();
    let reply =
        ShellCarrier::run(connection.as_ref(), &call, &ShellRequest::new("tmctl -a")).unwrap();
    assert_eq!(
        (reply.stdout.as_slice(), reply.exit),
        (&b"rows\n"[..], Some(3))
    );
    let [(Some(command), _)] = &wrapped.received()[..] else {
        panic!("one command");
    };
    // tmsh changes the quoting of a script, so the script goes encoded.
    let encoded = command
        .strip_prefix("run util bash -c 'bash <(echo ")
        .and_then(|rest| rest.strip_suffix(" | base64 -d)'"))
        .unwrap_or_else(|| panic!("{command}"));
    let script =
        base64::engine::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded)
            .unwrap();
    assert_eq!(
        String::from_utf8(script).unwrap(),
        "( tmctl -a\n); printf '\\n__bigip_shell_status=%s\\n' \"$?\"\n"
    );
}

#[test]
fn the_driver_query_chooses_one_command_for_each_native_login_shell() {
    let answer = Answer(
        Some(0),
        "ltm pool Common/web { }\n",
        "[api-status-warning] ltm/pool is deprecated\n",
    );
    for (login, expected) in [(Login::Shell, LIST), (Login::Tmsh, LIST_TMSH)] {
        let device = Device::new(login, answer);
        let (connection, _hosts) = device.serve();
        let reply = pools().run(&Call::new(), connection.as_ref()).unwrap();
        assert_eq!(reply.warnings, ["ltm/pool is deprecated"]);
        assert_eq!(
            reply.entries.unwrap()[0].name.as_deref(),
            Some("/Common/web")
        );
        assert_eq!(device.received(), [(Some(expected.into()), String::new())]);
    }
}

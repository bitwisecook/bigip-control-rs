// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An SSH server in this process counts the logins and the commands.

// The trait of the server has async methods, and not all of them wait.
#![allow(
    clippy::unused_async_trait_impl,
    reason = "the methods of the trait are async"
)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

use bigip_call::credential::{CredentialSlot, Password};
use bigip_transport::{ShellCarrier, ShellRequest, TmshCarrier, TmshRequest};
use russh::keys::{PrivateKey, ssh_key::private::Ed25519Keypair};
use russh::server::{self, Auth, ChannelOpenHandle, Server as _};
use russh::{Channel, ChannelId};

use super::super::{BASH_PROBE, BashSsh, Ssh, only_reads};
use super::*;

const READ: &str = "cd / ; list ltm pool";
const CHANGE: &str = "modify auth user admin shell none";

#[derive(Default)]
struct Seen {
    /// The connection of each command, without the probe of the login shell.
    commands: Mutex<Vec<(usize, String)>>,
    logins: AtomicUsize,
    /// The probes of the login shell.
    probes: AtomicUsize,
    bash_probes: Mutex<Vec<usize>>,
    tmsh_login: AtomicBool,
    non_bash_login: AtomicBool,
    /// The connections that are open.
    open: AtomicUsize,
    /// The server drops each connection when a second channel opens on it.
    drops: AtomicBool,
    /// A `show` waits for this.
    release: tokio::sync::Notify,
}

impl Seen {
    fn connections(&self) -> Vec<usize> {
        let commands = self.commands.lock().unwrap();
        commands.iter().map(|(connection, _)| *connection).collect()
    }
}

struct Server(Arc<Seen>);

impl server::Server for Server {
    type Handler = Connection;

    fn new_client(&mut self, _: Option<SocketAddr>) -> Connection {
        self.0.open.fetch_add(1, Ordering::SeqCst);
        Connection {
            seen: self.0.clone(),
            number: 0,
            channels: 0,
        }
    }
}

struct Connection {
    seen: Arc<Seen>,
    number: usize,
    channels: usize,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.seen.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, russh::Error> {
        self.number = self.seen.logins.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), russh::Error> {
        self.channels += 1;
        // The probe and one request have the first two channels.
        if self.channels > 2 && self.seen.drops.load(Ordering::SeqCst) {
            return Err(russh::Error::Disconnect);
        }
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut server::Session,
    ) -> Result<(), russh::Error> {
        let command = String::from_utf8(command.to_vec()).unwrap();
        session.channel_success(channel)?;
        if command == "true" {
            self.seen.probes.fetch_add(1, Ordering::SeqCst);
            if self.seen.tmsh_login.load(Ordering::SeqCst) {
                session.extended_data(channel, 1, b"unexpected argument \"true\"".to_vec())?;
                session.exit_status_request(channel, 1)?;
                return session.close(channel);
            }
        } else if command == BASH_PROBE {
            self.seen.bash_probes.lock().unwrap().push(self.number);
            if self.seen.non_bash_login.load(Ordering::SeqCst) {
                session.exit_status_request(channel, 1)?;
                return session.close(channel);
            }
            session.data(channel, b"__bigip_confirmed_bash\n".to_vec())?;
        } else {
            let entry = (self.number, command.clone());
            self.seen.commands.lock().unwrap().push(entry);
        }
        if command.contains("show") {
            self.seen.release.notified().await;
        }
        session.exit_status_request(channel, 0)?;
        session.close(channel)
    }
}

struct Fixture {
    ssh: Ssh,
    seen: Arc<Seen>,
    asked: Arc<AtomicUsize>,
    directory: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

impl Fixture {
    fn new() -> Self {
        let seen = Arc::new(Seen::default());
        let (send, port) = mpsc::channel();
        let server = Server(seen.clone());
        std::thread::spawn(move || serve(server, &send));
        let port: u16 = port.recv().unwrap();
        let name = format!("bigip-ssh-reuse-{}-{port}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&directory).unwrap();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let credentials = CredentialSlot::with(Arc::new(move |_: &Call, _: &str, _: &str| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(Password::new("fixture"))
        }));
        let authority = format!("127.0.0.1:{port}");
        let hosts = directory.join("known_hosts");
        Self {
            ssh: Ssh::new(&authority, "admin", hosts, credentials).unwrap(),
            seen,
            asked,
            directory,
        }
    }

    fn run(&self, command: &str) {
        run(&self.ssh, command);
    }
}

fn run(ssh: &Ssh, command: &str) {
    let request = TmshRequest {
        command: Some(command.into()),
        input: None,
        secret: false,
    };
    let reply = TmshCarrier::run(ssh, &Call::new(), &request).unwrap();
    assert_eq!(reply.exit, Some(0));
}

fn serve(mut server: Server, send: &mpsc::Sender<u16>) {
    let config = Arc::new(server::Config {
        keys: vec![PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]))],
        auth_rejection_time: Duration::ZERO,
        ..server::Config::default()
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let socket = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await;
        let socket = socket.unwrap();
        send.send(socket.local_addr().unwrap().port()).unwrap();
        server.run_on_socket(config, &socket).await.unwrap();
    });
}

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        bigip_call::clock::sleep(Duration::from_millis(10)).unwrap();
    }
}

#[test]
fn reads_share_a_login_and_a_change_ends_it() {
    let fixture = Fixture::new();
    for command in [READ, READ, READ, CHANGE, READ, READ] {
        fixture.run(command);
    }
    assert_eq!(fixture.seen.connections(), [1, 1, 1, 1, 2, 2]);
    assert_eq!(fixture.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn the_parts_of_a_file_share_a_login_and_a_shell_command_ends_it() {
    let fixture = Fixture::new();
    let call = Call::new();
    let part = ShellRequest::new("dd if='/var/local/ucs/a.ucs' bs=1048576 skip=0 count=1");
    for _ in 0..3 {
        fixture.ssh.read(&call, &part).unwrap();
    }
    let remove = ShellRequest::new("rm -f -- '/var/local/ucs/a.ucs'");
    ShellCarrier::run(&fixture.ssh, &call, &remove).unwrap();
    fixture.ssh.read(&call, &part).unwrap();
    assert_eq!(fixture.seen.connections(), [1, 1, 1, 1, 2]);
    assert_eq!(fixture.asked.load(Ordering::SeqCst), 2);
    // One probe of the login shell for each login.
    assert_eq!(fixture.seen.probes.load(Ordering::SeqCst), 2);
}

#[test]
fn a_change_on_a_dead_connection_goes_one_time_after_a_new_login() {
    let fixture = Fixture::new();
    fixture.seen.drops.store(true, Ordering::SeqCst);
    fixture.run(READ);
    fixture.run(CHANGE);
    assert_eq!(fixture.seen.connections(), [1, 2]);
}

#[test]
fn a_read_that_began_before_a_change_leaves_no_connection() {
    let fixture = Fixture::new();
    let slow = fixture.ssh.clone();
    let slow = std::thread::spawn(move || run(&slow, "show sys version"));
    let started = || !fixture.seen.connections().is_empty();
    wait_for("the slow read starts", started);
    fixture.run(CHANGE);
    fixture.seen.release.notify_one();
    slow.join().unwrap();
    fixture.run(READ);
    assert_eq!(fixture.seen.connections(), [1, 2, 3]);
}

#[test]
fn an_idle_connection_closes() {
    let fixture = Fixture::new();
    fixture.run(READ);
    assert_eq!(fixture.seen.open.load(Ordering::SeqCst), 1);
    let closed = || fixture.seen.open.load(Ordering::SeqCst) == 0;
    wait_for("the idle connection closes", closed);
    assert!(lock(&fixture.ssh.kept.0).closer.is_none());
    fixture.run(READ);
    assert_eq!(fixture.seen.connections(), [1, 2]);
}

#[test]
fn an_old_login_takes_no_new_request() {
    let fixture = Fixture::new();
    fixture.run(READ);
    let mut slot = lock(&fixture.ssh.kept.0);
    let open = slot.open.as_mut().unwrap();
    open.login = open.login.checked_sub(AGE).unwrap();
    drop(slot);
    fixture.run(READ);
    assert_eq!(fixture.seen.connections(), [1, 2]);
}

#[test]
fn an_async_function_can_drop_the_connection() {
    let fixture = Fixture::new();
    fixture.run(READ);
    let seen = fixture.seen.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async move { drop(fixture) });
    let closed = || seen.open.load(Ordering::SeqCst) == 0;
    wait_for("the connection closes", closed);
}

#[test]
fn only_a_list_or_a_show_leaves_its_connection() {
    for read in [
        READ,
        "show sys version",
        "list ltm pool /P/web; list ltm node",
    ] {
        assert!(only_reads(read), "{read}");
    }
    for other in [
        CHANGE,
        "",
        "cd /P; delete ltm pool web",
        "run util bash -c id",
        "list ltm pool; save sys config",
    ] {
        assert!(!only_reads(other), "{other}");
    }
}

#[test]
fn explicit_bash_proves_the_login_on_the_same_authenticated_session() {
    let fixture = Fixture::new();
    let route = BashSsh::new(fixture.ssh.clone());
    let call = Call::new();
    let request = ShellRequest::new("printf fixture");
    route.read(&call, &request).unwrap();
    route.run(&call, &request).unwrap();
    route.read(&call, &request).unwrap();
    assert_eq!(fixture.seen.connections(), [1, 1, 2]);
    assert_eq!(&*fixture.seen.bash_probes.lock().unwrap(), &[1, 1, 2]);
    assert_eq!(fixture.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn explicit_bash_never_sends_the_operation_or_input_to_a_different_shell() {
    for tmsh_login in [true, false] {
        let fixture = Fixture::new();
        fixture.seen.tmsh_login.store(tmsh_login, Ordering::SeqCst);
        fixture
            .seen
            .non_bash_login
            .store(!tmsh_login, Ordering::SeqCst);
        let route = BashSsh::new(fixture.ssh.clone());
        let request = ShellRequest::new("tmsh -q")
            .input("synthetic secret")
            .secret();
        let problem = route.run(&Call::new(), &request).unwrap_err();
        assert_eq!(problem.code, "bigip.transport.bash-login");
        assert_eq!(problem.delivery, bigip_call::Delivery::NotSent);
        assert_eq!(fixture.seen.connections(), [] as [usize; 0]);
        assert_eq!(
            fixture.seen.bash_probes.lock().unwrap().len(),
            usize::from(!tmsh_login),
        );
    }
}

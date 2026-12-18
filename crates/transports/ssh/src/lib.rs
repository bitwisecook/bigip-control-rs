// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! SSH for one device: exec, the tmsh login shell, and SFTP.
//!
//! The client runs in this process, so a host does not have to install `ssh`,
//! `scp` or `sshpass`. The caller supplies a password and an OpenSSH
//! known-hosts file. [`SshConnection`] is a [`TmshCarrier`] and a
//! [`ShellCarrier`]: it finds the login shell of the account, and runs each
//! request in the form that the shell accepts.
//!
//! The functions are synchronous. Each exchange uses a private Tokio runtime
//! with one thread.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_transport::{
    FileCarrier, ShellCarrier, ShellReply, ShellRequest, TmshCarrier, TmshReply, TmshRequest,
};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::{PublicKeyOrCertificate, known_hosts, ssh_key};
use russh::{ChannelMsg, MethodKind, Preferred, kex};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use serde::Deserialize;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

pub use russh::Disconnect;

/// The limit of one tmsh or shell request when the call has no deadline.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Settings for password authentication to one appliance.
///
/// If the host is not in `known_hosts`, the first connection records its key.
/// If the key of a known host changes, the connection fails.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SshConnection {
    pub host: String,
    pub username: String,
    pub password: String,
    pub known_hosts: PathBuf,
    #[serde(default = "default_port")]
    pub port: u16,
}

impl fmt::Debug for SshConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SshConnection")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("known_hosts", &self.known_hosts)
            .finish_non_exhaustive()
    }
}

const fn default_port() -> u16 {
    22
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SshError {
    /// An attack is possible, or the device has a new image or a new key. If the
    /// new key is correct, remove the old line from the file.
    #[error("the key of host {host} is different from {}:{line}", path.display())]
    HostKeyChanged {
        host: String,
        path: PathBuf,
        line: usize,
    },
    /// The file has an unreadable line, or it cannot record the key of a new
    /// host.
    #[error("cannot check or record the key of host {host} in {}", path.display())]
    KnownHosts {
        host: String,
        path: PathBuf,
        source: Box<russh::keys::Error>,
    },
    #[error("host {0} sent a certificate, which is not supported")]
    HostCertificate(String),
    #[error("host {host} refused the password of user {username}")]
    Password { host: String, username: String },
    #[error("SSH failed")]
    Protocol(#[from] russh::Error),
    #[error("the file transfer failed")]
    Transfer(#[from] russh_sftp::client::error::Error),
    #[error("cannot start SSH or read a file")]
    Io(#[from] std::io::Error),
    #[error("{command}: exit status {status}: {output}")]
    Command {
        command: String,
        status: u32,
        output: String,
    },
    /// An incomplete output can look like a configuration without an object.
    #[error("{command}: {fault}")]
    Output {
        command: String,
        fault: &'static str,
    },
    /// The archive that the device saved cannot be read.
    #[error("cannot read the configuration in the archive")]
    Archive(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("the SSH exchange did not finish in {0:?}")]
    Timeout(Duration),
    /// The library could not delete a file that it saved. If the save did not
    /// finish, the file is possibly not there.
    #[error("{path} can still be on the appliance, and it can contain private keys. Delete it")]
    Kept { path: String, source: Box<SshError> },
}

/// Accepts the key of a known host, and records the key of a new host, as
/// `StrictHostKeyChecking=accept-new` does.
///
/// If the file cannot record a new key, this refuses the connection. Otherwise
/// the host looks new each time, and a changed key is never found.
///
/// # Errors
/// [`SshError::HostKeyChanged`] for a changed key, and
/// [`SshError::KnownHosts`] if the file cannot check or record the key.
pub fn check_host_key(
    host: &str,
    port: u16,
    key: &ssh_key::PublicKey,
    path: &Path,
) -> Result<(), SshError> {
    let recorded = match known_hosts::check_known_hosts_path(host, port, key, path) {
        Ok(false) => known_hosts::learn_known_hosts_path(host, port, key, path),
        result => result.map(|_| ()),
    };
    recorded.map_err(|source| match source {
        russh::keys::Error::KeyChanged { line } => SshError::HostKeyChanged {
            host: host.into(),
            path: path.into(),
            line,
        },
        source => SshError::KnownHosts {
            host: host.into(),
            path: path.into(),
            source: Box::new(source),
        },
    })
}

/// Checks the key of the host with the known-hosts file.
#[derive(Debug)]
pub struct HostKeyPolicy {
    host: String,
    port: u16,
    known_hosts: PathBuf,
}

impl client::Handler for HostKeyPolicy {
    type Error = SshError;

    fn check_server_key(
        &mut self,
        presented: &PublicKeyOrCertificate,
    ) -> impl Future<Output = Result<bool, Self::Error>> {
        std::future::ready(match presented {
            PublicKeyOrCertificate::PublicKey { key, .. } => {
                check_host_key(&self.host, self.port, key, &self.known_hosts).map(|()| true)
            }
            PublicKeyOrCertificate::Certificate(_) => {
                Err(SshError::HostCertificate(self.host.clone()))
            }
        })
    }
}

/// One open session.
pub type Session = client::Handle<HostKeyPolicy>;

/// Adds the key exchanges with a NIST curve at the end of the list. Some BIG-IP
/// systems accept no other, and `russh` does not offer them by default.
fn config() -> client::Config {
    let mut preferred = Preferred::DEFAULT;
    preferred
        .kex
        .to_mut()
        .extend([kex::ECDH_SHA2_NISTP256, kex::ECDH_SHA2_NISTP384]);
    client::Config {
        preferred,
        ..client::Config::default()
    }
}

/// Opens a session and logs in.
///
/// # Errors
/// Returns an error if the host key, the connection or the login fails.
pub async fn connect(to: &SshConnection) -> Result<Session, SshError> {
    let policy = HostKeyPolicy {
        host: to.host.clone(),
        port: to.port,
        known_hosts: to.known_hosts.clone(),
    };
    let address = (to.host.as_str(), to.port);
    let mut session = client::connect(Arc::new(config()), address, policy).await?;
    if log_in(&mut session, to).await? {
        Ok(session)
    } else {
        Err(SshError::Password {
            host: to.host.clone(),
            username: to.username.clone(),
        })
    }
}

/// Sends the password with the method that the appliance accepts. Some BIG-IP
/// systems accept it only as the answer to a question.
async fn log_in(session: &mut Session, to: &SshConnection) -> Result<bool, SshError> {
    let remaining = match session
        .authenticate_password(&to.username, &to.password)
        .await?
    {
        AuthResult::Success => return Ok(true),
        AuthResult::Failure {
            remaining_methods, ..
        } => remaining_methods,
    };
    if !remaining.contains(&MethodKind::KeyboardInteractive) {
        return Ok(false);
    }
    let mut reply = session
        .authenticate_keyboard_interactive_start(&to.username, None)
        .await?;
    let mut sent = false;
    loop {
        let answers = match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => match &prompts[..] {
                [] => Vec::new(),
                // A second question, for example for a new password, has no answer.
                [prompt] if !prompt.echo && !sent => {
                    sent = true;
                    vec![to.password.clone()]
                }
                _ => return Ok(false),
            },
        };
        reply = session
            .authenticate_keyboard_interactive_respond(answers)
            .await?;
    }
}

/// The complete output of one command.
#[derive(Debug)]
pub struct Finished {
    /// The output.
    pub stdout: Vec<u8>,
    /// The error output.
    pub stderr: Vec<u8>,
    /// The exit status, if the server gave one.
    pub status: Option<u32>,
}

impl Finished {
    /// Returns the text that explains a failure.
    #[must_use]
    pub fn message(&self) -> String {
        [&self.stderr, &self.stdout]
            .map(|output| String::from_utf8_lossy(output).trim().to_owned())
            .into_iter()
            .find(|output| !output.is_empty())
            .unwrap_or_default()
    }
}

/// Starts a command, or the login shell if there is none, and waits for its
/// end. `name` identifies it in an error.
///
/// # Errors
/// Returns an error if the channel fails or the output is too large.
pub async fn exchange(
    session: &Session,
    name: &str,
    command: Option<&str>,
    input: Option<&str>,
) -> Result<Finished, SshError> {
    const LIMIT: usize = 8 * 1024 * 1024;
    let mut channel = session.channel_open_session().await?;
    match command {
        Some(command) => channel.exec(true, command).await?,
        None => channel.request_shell(true).await?,
    }
    if let Some(input) = input {
        channel.data(input.as_bytes()).await?;
        channel.eof().await?;
    }

    let mut finished = Finished {
        stdout: Vec::new(),
        stderr: Vec::new(),
        status: None,
    };
    while let Some(message) = channel.wait().await {
        match message {
            ChannelMsg::Data { data } => finished.stdout.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, .. } => finished.stderr.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => finished.status = Some(exit_status),
            _ => {}
        }
        if finished.stdout.len() + finished.stderr.len() > LIMIT {
            return Err(SshError::Output {
                command: name.into(),
                fault: "the output is larger than 8 MiB",
            });
        }
    }
    Ok(finished)
}

/// Runs a command, and fails on an exit status other than 0.
///
/// # Errors
/// Returns [`SshError::Command`] for a failure of the command.
pub async fn run_command(session: &Session, command: &str) -> Result<(), SshError> {
    let finished = exchange(session, command, Some(command), None).await?;
    match finished.status {
        Some(status) if status != 0 => Err(SshError::Command {
            command: command.into(),
            status,
            output: finished.message(),
        }),
        _ => Ok(()),
    }
}

/// Returns true if the login shell of the account is tmsh. Then the server
/// gives each command to tmsh, which does not know the command `tmsh`.
///
/// The probe does nothing in a shell, and tmsh refuses it.
///
/// # Errors
/// Returns an error if the probe fails or the shell is not known.
pub async fn has_tmsh_login(session: &Session) -> Result<bool, SshError> {
    const PROBE: &str = "true";
    let finished = exchange(session, PROBE, Some(PROBE), None).await?;
    if finished.status == Some(0) && finished.stderr.is_empty() {
        return Ok(false);
    }
    let message = finished.message();
    if message.contains("unexpected argument") && message.contains("\"true\"") {
        return Ok(true);
    }
    Err(SshError::Output {
        command: PROBE.into(),
        fault: "the login shell is not a shell or tmsh",
    })
}

/// Runs one exchange on a runtime of its own, because the callers are not
/// asynchronous.
///
/// # Errors
/// Returns the error of the work, or an error if no runtime starts.
pub fn run<T>(work: impl Future<Output = Result<T, SshError>>) -> Result<T, SshError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(work)
}

/// One limit for all the parts of an exchange.
#[derive(Clone, Copy, Debug)]
pub struct Deadline {
    start: Instant,
    limit: Option<Duration>,
}

impl Deadline {
    /// A deadline that starts now.
    pub fn after(limit: impl Into<Option<Duration>>) -> Self {
        Self {
            start: Instant::now(),
            limit: limit.into(),
        }
    }

    /// Runs the work within the time that is left.
    ///
    /// # Errors
    /// [`SshError::Timeout`] after the deadline.
    pub async fn apply<T>(
        self,
        work: impl Future<Output = Result<T, SshError>>,
    ) -> Result<T, SshError> {
        let Some(limit) = self.limit else {
            return work.await;
        };
        tokio::time::timeout(limit.saturating_sub(self.start.elapsed()), work)
            .await
            .map_err(|_| SshError::Timeout(limit))?
    }
}

async fn sftp(session: &Session) -> Result<SftpSession, SshError> {
    let channel = session.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    Ok(SftpSession::new(channel.into_stream()).await?)
}

/// Deletes files over SFTP. A file that is not there is not a failure.
///
/// # Errors
/// Returns an error if a deletion fails.
pub async fn delete_files(session: &Session, paths: &[&str]) -> Result<(), SshError> {
    use russh_sftp::client::error::Error::Status;

    let sftp = sftp(session).await?;
    for path in paths {
        match sftp.remove_file(*path).await {
            Err(Status(status)) if status.status_code == StatusCode::NoSuchFile => {}
            result => result?,
        }
    }
    Ok(())
}

/// Copies a file over SFTP.
///
/// # Errors
/// Returns an error if the transfer fails.
pub async fn sftp_download(session: &Session, remote_path: &str) -> Result<Vec<u8>, SshError> {
    let sftp = sftp(session).await?;
    let mut file = sftp.open_with_flags(remote_path, OpenFlags::READ).await?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).await?;
    Ok(bytes)
}

/// Writes a file over SFTP, and replaces a file at the path.
///
/// # Errors
/// Returns an error if the transfer fails.
pub async fn sftp_upload(
    session: &Session,
    remote_path: &str,
    bytes: &[u8],
) -> Result<(), SshError> {
    let sftp = sftp(session).await?;
    let flags = OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE;
    let mut file = sftp.open_with_flags(remote_path, flags).await?;
    file.write_all(bytes).await?;
    file.shutdown().await?;
    Ok(())
}

/// The form of a request for the login shell of the account.
fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

fn problem(error: &SshError, sent: bool) -> Problem {
    let class = match error {
        SshError::HostKeyChanged { .. } | SshError::HostCertificate(_) => Class::Integrity,
        SshError::KnownHosts { .. } => Class::Invalid,
        SshError::Password { .. } => Class::Unauthenticated,
        SshError::Timeout(_) => Class::Deadline,
        _ => Class::Unavailable,
    };
    let problem = Problem::new(class, "bigip.transport.ssh", error.to_string());
    if sent {
        problem.delivered(Delivery::MaybeDelivered)
    } else {
        problem
    }
}

fn limit(call: &Call) -> Duration {
    call.remaining().unwrap_or(DEFAULT_TIMEOUT)
}

/// Runs one exchange, and says if the request possibly left this host.
fn exchange_once(
    to: &SshConnection,
    call: &Call,
    form: impl AsyncFnOnce(&Session, bool) -> Result<(Option<String>, Option<Vec<u8>>), SshError>,
) -> Result<Finished, Problem> {
    call.check()?;
    let sent = std::cell::Cell::new(false);
    let finished = run(Deadline::after(limit(call)).apply(async {
        let session = connect(to).await?;
        let is_tmsh = has_tmsh_login(&session).await?;
        let (command, input) = form(&session, is_tmsh).await?;
        sent.set(true);
        exchange_bytes(&session, command.as_deref(), input.as_deref()).await
    }));
    finished.map_err(|error| problem(&error, sent.get()))
}

/// Starts a command, or the login shell if there is none, with bytes as its
/// input.
async fn exchange_bytes(
    session: &Session,
    command: Option<&str>,
    input: Option<&[u8]>,
) -> Result<Finished, SshError> {
    const LIMIT: usize = 8 * 1024 * 1024;
    let name = command.unwrap_or("the login shell");
    let mut channel = session.channel_open_session().await?;
    match command {
        Some(command) => channel.exec(true, command).await?,
        None => channel.request_shell(true).await?,
    }
    if let Some(input) = input {
        channel.data(input).await?;
        channel.eof().await?;
    }
    let mut finished = Finished {
        stdout: Vec::new(),
        stderr: Vec::new(),
        status: None,
    };
    while let Some(message) = channel.wait().await {
        match message {
            ChannelMsg::Data { data } => finished.stdout.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, .. } => finished.stderr.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => finished.status = Some(exit_status),
            _ => {}
        }
        if finished.stdout.len() + finished.stderr.len() > LIMIT {
            return Err(SshError::Output {
                command: name.into(),
                fault: "the output is larger than 8 MiB",
            });
        }
    }
    Ok(finished)
}

fn exit(status: Option<u32>) -> Option<i32> {
    status.and_then(|status| i32::try_from(status).ok())
}

/// Runs tmsh in the form that the login shell accepts. With a tmsh login, the
/// server gives the exec command to tmsh, and the input form goes to the login
/// shell. With a bash login, the command goes to `tmsh -q -c`, and the input
/// to `tmsh -q`.
/// SFTP: an administrator with a bash login only.
impl FileCarrier for SshConnection {
    fn put(&self, call: &Call, path: &str, bytes: &[u8]) -> Result<(), Problem> {
        call.check()?;
        run(Deadline::after(limit(call)).apply(async {
            let session = connect(self).await?;
            sftp_upload(&session, path, bytes).await
        }))
        .map_err(|error| problem(&error, true))
    }

    fn get(&self, call: &Call, path: &str, limit_bytes: u64) -> Result<Vec<u8>, Problem> {
        call.check()?;
        let bytes = run(Deadline::after(limit(call)).apply(async {
            let session = connect(self).await?;
            let sftp = sftp(&session).await?;
            let size = sftp.metadata(path).await?.size.unwrap_or(0);
            if size > limit_bytes {
                return Ok(None);
            }
            sftp_download(&session, path).await.map(Some)
        }))
        .map_err(|error| match &error {
            SshError::Transfer(russh_sftp::client::error::Error::Status(status))
                if status.status_code == StatusCode::NoSuchFile =>
            {
                Problem::new(
                    Class::NotFound,
                    "bigip.file.absent",
                    format!("{path} is absent"),
                )
                .delivered(Delivery::Answered)
            }
            _ => problem(&error, false),
        })?;
        bytes.ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.file.limit",
                format!("{path} is larger than the limit of {limit_bytes} bytes"),
            )
            .delivered(Delivery::Answered)
        })
    }

    fn remove(&self, call: &Call, path: &str) -> Result<(), Problem> {
        call.check()?;
        run(Deadline::after(limit(call)).apply(async {
            let session = connect(self).await?;
            delete_files(&session, &[path]).await
        }))
        .map_err(|error| problem(&error, true))
    }
}

impl TmshCarrier for SshConnection {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let finished = exchange_once(self, call, async |_, is_tmsh| {
            Ok(match (is_tmsh, &request.command, &request.input) {
                (true, Some(command), _) => (Some(command.clone()), None),
                (true, None, Some(input)) => (None, Some(input.clone().into_bytes())),
                (false, Some(command), _) => {
                    (Some(format!("tmsh -q -c {}", shell_quote(command))), None)
                }
                (false, None, Some(input)) => {
                    (Some("tmsh -q".into()), Some(input.clone().into_bytes()))
                }
                (_, None, None) => {
                    return Err(SshError::Output {
                        command: "tmsh".into(),
                        fault: "the request has no command and no input",
                    });
                }
            })
        })?;
        Ok(TmshReply {
            stdout: String::from_utf8_lossy(&finished.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&finished.stderr).into_owned(),
            exit: exit(finished.status),
        })
    }
}

/// Runs a command in the shell of the device. With a tmsh login, it goes
/// through `run util bash -c`, which gives exit status 0 for any script, so the
/// command adds its status as the last line of the output. tmsh changes the
/// quoting of the script, such as a command substitution in double quotes,
/// so the script goes encoded, and bash decodes it. The input stays on the
/// standard input.
impl ShellCarrier for SshConnection {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        const TRAILER: &str = "__bigip_shell_status=";
        let mut wrapped = false;
        let finished = exchange_once(self, call, async |_, is_tmsh| {
            let input = request.input.clone();
            if is_tmsh {
                wrapped = true;
                let script = format!(
                    "( {}\n); printf '\\n{TRAILER}%s\\n' \"$?\"\n",
                    request.command
                );
                let encoded = base64::engine::Engine::encode(
                    &base64::engine::general_purpose::STANDARD,
                    script,
                );
                let line = format!("bash <(echo {encoded} | base64 -d)");
                Ok((
                    Some(format!("run util bash -c {}", shell_quote(&line))),
                    input,
                ))
            } else {
                Ok((Some(request.command.clone()), input))
            }
        })?;
        let mut reply = ShellReply {
            stdout: finished.stdout,
            stderr: finished.stderr,
            exit: exit(finished.status),
        };
        if wrapped {
            let text = String::from_utf8_lossy(&reply.stdout).into_owned();
            let (output, status) = text.rsplit_once(&format!("\n{TRAILER}")).ok_or_else(|| {
                Problem::new(
                    Class::Unavailable,
                    "bigip.transport.ssh",
                    "the shell status is missing",
                )
                .delivered(Delivery::MaybeDelivered)
            })?;
            reply.exit = status.trim().parse().ok();
            reply.stdout = output.as_bytes().to_vec();
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    // Public keys from the test data of `russh`. They are not secrets.
    const KEY_A: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ";
    const KEY_B: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIA6rWI3G1sz07DnfFlrouTcysQlj2P+jpNSOEWD9OJ3X";

    fn key(base64: &str) -> ssh_key::PublicKey {
        russh::keys::parse_public_key_base64(base64).expect("parse test public key")
    }

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let mut path = std::env::temp_dir();
            path.push(format!("f5-cli-ssh-known-hosts-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn known_hosts(&self) -> PathBuf {
            self.path.join("known_hosts")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn check(dir: &TempDir, host: &str, port: u16, base64: &str) -> Result<(), SshError> {
        check_host_key(host, port, &key(base64), &dir.known_hosts())
    }

    #[test]
    fn a_new_host_is_recorded_and_then_known() {
        let dir = TempDir::new();
        check(&dir, "bigip.example.com", 22, KEY_A).expect("a new host");
        let recorded = std::fs::read(dir.known_hosts()).expect("read the file");
        check(&dir, "bigip.example.com", 22, KEY_A).expect("a known host");
        assert_eq!(std::fs::read(dir.known_hosts()).unwrap(), recorded);
    }

    #[test]
    fn a_new_installation_has_no_directory_and_no_file() {
        let dir = TempDir::new();
        let path = dir.path.join("does-not-exist").join("known_hosts");
        check_host_key("bigip.example.com", 22, &key(KEY_A), &path).expect("a new host");
        assert!(path.is_file());
    }

    #[test]
    fn a_changed_key_is_refused_with_its_line() {
        let dir = TempDir::new();
        check(&dir, "other.example.com", 22, KEY_A).expect("a new host");
        check(&dir, "bigip.example.com", 22, KEY_A).expect("a new host");
        let error = check(&dir, "bigip.example.com", 22, KEY_B).expect_err("a changed key");
        let SshError::HostKeyChanged { path, line, .. } = error else {
            panic!("{error:?}");
        };
        let recorded = std::fs::read_to_string(path).expect("read the file");
        let line = recorded.lines().nth(line - 1).expect("the line");
        assert!(line.starts_with("bigip.example.com "), "{line}");
    }

    #[test]
    fn the_key_of_one_host_or_port_has_no_effect_on_another() {
        let dir = TempDir::new();
        check(&dir, "bigip-a.example.com", 2222, KEY_A).expect("a new host");
        check(&dir, "bigip-b.example.com", 2222, KEY_B).expect("a different host");
        check(&dir, "bigip-a.example.com", 22, KEY_B).expect("a different port");
        check(&dir, "bigip-a.example.com", 2222, KEY_A).expect("a known host");
    }

    #[test]
    fn a_key_that_cannot_be_recorded_is_refused() {
        let dir = TempDir::new();
        // The parent is a file, so no user can create the directory. A
        // permission bit does not stop root.
        let blocked = dir.path.join("blocked");
        std::fs::write(&blocked, b"not a directory").expect("create blocking file");
        let path = blocked.join("known_hosts");
        assert!(matches!(
            check_host_key("bigip.example.com", 22, &key(KEY_A), &path),
            Err(SshError::KnownHosts { .. })
        ));
    }

    #[test]
    fn debug_output_has_no_password() {
        let connection = SshConnection {
            host: "bigip.example.com".into(),
            username: "reader".into(),
            password: "not-for-a-log".into(),
            known_hosts: "known_hosts".into(),
            port: 22,
        };
        let text = format!("{connection:?}");
        assert!(text.contains("reader") && !text.contains("not-for-a-log"));
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! SSH transport for tmsh reads and for configuration files.
//!
//! The client runs in this process, so a host does not have to install `ssh`,
//! `scp` or `sshpass`. Files come over SFTP. The caller supplies a password and
//! an OpenSSH known-hosts file.
//!
//! [`fetch`] is synchronous. It uses a private Tokio runtime with one thread.

use std::cell::Cell;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::{PublicKeyOrCertificate, known_hosts, ssh_key};
use russh::{ChannelMsg, Disconnect, MethodKind, Preferred, kex};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use serde::Deserialize;
use tokio::io::AsyncReadExt as _;

use crate::appliance::UcsName;
use crate::managed::tmsh::{Change, ChangeError, ChangeTransport, has_only_warnings};
use crate::managed::{ReadError, TmshList, TmshTransport};

const TMSH_TIMEOUT: Duration = Duration::from_secs(30);

/// The limit to delete files. It is separate from the limit of the caller,
/// because a slow copy must not leave private keys on the appliance.
const DELETE_TIMEOUT: Duration = Duration::from_secs(30);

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
    #[error("cannot read the configuration in the archive")]
    Archive(#[from] bigip_archive::UcsError),
    #[error("the SSH exchange did not finish in {0:?}")]
    Timeout(Duration),
    /// The library could not delete a file that it saved. If the save did not
    /// finish, the file is possibly not there.
    #[error("{path} can still be on the appliance, and it can contain private keys. Delete it")]
    Kept { path: String, source: Box<SshError> },
}

struct Save {
    command: String,
    written_to: String,
    /// Files that the command can also write, and that this does not copy.
    also_written: Vec<String>,
}

fn scf_save(name: &UcsName) -> Save {
    Save {
        command: format!("tmsh save sys config file {name} no-passphrase"),
        written_to: format!("/var/local/scf/{name}.scf"),
        // F5 documents a `.tar` file beside the text, but not its full name. It
        // contains the files that the configuration refers to.
        also_written: ["scf.tar", "tar"]
            .map(|extension| format!("/var/local/scf/{name}.{extension}"))
            .into(),
    }
}

fn ucs_save(name: &UcsName) -> Save {
    Save {
        command: format!("tmsh save sys ucs {name}"),
        written_to: format!("/var/local/ucs/{name}.ucs"),
        also_written: Vec::new(),
    }
}

/// Accepts the key of a known host, and records the key of a new host, as
/// `StrictHostKeyChecking=accept-new` does.
///
/// If the file cannot record a new key, this refuses the connection. Otherwise
/// the host looks new each time, and a changed key is never found.
fn check_host_key(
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

struct HostKeyPolicy {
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

type Session = client::Handle<HostKeyPolicy>;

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

async fn connect(to: &SshConnection) -> Result<Session, SshError> {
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

struct Finished {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    status: Option<u32>,
}

impl Finished {
    /// Returns the text that explains a failure.
    fn message(&self) -> String {
        [&self.stderr, &self.stdout]
            .map(|output| String::from_utf8_lossy(output).trim().to_owned())
            .into_iter()
            .find(|output| !output.is_empty())
            .unwrap_or_default()
    }
}

/// Starts a command, or the login shell if there is none, and waits for its
/// end. `name` identifies it in an error.
async fn exchange(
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

async fn run_command(session: &Session, command: &str) -> Result<(), SshError> {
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
async fn has_tmsh_login(session: &Session) -> Result<bool, SshError> {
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
fn run<T>(work: impl Future<Output = Result<T, SshError>>) -> Result<T, SshError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(work)
}

/// One limit for all the parts of an exchange.
#[derive(Clone, Copy)]
struct Deadline {
    start: Instant,
    limit: Option<Duration>,
}

impl Deadline {
    fn after(limit: impl Into<Option<Duration>>) -> Self {
        Self {
            start: Instant::now(),
            limit: limit.into(),
        }
    }

    async fn apply<T>(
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

impl TmshTransport for SshConnection {
    fn list(&self, request: &TmshList) -> Result<String, ReadError> {
        let command = request.shell_command();
        let finished = run(Deadline::after(TMSH_TIMEOUT).apply(async {
            let session = connect(self).await?;
            let finished = exchange(&session, command, Some(command), None).await?;
            if finished.message().contains("\"tmsh\"") && has_tmsh_login(&session).await? {
                let tmsh = request.tmsh_command();
                return exchange(&session, command, Some(&tmsh), None).await;
            }
            Ok(finished)
        }))?;
        let incomplete = |fault| SshError::Output {
            command: command.into(),
            fault,
        };
        let status = finished
            .status
            .ok_or_else(|| incomplete("the command gave no exit status"))?;
        if status != 0 || !has_only_warnings(&finished.stderr) {
            return Err(ReadError::TmshRefused(
                finished.message().chars().take(512).collect(),
            ));
        }
        // The trait has the warnings in the output. Each of them is a full line.
        let mut output = finished.stderr;
        if output.last().is_some_and(|end| *end != b'\n') {
            output.push(b'\n');
        }
        output.extend(finished.stdout);
        Ok(String::from_utf8(output).map_err(|_| incomplete("the output is not UTF-8"))?)
    }
}

/// A server gives a command to the login shell, so the form of a change depends
/// on that shell. This finds the shell with a command that does nothing.
impl ChangeTransport for SshConnection {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        let name = change.to_string();
        let sent = Cell::new(false);
        let exchanged = run(Deadline::after(change.limit()).apply(async {
            let session = connect(self).await?;
            let is_tmsh = has_tmsh_login(&session).await?;
            // tmsh gives an exit status for a command, but not for input. A
            // transaction and a secret go as input.
            let (command, input) = if let (true, Some(command)) = (is_tmsh, change.tmsh_command()) {
                (Some(command), None)
            } else if is_tmsh {
                let input = change.tmsh_input().ok_or_else(|| SshError::Output {
                    command: name.clone(),
                    fault: "this change needs an account with a shell, not tmsh",
                })?;
                (None, Some(input))
            } else {
                (Some(change.shell_command()), change.input())
            };
            sent.set(true);
            let finished = exchange(&session, &name, command, input).await?;
            Ok((is_tmsh, finished))
        }));
        let (is_tmsh, finished) = match exchanged {
            Ok(exchanged) => exchanged,
            Err(error) if sent.get() => return Err(change.uncertain(error.into())),
            Err(error) => return Err(change.not_sent(error.into())),
        };
        match finished.status {
            // tmsh gives status 0 for input, and `run util bash` gives status 0
            // for any script. The error output then shows the failure.
            Some(0) if is_tmsh && !has_only_warnings(&finished.stderr) => {
                Err(change.refused(finished.message()))
            }
            Some(0) => Ok(String::from_utf8_lossy(&finished.stdout).into_owned()),
            Some(1) => Err(change.refused(finished.message())),
            status => Err(change.uncertain(ReadError::Ssh(match status {
                Some(status) => SshError::Command {
                    command: name,
                    status,
                    output: finished.message(),
                },
                None => SshError::Output {
                    command: name,
                    fault: "the command gave no exit status",
                },
            }))),
        }
    }
}

async fn sftp(session: &Session) -> Result<SftpSession, SshError> {
    let channel = session.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    Ok(SftpSession::new(channel.into_stream()).await?)
}

/// Saves a file on the appliance, copies it, and deletes it from the appliance.
async fn collect_file(
    session: &Session,
    save: &Save,
    deadline: Deadline,
) -> Result<Vec<u8>, SshError> {
    let kept = |source| SshError::Kept {
        path: save.written_to.clone(),
        source: Box::new(source),
    };
    let saved = deadline.apply(run_command(session, &save.command)).await;
    saved.map_err(|error| match error {
        // The appliance refused the command, so there is no new file. A file
        // with this name is not from this exchange.
        SshError::Command { .. } => error,
        error => kept(error),
    })?;
    let copied = deadline
        .apply(sftp_download(session, &save.written_to))
        .await;
    let deleted = Deadline::after(DELETE_TIMEOUT)
        .apply(delete_files(session, save))
        .await;
    match (copied, deleted) {
        (copied, Ok(())) => copied,
        (Err(source), Err(_)) | (Ok(_), Err(source)) => Err(kept(source)),
    }
}

async fn delete_files(session: &Session, save: &Save) -> Result<(), SshError> {
    use russh_sftp::client::error::Error::Status;

    let sftp = sftp(session).await?;
    for path in [&save.written_to].into_iter().chain(&save.also_written) {
        match sftp.remove_file(path.as_str()).await {
            Err(Status(status)) if status.status_code == StatusCode::NoSuchFile => {}
            result => result?,
        }
    }
    Ok(())
}

async fn sftp_download(session: &Session, remote_path: &str) -> Result<Vec<u8>, SshError> {
    let sftp = sftp(session).await?;
    let mut file = sftp.open_with_flags(remote_path, OpenFlags::READ).await?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).await?;
    Ok(bytes)
}

/// The files to save on the appliance and copy from it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Collect {
    Scf,
    Ucs,
    Both,
}

/// The running configuration of an appliance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Collected {
    /// The configuration text. For [`Collect::Ucs`], it comes from the archive.
    pub scf: String,
    /// The archive, if the caller asked for it.
    pub ucs: Option<Vec<u8>>,
}

/// Saves the running configuration on the appliance, copies it over SSH, and
/// deletes the new files from the appliance.
///
/// `name` is the name of the new files. Use a name that is not on the appliance,
/// because a file with this name is replaced and then deleted. `limit` is for
/// the full exchange, but not for the deletion.
///
/// # Errors
/// Returns an error if a connection, login, command, download or conversion
/// fails, or if the exchange takes too long. Returns [`SshError::Kept`] if a new
/// file can still be on the appliance.
pub fn fetch(
    from: &SshConnection,
    collect: Collect,
    name: &UcsName,
    limit: Option<Duration>,
) -> Result<Collected, SshError> {
    let deadline = Deadline::after(limit);
    run(async {
        let session = deadline.apply(connect(from)).await?;
        let copy = async |save: Save| collect_file(&session, &save, deadline).await;
        let scf = match collect {
            Collect::Scf | Collect::Both => Some(copy(scf_save(name)).await?),
            Collect::Ucs => None,
        };
        let ucs = match collect {
            Collect::Ucs | Collect::Both => Some(copy(ucs_save(name)).await?),
            Collect::Scf => None,
        };
        let scf = match (scf, &ucs) {
            (None, Some(archive)) => bigip_archive::ucs_to_scf(archive, false)?,
            (scf, _) => String::from_utf8_lossy(&scf.unwrap_or_default()).into_owned(),
        };
        // The files are here, so a failure to close the session has no effect.
        let _ = session
            .disconnect(Disconnect::ByApplication, "", "en")
            .await;
        Ok(Collected { scf, ucs })
    })
}

/// Saves a UCS archive on the appliance, copies it over SSH, and deletes it from
/// the appliance.
///
/// # Errors
/// Returns an error if a connection, login, command, download or deletion
/// fails.
pub(crate) fn fetch_ucs(from: &SshConnection, name: &UcsName) -> Result<Vec<u8>, SshError> {
    run(async {
        let session = connect(from).await?;
        collect_file(&session, &ucs_save(name), Deadline::after(None)).await
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn scf_save_builds_tmsh_command_and_path() {
        let save = scf_save(&"f5_fetch_1".parse().unwrap());
        assert_eq!(
            save.command,
            "tmsh save sys config file f5_fetch_1 no-passphrase"
        );
        assert_eq!(save.written_to, "/var/local/scf/f5_fetch_1.scf");
        assert_eq!(
            save.also_written,
            [
                "/var/local/scf/f5_fetch_1.scf.tar",
                "/var/local/scf/f5_fetch_1.tar"
            ]
        );
    }

    #[test]
    fn ucs_save_builds_tmsh_command_and_path() {
        let save = ucs_save(&"f5_fetch_1".parse().unwrap());
        assert_eq!(save.command, "tmsh save sys ucs f5_fetch_1");
        assert_eq!(save.written_to, "/var/local/ucs/f5_fetch_1.ucs");
    }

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

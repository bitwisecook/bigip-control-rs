// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! SSH for one device: exec, the tmsh login shell, and SFTP.
//!
//! The client runs in this process, so a host does not have to install `ssh`,
//! `scp` or `sshpass`. The caller supplies an OpenSSH known-hosts file and the
//! password. [`Ssh`] asks the credentials provider of its slot for the
//! password at each login, and keeps none. After a read, it keeps the
//! connection for a short time for the next request. [`SshConnection`] holds
//! the password itself, for the raw transport, and logs in for each request. Both are a [`TmshCarrier`], a
//! [`ShellCarrier`] and a [`FileCarrier`]: they find the login shell of the
//! account, and run each request in the form that the shell accepts.
//!
//! The functions are synchronous. Each connection uses a private Tokio runtime
//! with one thread.

mod reuse;
mod shell;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bigip_call::clock::Instant;
use bigip_call::credential::CredentialSlot;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_transport::{
    FileCarrier, ShellCarrier, ShellReply, ShellRequest, TmshCarrier, TmshReadCarrier, TmshReply,
    TmshRequest,
};
use reuse::{Kept, Open};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::{PublicKeyOrCertificate, known_hosts, ssh_key};
use russh::{Channel, ChannelMsg, MethodKind, Preferred, kex};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{OpenFlags, StatusCode};
use serde::Deserialize;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

pub use russh::Disconnect;
pub use shell::ShellSession;

/// The limit of one tmsh or shell request when the call has no deadline.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// The limit to resolve the name and to connect, as in the HTTPS transport.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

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

/// SSH to one appliance with the password that a credentials provider gives
/// at each login. It keeps no password.
///
/// A tmsh read leaves its connection open for the next request, for 10
/// seconds at most, and for 60 seconds after its login. A request that can
/// change the device ends the connection, so the next read logs in again.
/// Clones share the connection.
///
/// If the host is not in `known_hosts`, the first connection records its key.
/// If the key of a known host changes, the connection fails.
#[derive(Clone)]
pub struct Ssh {
    authority: String,
    host: String,
    port: u16,
    username: String,
    known_hosts: PathBuf,
    credentials: CredentialSlot,
    kept: Kept,
}

impl fmt::Debug for Ssh {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Ssh")
            .field("authority", &self.authority)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("known_hosts", &self.known_hosts)
            .field("credentials", &self.credentials)
            .finish_non_exhaustive()
    }
}

impl Ssh {
    /// SSH to an authority, such as `bigip.example`, `bigip.example:2222` or
    /// `[2001:db8::1]:22`, as `username`. The provider of the slot gets the
    /// authority as it is here.
    ///
    /// # Errors
    /// [`SshError::Authority`] for an authority that is not a host with an
    /// optional port.
    pub fn new(
        authority: &str,
        username: &str,
        known_hosts: impl Into<PathBuf>,
        credentials: CredentialSlot,
    ) -> Result<Self, SshError> {
        let (host, port) = split_authority(authority)?;
        Ok(Self {
            authority: authority.into(),
            host,
            port,
            username: username.into(),
            known_hosts: known_hosts.into(),
            credentials,
            kept: Kept::default(),
        })
    }

    /// The authority, as the program gave it.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The management host, without a port.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The account.
    #[must_use]
    pub fn username(&self) -> &str {
        &self.username
    }

    /// The place of the credentials provider.
    #[must_use]
    pub fn credentials(&self) -> &CredentialSlot {
        &self.credentials
    }

    /// Runs `work` with the login of one connection. The password lives only
    /// for this connection.
    fn with_login<T>(
        &self,
        call: &Call,
        work: impl FnOnce(&Login<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let password = self
            .credentials
            .resolve(call, &self.authority, &self.username)?;
        work(&Login {
            host: &self.host,
            port: self.port,
            username: &self.username,
            password: password.reveal(),
            known_hosts: &self.known_hosts,
        })
    }

    fn requests<T>(
        &self,
        call: &Call,
        work: impl FnOnce(&Requests<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        work(&Requests {
            kept: Some(&self.kept),
            open: &|| self.with_login(call, |login| Open::new(login, call)),
        })
    }
}

/// The host and the port of an authority, such as `bigip.example:2222` or
/// `[2001:db8::1]:830`.
fn split_authority(authority: &str) -> Result<(String, u16), SshError> {
    let invalid = || SshError::Authority(authority.into());
    // The user of the login is a setting of its own, not part of the authority.
    if authority.contains('@') {
        return Err(invalid());
    }
    let parsed: http::uri::Authority = authority.parse().map_err(|_| invalid())?;
    let host = parsed.host();
    let port = if host.len() == authority.len() {
        default_port()
    } else {
        parsed.port_u16().ok_or_else(invalid)?
    };
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    if host.is_empty() {
        return Err(invalid());
    }
    Ok((host.into(), port))
}

/// The settings of one login, with a password that lives only for it.
struct Login<'a> {
    host: &'a str,
    port: u16,
    username: &'a str,
    password: &'a str,
    known_hosts: &'a Path,
}

impl SshConnection {
    fn login(&self) -> Login<'_> {
        Login {
            host: &self.host,
            port: self.port,
            username: &self.username,
            password: &self.password,
            known_hosts: &self.known_hosts,
        }
    }

    fn requests<T>(
        &self,
        call: &Call,
        work: impl FnOnce(&Requests<'_>) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        work(&Requests {
            kept: None,
            open: &|| Open::new(&self.login(), call),
        })
    }
}

/// The already prepared forms of one tmsh exchange for the two login shells.
#[doc(hidden)]
pub struct TmshForms<'a> {
    pub shell_command: &'a str,
    pub shell_input: Option<&'a str>,
    pub tmsh_command: Option<&'a str>,
    pub tmsh_input: Option<&'a str>,
}

impl std::fmt::Debug for TmshForms<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("TmshForms").finish_non_exhaustive()
    }
}

impl SshConnection {
    /// Executes the form accepted by this login shell, once. The result
    /// includes whether the login shell was tmsh.
    /// # Errors
    /// The connection, supported form, or exchange failed.
    #[doc(hidden)]
    pub fn run_prepared_tmsh(
        &self,
        call: &Call,
        forms: &TmshForms<'_>,
    ) -> Result<(bool, Finished), Problem> {
        self.requests(call, |to| to.prepared(call, forms, &|| call.check()))
    }
}

impl Ssh {
    /// Executes the prepared form accepted by this account's login shell. After the
    /// login, `admit` can still refuse to send it.
    ///
    /// # Errors
    /// The connection, supported form, or exchange failed, or `admit` refused.
    #[doc(hidden)]
    pub fn run_prepared_tmsh(
        &self,
        call: &Call,
        forms: &TmshForms<'_>,
        admit: &dyn Fn() -> Result<(), Problem>,
    ) -> Result<(bool, Finished), Problem> {
        self.requests(call, |to| to.prepared(call, forms, admit))
    }
}

/// The bytes of a file from the appliance. They can have private keys, so
/// `Debug` gives only their number.
#[derive(Clone, PartialEq, Eq)]
pub struct Copied(pub Vec<u8>);

impl fmt::Debug for Copied {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Copied({} bytes)", self.0.len())
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SshError {
    /// The authority is not a host with an optional port.
    #[error("{0:?} is not a host with an optional port")]
    Authority(String),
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
    /// No connection, so nothing was sent: the name has no address, or the
    /// port refused the connection or gave no answer.
    #[error("cannot connect to {host} port {port}")]
    Connect {
        host: String,
        port: u16,
        source: std::io::Error,
    },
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
    /// This route needs an authenticated Bash login.
    #[error("the account did not prove a Bash login; no device command was sent")]
    BashLogin,
    /// An incomplete output can look like a configuration without an object.
    #[error("{command}: {fault}")]
    Output {
        command: String,
        fault: &'static str,
    },
    /// The db variable `security.configexport` of the device is `false`, so
    /// nothing was saved.
    #[error(
        "the db variable security.configexport is false, so the SDK exports no UCS or SCF without a passphrase; use a UCS with a passphrase, or set permit_unencrypted_export"
    )]
    ExportForbidden,
    /// The caller permitted an export without encryption, and the device did
    /// not make the file.
    #[error(
        "{0}; the db variable security.configexport of the device is false, and the SDK does not change it"
    )]
    ExportRefused(Box<SshError>),
    /// The device is in FIPS mode or Common Criteria mode, or its mode is not
    /// known, so nothing was saved.
    #[error(
        "{0}, so the SDK exports no UCS or SCF without encryption; collect a UCS with a passphrase, or set permit_unencrypted_export"
    )]
    Unencrypted(String),
    /// The passphrase is not one that BIG-IP can take. Nothing was sent.
    #[error(
        "the passphrase of a UCS has 1 to 256 characters: ASCII letters, digits, spaces and ! # % ( ) * + , - . = ? @ ^ _, with no space at the start or the end"
    )]
    Passphrase,
    /// The caller asked for an SCF with a passphrase. Nothing was sent.
    #[error("an SCF is not supported with a passphrase; use the UCS")]
    ScfPassphrase,
    /// The appliance has a file that the save would write over, so nothing was
    /// saved.
    #[error("{path} exists on the appliance, and the save would write over it; use another name")]
    Exists { path: String },
    /// The appliance accepted the command to save a file, and made no file.
    #[error("{path} was not saved: {output}")]
    NotSaved { path: String, output: String },
    /// The archive that the device saved cannot be read. The copy is complete,
    /// so the caller can keep it.
    #[error("cannot read the configuration in the archive")]
    Archive {
        source: Box<dyn std::error::Error + Send + Sync>,
        copy: Copied,
    },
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
        // A peer that is silent for 15 seconds has lost the connection. sshd
        // answers also while a command runs.
        keepalive_interval: Some(Duration::from_secs(5)),
        keepalive_max: 2,
        ..client::Config::default()
    }
}

/// Opens a session and logs in.
///
/// # Errors
/// Returns an error if the host key, the connection or the login fails.
pub async fn connect(to: &SshConnection) -> Result<Session, SshError> {
    connect_with(&to.login()).await
}

async fn connect_with(to: &Login<'_>) -> Result<Session, SshError> {
    let policy = HostKeyPolicy {
        host: to.host.into(),
        port: to.port,
        known_hosts: to.known_hosts.into(),
    };
    let address = (to.host, to.port);
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(address))
        .await
        .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
        .map_err(|source| SshError::Connect {
            host: to.host.into(),
            port: to.port,
            source,
        })?;
    let mut session = client::connect_stream(Arc::new(config()), stream, policy).await?;
    if log_in(&mut session, to).await? {
        Ok(session)
    } else {
        Err(SshError::Password {
            host: to.host.into(),
            username: to.username.into(),
        })
    }
}

/// Sends the password with the method that the appliance accepts. Some BIG-IP
/// systems accept it only as the answer to a question.
async fn log_in(session: &mut Session, to: &Login<'_>) -> Result<bool, SshError> {
    let remaining = match session
        .authenticate_password(to.username, to.password)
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
        .authenticate_keyboard_interactive_start(to.username, None)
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
                    vec![to.password.to_owned()]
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
    let channel = session.channel_open_session().await?;
    exchange_bytes(channel, name, command, input.map(str::as_bytes)).await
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
    if finished.status.is_none() {
        return Err(SshError::Output {
            command: PROBE.into(),
            fault: "the connection was lost before the login shell answered",
        });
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

/// Copies a file over SFTP, or through the shell when the SFTP server refuses
/// the read, as BIG-IP does in its folders of archives. `None` is a file that
/// is larger than the limit. Only a bash login has both.
///
/// # Errors
/// Returns an error if the transfer fails: the refusal of SFTP if the shell
/// cannot read the file either.
pub async fn download(
    session: &Session,
    path: &str,
    limit: u64,
) -> Result<Option<Vec<u8>>, SshError> {
    use russh_sftp::client::error::Error::Status;

    let copied = async {
        let size = sftp(session).await?.metadata(path).await?.size;
        if size.unwrap_or(0) > limit {
            return Ok(None);
        }
        sftp_download(session, path).await.map(Some)
    };
    match copied.await {
        Err(SshError::Transfer(Status(status))) if status.status_code != StatusCode::NoSuchFile => {
            shell_download(session, path, limit)
                .await?
                .ok_or(SshError::Transfer(Status(status)))
        }
        copied => copied,
    }
}

/// Copies a file with `dd`, in parts under the limit of the output. The outer
/// `None` is a file that the shell cannot read.
async fn shell_download(
    session: &Session,
    path: &str,
    limit: u64,
) -> Result<Option<Option<Vec<u8>>>, SshError> {
    const PART: usize = 4 * 1024 * 1024;
    let path = shell_quote(path);
    let read = async |command: String| {
        let finished = exchange(session, &command, Some(&command), None).await?;
        match finished.status {
            Some(status) => Ok((status == 0).then_some(finished.stdout)),
            None => Err(SshError::Output {
                command,
                fault: "the channel closed without an exit status",
            }),
        }
    };
    let Some(size) = read(format!("stat -L -c %s -- {path}")).await? else {
        return Ok(None);
    };
    let size = String::from_utf8_lossy(&size).trim().parse::<u64>();
    let Ok(size) = size else {
        return Ok(None);
    };
    if size > limit {
        return Ok(Some(None));
    }
    let mut bytes = Vec::new();
    for index in 0..size.div_ceil(PART as u64) {
        let command = format!("dd if={path} bs={PART} skip={index} count=1 2>/dev/null");
        let Some(part) = read(command).await? else {
            return Ok(None);
        };
        bytes.extend_from_slice(&part);
    }
    if bytes.len() as u64 != size {
        return Err(SshError::Output {
            command: format!("dd if={path}"),
            fault: "the file changed during the copy",
        });
    }
    Ok(Some(Some(bytes)))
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
        SshError::KnownHosts { .. } | SshError::Authority(_) | SshError::Passphrase => {
            Class::Invalid
        }
        SshError::ScfPassphrase | SshError::BashLogin => Class::Unsupported,
        SshError::Exists { .. } => Class::Conflict,
        SshError::Password { .. } => Class::Unauthenticated,
        SshError::ExportForbidden | SshError::ExportRefused(_) | SshError::Unencrypted(_) => {
            Class::Denied
        }
        SshError::Timeout(_) => Class::Deadline,
        _ => Class::Unavailable,
    };
    let code = match error {
        SshError::Connect { .. } => "bigip.transport.not-sent",
        SshError::BashLogin => "bigip.transport.bash-login",
        _ => "bigip.transport.ssh",
    };
    // A problem has no source, so its message has the reason.
    let message = match error {
        SshError::Connect { source, .. } => format!("{error}: {source}"),
        _ => error.to_string(),
    };
    let mut problem = Problem::new(class, code, message);
    if let SshError::Connect { source, .. } | SshError::Io(source) = error {
        problem = problem.os_error(source.kind());
    }
    if sent {
        problem.delivered(Delivery::MaybeDelivered)
    } else {
        problem
    }
}

fn limit(call: &Call) -> Duration {
    call.remaining().unwrap_or(DEFAULT_TIMEOUT)
}

/// The command and the input of one request.
type Form = (Option<String>, Option<Vec<u8>>);

/// True for a request that only lists or shows, also after a change of the
/// folder. A read in another form is only slower, because it logs in again.
fn only_reads(command: &str) -> bool {
    let mut words = command
        .split(';')
        .map(|part| part.split_whitespace().next());
    words.all(|word| matches!(word, Some("cd" | "list" | "show")))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoginRequirement {
    Any,
    Bash,
}

const BASH_PROBE: &str =
    r"[[ -n ${BASH_VERSINFO[0]-} ]] && ! shopt -oq posix && printf '%s\n' '__bigip_confirmed_bash'";

fn bash_proved(reply: &Finished) -> bool {
    reply.status == Some(0)
        && reply.stderr.is_empty()
        && reply.stdout == b"__bigip_confirmed_bash\n"
}

fn require_bash(open: &Open, deadline: Deadline) -> Result<(), Problem> {
    if open.tmsh {
        return Err(problem(&SshError::BashLogin, false));
    }
    let reply = open
        .block_on(deadline, async |session| {
            exchange(session, "the Bash login probe", Some(BASH_PROBE), None).await
        })
        .map_err(|error| problem(&error, false))?;
    if bash_proved(&reply) {
        Ok(())
    } else {
        Err(problem(&SshError::BashLogin, false))
    }
}

/// Where the requests of one account go: to the kept connection, or to a new
/// one.
struct Requests<'a> {
    kept: Option<&'a Kept>,
    open: &'a dyn Fn() -> Result<(Open, Deadline), Problem>,
}

/// Starts a command, or the login shell if there is none, with bytes as its
/// input.
async fn exchange_bytes(
    mut channel: Channel<client::Msg>,
    name: &str,
    command: Option<&str>,
    input: Option<&[u8]>,
) -> Result<Finished, SshError> {
    const LIMIT: usize = 8 * 1024 * 1024;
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

/// The files of one login.
impl Login<'_> {
    /// Changes a file. A failure before the end of the login sent nothing.
    fn change(
        &self,
        call: &Call,
        work: impl AsyncFnOnce(&Session) -> Result<(), SshError>,
    ) -> Result<(), Problem> {
        call.check()?;
        let sent = std::cell::Cell::new(false);
        run(Deadline::after(limit(call)).apply(async {
            let session = connect_with(self).await?;
            sent.set(true);
            work(&session).await
        }))
        .map_err(|error| problem(&error, sent.get()))
    }

    /// SFTP: an administrator with a bash login only.
    fn put(&self, call: &Call, path: &str, bytes: &[u8]) -> Result<(), Problem> {
        self.change(call, async |session| {
            sftp_upload(session, path, bytes).await
        })
    }

    fn get(&self, call: &Call, path: &str, limit_bytes: u64) -> Result<Vec<u8>, Problem> {
        call.check()?;
        let bytes = run(Deadline::after(limit(call)).apply(async {
            let session = connect_with(self).await?;
            download(&session, path, limit_bytes).await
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
        self.change(call, async |session| delete_files(session, &[path]).await)
    }
}

impl Requests<'_> {
    /// Runs one exchange, and says if the request possibly left this host. A
    /// request goes one time: only a kept connection that opens no channel
    /// gives its place to a new login, and nothing was sent on it. After the
    /// login, `admit` can still refuse to send.
    fn exchange(
        &self,
        call: &Call,
        reads: bool,
        login: LoginRequirement,
        admit: &dyn Fn() -> Result<(), Problem>,
        form: impl FnOnce(bool) -> Result<Form, SshError>,
    ) -> Result<Finished, Problem> {
        call.check()?;
        let kept = self.kept.map(|kept| (kept, kept.changes()));
        let deadline = Deadline::after(limit(call));
        let reused = kept.and_then(|(kept, _)| kept.take(call));
        let (open, channel, deadline) = if let Some((open, channel)) = reused {
            (open, channel, deadline)
        } else {
            let (open, deadline) = (self.open)()?;
            let channel = open
                .channel(deadline)
                .map_err(|error| problem(&error, false))?;
            (open, channel, deadline)
        };
        if login == LoginRequirement::Bash {
            call.check()?;
            require_bash(&open, deadline)?;
        }
        let (command, input) = form(open.tmsh).map_err(|error| problem(&error, false))?;
        admit()?;
        if let Some((kept, _)) = kept.filter(|_| !reads) {
            kept.change();
        }
        let name = command.as_deref().unwrap_or("the login shell");
        let finished = open
            .block_on(deadline, async |_| {
                exchange_bytes(channel, name, command.as_deref(), input.as_deref()).await
            })
            .map_err(|error| problem(&error, true))?;
        // The channel also ends without an error when the connection drops.
        if finished.status.is_none() {
            return Err(bigip_transport::lost_reply(
                "the SSH channel closed without an exit status",
            ));
        }
        if let Some((kept, changes)) = kept.filter(|_| reads) {
            kept.put(open, changes);
        }
        Ok(finished)
    }

    fn prepared(
        &self,
        call: &Call,
        forms: &TmshForms<'_>,
        admit: &dyn Fn() -> Result<(), Problem>,
    ) -> Result<(bool, Finished), Problem> {
        let mut tmsh_login = false;
        let finished = self.exchange(call, false, LoginRequirement::Any, admit, |tmsh| {
            tmsh_login = tmsh;
            let (command, input) = if !tmsh {
                (Some(forms.shell_command), forms.shell_input)
            } else if let Some(command) = forms.tmsh_command {
                (Some(command), None)
            } else if let Some(input) = forms.tmsh_input {
                (None, Some(input))
            } else {
                return Err(SshError::Output {
                    command: "tmsh".into(),
                    fault: "this change needs an account with a shell, not tmsh",
                });
            };
            Ok((
                command.map(str::to_owned),
                input.map(|text| text.as_bytes().to_vec()),
            ))
        })?;
        Ok((tmsh_login, finished))
    }

    /// Runs tmsh in the form that the login shell accepts. With a tmsh login,
    /// the server gives the exec command to tmsh, and the input form goes to
    /// the login shell. With a bash login, the command goes to `tmsh -q -c`,
    /// and the input to `tmsh -q`.
    fn tmsh(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let reads = request.input.is_none() && request.command.as_deref().is_some_and(only_reads);
        let finished = self.exchange(
            call,
            reads,
            LoginRequirement::Any,
            &|| call.check(),
            |is_tmsh| {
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
            },
        )?;
        Ok(TmshReply {
            stdout: String::from_utf8_lossy(&finished.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&finished.stderr).into_owned(),
            exit: exit(finished.status),
        })
    }

    fn read_tmsh(
        &self,
        call: &Call,
        shell_command: &str,
        tmsh_command: &str,
    ) -> Result<TmshReply, Problem> {
        let finished = self.exchange(
            call,
            only_reads(tmsh_command),
            LoginRequirement::Any,
            &|| call.check(),
            |is_tmsh| {
                let command = if is_tmsh { tmsh_command } else { shell_command };
                Ok((Some(command.to_owned()), None))
            },
        )?;
        let text = |bytes| {
            String::from_utf8(bytes).map_err(|_| {
                problem(
                    &SshError::Output {
                        command: "tmsh".into(),
                        fault: "the output is not UTF-8",
                    },
                    true,
                )
            })
        };
        Ok(TmshReply {
            stdout: text(finished.stdout)?,
            stderr: text(finished.stderr)?,
            exit: exit(finished.status),
        })
    }

    /// Runs a command in the shell of the device.
    fn shell(
        &self,
        call: &Call,
        request: &ShellRequest,
        reads: bool,
        login: LoginRequirement,
    ) -> Result<ShellReply, Problem> {
        let mut wrapped = false;
        let finished = self.exchange(call, reads, login, &|| call.check(), |is_tmsh| {
            wrapped = is_tmsh;
            Ok((
                Some(shell::command(is_tmsh, &request.command)),
                request.input.clone(),
            ))
        })?;
        shell::reply(wrapped, finished).map_err(|_| {
            Problem::new(
                Class::Unavailable,
                "bigip.transport.ssh",
                "the shell status is missing",
            )
            .delivered(Delivery::MaybeDelivered)
        })
    }
}

impl FileCarrier for SshConnection {
    fn put(&self, call: &Call, path: &str, bytes: &[u8]) -> Result<(), Problem> {
        self.login().put(call, path, bytes)
    }

    fn get(&self, call: &Call, path: &str, limit_bytes: u64) -> Result<Vec<u8>, Problem> {
        self.login().get(call, path, limit_bytes)
    }

    fn remove(&self, call: &Call, path: &str) -> Result<(), Problem> {
        self.login().remove(call, path)
    }
}

impl TmshCarrier for SshConnection {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        self.requests(call, |to| to.tmsh(call, request))
    }

    fn protects_replies(&self) -> bool {
        true
    }

    fn protects_input(&self) -> bool {
        true
    }
}

impl TmshReadCarrier for SshConnection {
    fn read_tmsh(
        &self,
        call: &Call,
        shell_command: &str,
        tmsh_command: &str,
    ) -> Result<TmshReply, Problem> {
        self.requests(call, |to| to.read_tmsh(call, shell_command, tmsh_command))
    }
}

impl ShellCarrier for SshConnection {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.requests(call, |to| {
            to.shell(call, request, false, LoginRequirement::Any)
        })
    }

    fn read(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.requests(call, |to| {
            to.shell(call, request, true, LoginRequirement::Any)
        })
    }

    fn part_size(&self) -> usize {
        shell::PART
    }
}

/// Each transfer asks the provider for the password, before it connects.
impl FileCarrier for Ssh {
    fn put(&self, call: &Call, path: &str, bytes: &[u8]) -> Result<(), Problem> {
        self.with_login(call, |login| login.put(call, path, bytes))
    }

    fn get(&self, call: &Call, path: &str, limit_bytes: u64) -> Result<Vec<u8>, Problem> {
        self.with_login(call, |login| login.get(call, path, limit_bytes))
    }

    fn remove(&self, call: &Call, path: &str) -> Result<(), Problem> {
        self.with_login(call, |login| login.remove(call, path))
    }
}

impl TmshCarrier for Ssh {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        self.requests(call, |to| to.tmsh(call, request))
    }

    fn protects_replies(&self) -> bool {
        true
    }

    fn protects_input(&self) -> bool {
        true
    }
}

impl TmshReadCarrier for Ssh {
    fn read_tmsh(
        &self,
        call: &Call,
        shell_command: &str,
        tmsh_command: &str,
    ) -> Result<TmshReply, Problem> {
        self.requests(call, |to| to.read_tmsh(call, shell_command, tmsh_command))
    }
}

impl ShellCarrier for Ssh {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.requests(call, |to| {
            to.shell(call, request, false, LoginRequirement::Any)
        })
    }

    fn read(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.requests(call, |to| {
            to.shell(call, request, true, LoginRequirement::Any)
        })
    }

    fn part_size(&self) -> usize {
        shell::PART
    }
}

/// A shell on an SSH account whose authenticated login must prove Bash.
#[derive(Clone, Debug)]
pub struct BashSsh(Ssh);

impl BashSsh {
    /// Uses the exact SSH authority, account, host key policy and credentials.
    #[must_use]
    pub const fn new(ssh: Ssh) -> Self {
        Self(ssh)
    }
}

impl ShellCarrier for BashSsh {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.0.requests(call, |to| {
            to.shell(call, request, false, LoginRequirement::Bash)
        })
    }

    fn read(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.0.requests(call, |to| {
            to.shell(call, request, true, LoginRequirement::Bash)
        })
    }

    fn protects_stdin(&self) -> bool {
        true
    }

    fn protects_shell_replies(&self) -> bool {
        true
    }

    fn part_size(&self) -> usize {
        shell::PART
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
    fn an_authority_gives_the_host_and_the_port() {
        for (authority, host, port) in [
            ("bigip.example", "bigip.example", 22),
            ("bigip.example:2222", "bigip.example", 2222),
            ("[2001:db8::1]", "2001:db8::1", 22),
            ("[2001:db8::1]:830", "2001:db8::1", 830),
        ] {
            assert_eq!(
                split_authority(authority).unwrap(),
                (host.to_owned(), port),
                "{authority}"
            );
        }
        for authority in [
            "",
            "admin@bigip.example",
            "bigip:x",
            "bigip:",
            "bigip:99999",
            "bigip/x",
            "a b",
            "2001:db8::1",
            "[::1",
            "[]",
        ] {
            assert!(split_authority(authority).is_err(), "{authority}");
        }
    }

    #[test]
    fn no_connection_is_not_sent() {
        let dir = TempDir::new();
        // Port 9 of this host takes no connection, and no name ends in
        // `.invalid`.
        let refused = Some("ECONNREFUSED");
        for (authority, os_error) in [("127.0.0.1:9", refused), ("bigip.invalid", None)] {
            let password = |_: &Call, _: &str, _: &str| Ok("fixture".into());
            let slot = CredentialSlot::with(Arc::new(password));
            let ssh = Ssh::new(authority, "admin", dir.known_hosts(), slot).unwrap();
            let request = TmshRequest {
                command: Some("show sys version".into()),
                input: None,
                secret: false,
            };
            let call = Call::new();
            for problem in [
                TmshCarrier::run(&ssh, &call, &request).unwrap_err(),
                ssh.put(&call, "/shared/tmp/x", b"x").unwrap_err(),
                ssh.get(&call, "/shared/tmp/x", 1).unwrap_err(),
                ssh.remove(&call, "/shared/tmp/x").unwrap_err(),
            ] {
                assert_eq!(problem.class, Class::Unavailable, "{problem:?}");
                assert_eq!(problem.code, "bigip.transport.not-sent");
                assert_eq!(problem.delivery, Delivery::NotSent);
                assert_eq!(problem.native.os_error.as_deref(), os_error);
                assert!(problem.message.starts_with("cannot connect to "));
                let (_, reason) = problem.message.split_once(": ").unwrap();
                assert_ne!(reason, "");
            }
        }
    }

    #[test]
    fn a_connect_error_gives_its_reason_only_as_the_source() {
        let error = SshError::Connect {
            host: "192.0.2.1".into(),
            port: 22,
            source: std::io::Error::other("refused"),
        };
        assert_eq!(error.to_string(), "cannot connect to 192.0.2.1 port 22");
        assert_eq!(
            std::error::Error::source(&error).unwrap().to_string(),
            "refused"
        );
        assert_eq!(
            problem(&error, false).message,
            "cannot connect to 192.0.2.1 port 22: refused"
        );
    }

    #[test]
    fn ssh_without_a_provider_connects_to_nothing() {
        let ssh = Ssh::new(
            "192.0.2.1",
            "admin",
            "known_hosts",
            CredentialSlot::default(),
        )
        .unwrap();
        let request = TmshRequest {
            command: Some("list ltm pool".into()),
            input: None,
            secret: false,
        };
        let error = TmshCarrier::run(&ssh, &Call::new(), &request).unwrap_err();
        assert_eq!(error.code, "bigip.credentials.none");
        assert_eq!(error.delivery, Delivery::NotSent);
        assert!(format!("{ssh:?}").contains("admin"));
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

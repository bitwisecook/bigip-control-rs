// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The device shell of an administrator, with a bash or a tmsh login.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bigip_transport::{ShellReply, ShellRequest};

use super::{
    Disconnect, Finished, Session, SshConnection, SshError, connect, download, exchange_bytes,
    exit, has_tmsh_login, shell_quote,
};

/// The part of a file that one command carries. Its base64 is far below the
/// limit of the output.
pub(super) const PART: usize = 1024 * 1024;
const TRAILER: &str = "__bigip_shell_status=";

/// The exec command for a shell command. With a tmsh login, it goes through
/// `run util bash -c`, which gives exit status 0 for any script, so the command
/// adds its status as the last line of the output. tmsh changes the quoting of
/// the script, such as a command substitution in double quotes, so the script
/// goes encoded, and bash decodes it. The input stays on the standard input.
pub(super) fn command(tmsh_login: bool, command: &str) -> String {
    if !tmsh_login {
        return command.to_owned();
    }
    let script = format!("( {command}\n); printf '\\n{TRAILER}%s\\n' \"$?\"\n");
    let line = format!("bash <(echo {} | base64 -d)", STANDARD.encode(script));
    format!("run util bash -c {}", shell_quote(&line))
}

/// The reply to [`command`].
///
/// # Errors
/// The output again, if a tmsh login gave no status of the command.
pub(super) fn reply(tmsh_login: bool, finished: Finished) -> Result<ShellReply, Finished> {
    let mut reply = ShellReply {
        exit: exit(finished.status),
        stdout: finished.stdout,
        stderr: finished.stderr,
    };
    if tmsh_login {
        let text = String::from_utf8_lossy(&reply.stdout).into_owned();
        let Some((output, status)) = text.rsplit_once(&format!("\n{TRAILER}")) else {
            return Err(Finished {
                stdout: reply.stdout,
                stderr: reply.stderr,
                status: finished.status,
            });
        };
        reply.exit = status.trim().parse().ok();
        reply.stdout = output.as_bytes().to_vec();
    }
    Ok(reply)
}

/// One session of an administrator, for several commands in the device shell.
pub struct ShellSession {
    session: Session,
    tmsh_login: bool,
}

impl std::fmt::Debug for ShellSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ShellSession")
            .field("tmsh_login", &self.tmsh_login)
            .finish_non_exhaustive()
    }
}

impl ShellSession {
    /// Logs in and finds the login shell.
    ///
    /// # Errors
    /// Returns an error if the host key, the connection, the login or the probe
    /// of the login shell fails.
    pub async fn open(to: &SshConnection) -> Result<Self, SshError> {
        let session = connect(to).await?;
        let tmsh_login = has_tmsh_login(&session).await?;
        Ok(Self {
            session,
            tmsh_login,
        })
    }

    /// Runs a command one time. The reply always has an exit status. With a tmsh
    /// login, the output is text.
    ///
    /// # Errors
    /// Returns an error if the exchange fails, or if the account has no device
    /// shell.
    pub async fn run(&self, request: &ShellRequest) -> Result<ShellReply, SshError> {
        let name = &request.command;
        let channel = self.session.channel_open_session().await?;
        let command = command(self.tmsh_login, name);
        let input = request.input.as_deref();
        let finished = exchange_bytes(channel, name, Some(&command), input).await?;
        match reply(self.tmsh_login, finished) {
            Ok(reply) if reply.exit.is_some() => Ok(reply),
            Err(finished) if finished.status.is_some_and(|status| status != 0) => {
                Err(SshError::Command {
                    command: name.clone(),
                    status: finished.status.unwrap_or_default(),
                    output: finished.message(),
                })
            }
            _ => Err(SshError::Output {
                command: name.clone(),
                fault: "the channel closed without an exit status",
            }),
        }
    }

    /// Runs a command, and gives its output.
    ///
    /// # Errors
    /// As [`Self::run`], and [`SshError::Command`] for an exit status other than
    /// 0.
    pub async fn output(&self, command: &str) -> Result<Vec<u8>, SshError> {
        let reply = self.run(&ShellRequest::new(command)).await?;
        match reply.exit {
            Some(0) => Ok(reply.stdout),
            status => Err(SshError::Command {
                command: command.into(),
                status: status.unwrap_or_default().cast_unsigned(),
                output: message(&reply),
            }),
        }
    }

    /// Copies a file. A bash login has SFTP; a tmsh login has only the shell,
    /// which gives the file as base64.
    ///
    /// # Errors
    /// Returns an error if the copy fails or the file changes during it.
    pub async fn read(&self, path: &str) -> Result<Vec<u8>, SshError> {
        if self.tmsh_login {
            return self.read_by_shell(path).await;
        }
        let copied = download(&self.session, path, u64::MAX).await?;
        Ok(copied.unwrap_or_default())
    }

    /// Copies a file through the shell as base64, with either login.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub async fn read_by_shell(&self, path: &str) -> Result<Vec<u8>, SshError> {
        let fault = |fault| SshError::Output {
            command: format!("dd if={path}"),
            fault,
        };
        let quoted = shell_quote(path);
        let size = self.output(&format!("stat -L -c %s -- {quoted}")).await?;
        let size: usize = String::from_utf8_lossy(&size)
            .trim()
            .parse()
            .map_err(|_| fault("the size of the file is not a number"))?;
        let mut bytes = Vec::new();
        for index in 0..size.div_ceil(PART) {
            let command =
                format!("dd if={quoted} bs={PART} skip={index} count=1 2>/dev/null | base64");
            let mut text = self.output(&command).await?;
            text.retain(|byte| !byte.is_ascii_whitespace());
            let part = STANDARD.decode(text);
            bytes.extend(part.map_err(|_| fault("the output is not base64"))?);
        }
        if bytes.len() == size {
            Ok(bytes)
        } else {
            Err(fault("the file changed during the copy"))
        }
    }

    /// The paths that have a file.
    ///
    /// # Errors
    /// Returns an error if the command fails.
    pub async fn existing(&self, paths: &[&str]) -> Result<Vec<String>, SshError> {
        let tests: Vec<String> = paths
            .iter()
            .map(|path| format!("[ ! -e {0} ] || echo {0}", shell_quote(path)))
            .collect();
        let output = self.output(&tests.join("; ")).await?;
        let output = String::from_utf8_lossy(&output);
        Ok(output
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Deletes files. A file that is not there is not a failure.
    ///
    /// # Errors
    /// Returns an error if a deletion fails.
    pub async fn delete(&self, paths: &[&str]) -> Result<(), SshError> {
        let paths: Vec<String> = paths.iter().map(|path| shell_quote(path)).collect();
        let command = format!("rm -f -- {}", paths.join(" "));
        self.output(&command).await.map(drop)
    }

    /// Ends the session. The work is complete, so a failure has no effect.
    pub async fn close(self) {
        let _ = self
            .session
            .disconnect(Disconnect::ByApplication, "", "en")
            .await;
    }
}

/// The text that explains a failure.
fn message(reply: &ShellReply) -> String {
    Finished {
        stdout: reply.stdout.clone(),
        stderr: reply.stderr.clone(),
        status: None,
    }
    .message()
}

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
use std::time::Duration;

use bigip_transport_ssh::{
    Deadline, Disconnect, Session, connect, delete_files, exchange, has_tmsh_login, run,
    run_command, sftp_download,
};
pub use bigip_transport_ssh::{SshConnection, SshError};

use crate::appliance::UcsName;
use crate::managed::tmsh::{Change, ChangeError, ChangeTransport, has_only_warnings};
use crate::managed::{ReadError, TmshList, TmshTransport};

const TMSH_TIMEOUT: Duration = Duration::from_secs(30);

/// The limit to delete files. It is separate from the limit of the caller,
/// because a slow copy must not leave private keys on the appliance.
const DELETE_TIMEOUT: Duration = Duration::from_secs(30);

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
    let paths: Vec<&str> = [save.written_to.as_str()]
        .into_iter()
        .chain(save.also_written.iter().map(String::as_str))
        .collect();
    let deleted = Deadline::after(DELETE_TIMEOUT)
        .apply(delete_files(session, &paths))
        .await;
    match (copied, deleted) {
        (copied, Ok(())) => copied,
        (Err(source), Err(_)) | (Ok(_), Err(source)) => Err(kept(source)),
    }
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
            (None, Some(archive)) => {
                let options = bigip_archive::open::Options {
                    format: Some(bigip_archive::open::Format::Ucs),
                    ..Default::default()
                };
                bigip_archive::open(archive, &options)
                    .map_err(|error| SshError::Archive(Box::new(error)))?
                    .text()
            }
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
}

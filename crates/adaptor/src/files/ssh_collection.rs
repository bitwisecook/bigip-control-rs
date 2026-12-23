// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Collects configuration snapshots over SSH.
//!
//! The client runs in this process, so a host does not have to install `ssh`,
//! `scp` or `sshpass`. Files come over SFTP. The caller supplies a password and
//! an OpenSSH known-hosts file.
//!
//! [`fetch`] is synchronous. It uses a private Tokio runtime with one thread.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use bigip_transport_ssh::{
    Deadline, Disconnect, Session, connect, delete_files, download, exchange, run, run_command,
};
pub use bigip_transport_ssh::{SshConnection, SshError};

/// The limit to delete files. It is separate from the limit of the caller,
/// because a slow copy must not leave private keys on the appliance.
const DELETE_TIMEOUT: Duration = Duration::from_secs(30);

struct Save {
    command: String,
    written_to: String,
    /// Files that the command can also write, and that this does not copy.
    also_written: Vec<String>,
}

/// The shared stem for SCF and UCS files collected over SSH.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UcsName(String);

/// A name that is empty, or that has characters other than ASCII letters, digits,
/// underscores and hyphens.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("the name of an archive can have only letters, digits, underscores and hyphens")]
pub struct UcsNameError;

impl FromStr for UcsName {
    type Err = UcsNameError;

    /// Returns a name that is safe in a path and in a command.
    fn from_str(stem: &str) -> Result<Self, Self::Err> {
        let safe = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
        if stem.is_empty() || !stem.bytes().all(safe) {
            return Err(UcsNameError);
        }
        Ok(Self(stem.to_owned()))
    }
}

impl fmt::Display for UcsName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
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

/// Reads the db variable that forbids an archive without a passphrase. A
/// version without the variable does not have the rule.
async fn permits_export(session: &Session) -> Result<(), SshError> {
    const READ: &str = "tmsh list sys db security.configexport value";
    let finished = exchange(session, READ, Some(READ), None).await?;
    let text = String::from_utf8_lossy(&finished.stdout);
    if text.split_whitespace().any(|word| word == "\"false\"") {
        return Err(SshError::ExportForbidden);
    }
    Ok(())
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
        .apply(download(session, &save.written_to, u64::MAX))
        .await
        .map(Option::unwrap_or_default);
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
/// fails, or if the exchange takes too long. Returns
/// [`SshError::ExportForbidden`] before a save if the appliance permits no export
/// without a passphrase, and [`SshError::Kept`] if a new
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
        deadline.apply(permits_export(&session)).await?;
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

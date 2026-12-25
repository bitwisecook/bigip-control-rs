// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Collects configuration snapshots over SSH.
//!
//! The client runs in this process, so a host does not have to install `ssh`,
//! `scp` or `sshpass`. The account is an administrator. Its login shell can be
//! bash or tmsh, and each command goes to the device shell. The caller supplies
//! a password and an OpenSSH known-hosts file.
//!
//! [`fetch`] is synchronous. It uses a private Tokio runtime with one thread.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

pub use bigip_secrets::SecretValue;
use bigip_secrets::zeroize::Zeroize as _;
use bigip_transport::ShellRequest;
pub use bigip_transport_ssh::{Copied, SshConnection, SshError};
use bigip_transport_ssh::{Deadline, ShellSession, run};

use super::export;

/// The limit to delete files. It is separate from the limit of the caller,
/// because a slow copy must not leave private keys on the appliance.
const DELETE_TIMEOUT: Duration = Duration::from_secs(30);

struct Save {
    /// The tmsh command, without the passphrase.
    command: String,
    written_to: String,
    /// Files that the command can also write, and that this does not copy.
    also_written: Vec<String>,
}

impl Save {
    fn paths(&self) -> Vec<&str> {
        std::iter::once(&self.written_to)
            .chain(&self.also_written)
            .map(String::as_str)
            .collect()
    }
}

/// The shared stem for SCF and UCS files collected over SSH.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UcsName(String);

/// A name that is empty, or that has characters other than ASCII letters, digits,
/// underscores and hyphens, or that begins with a hyphen.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error(
    "the name of an archive can have only letters, digits, underscores and hyphens, and does not begin with a hyphen"
)]
pub struct UcsNameError;

impl FromStr for UcsName {
    type Err = UcsNameError;

    /// Returns a name that is safe in a path and in a command.
    fn from_str(stem: &str) -> Result<Self, Self::Err> {
        let safe = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
        if stem.is_empty() || stem.starts_with('-') || !stem.bytes().all(safe) {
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
        command: format!("save sys config file {name}.scf no-passphrase"),
        written_to: format!("/var/local/scf/{name}.scf"),
        // BIG-IP uses the name as it is, and writes a `.tar` file with the files
        // that the configuration refers to. F5 does not document its full name.
        also_written: ["scf.tar", "tar"]
            .map(|extension| format!("/var/local/scf/{name}.{extension}"))
            .into(),
    }
}

fn ucs_save(name: &UcsName) -> Save {
    Save {
        command: format!("save sys ucs {name}"),
        written_to: format!("/var/local/ucs/{name}.ucs"),
        also_written: Vec::new(),
    }
}

/// Whether the db variable forbids an archive without a passphrase. A version
/// without the variable does not have the rule.
async fn forbids_export(device: &ShellSession) -> Result<bool, SshError> {
    let command = format!("tmsh -q -c '{}'", export::list(export::EXPORT));
    let reply = device.run(&ShellRequest::new(command)).await?;
    Ok(export::shell_value(&reply).as_deref() == Some("false"))
}

/// Why the device does not give out a configuration without encryption, if it
/// is in one of the modes of [`export`], or cannot be read.
async fn forbids_unencrypted(device: &ShellSession) -> Result<Option<String>, SshError> {
    for (variable, mode) in export::MODES {
        let command = format!("tmsh -q -c '{}'", export::list(variable));
        let reply = device.run(&ShellRequest::new(command)).await?;
        let reason = export::reason(mode, export::shell_value(&reply).as_deref());
        if reason.is_some() {
            return Ok(reason);
        }
    }
    Ok(None)
}

/// The command to save a file. A passphrase goes only in the input, as the
/// word of [`bigip_secrets::ucs_passphrase`].
fn request(command: &str, passphrase: Option<&str>) -> ShellRequest {
    let Some(word) = passphrase else {
        return ShellRequest::new(format!("tmsh -q -c '{command}'"));
    };
    ShellRequest::new("tmsh -q")
        .input(format!("{command} passphrase {word}\n"))
        .secret()
}

/// Saves a file. The input form of tmsh always has exit status 0, so only the
/// new file shows that the appliance did not refuse the command.
async fn save_file(
    device: &ShellSession,
    save: &Save,
    mut request: ShellRequest,
) -> Result<Result<(), SshError>, SshError> {
    let reply = device.run(&request).await;
    request.input.zeroize();
    let reply = reply?;
    let status = reply.exit.unwrap_or_default();
    // The text of the appliance can repeat the passphrase.
    let output = if request.secret {
        "its text is not shown, because the command had a passphrase".to_owned()
    } else {
        String::from_utf8_lossy(&[reply.stderr, reply.stdout].concat())
            .trim()
            .to_owned()
    };
    if status != 0 {
        return Ok(Err(SshError::Command {
            command: save.command.clone(),
            status: status.cast_unsigned(),
            output,
        }));
    }
    let saved = !device.existing(&[&save.written_to]).await?.is_empty();
    Ok(saved.then_some(()).ok_or_else(|| SshError::NotSaved {
        path: save.written_to.clone(),
        output,
    }))
}

/// Saves a file on the appliance, copies it, and deletes it from the appliance.
async fn collect_file(
    device: &ShellSession,
    save: &Save,
    request: ShellRequest,
    by_shell: bool,
    deadline: Deadline,
) -> Result<Vec<u8>, SshError> {
    let kept = |source| SshError::Kept {
        path: save.written_to.clone(),
        source: Box::new(source),
    };
    let paths = save.paths();
    let existing = deadline.apply(device.existing(&paths)).await?;
    if let Some(path) = existing.into_iter().next() {
        return Err(SshError::Exists { path });
    }
    let saved = deadline.apply(save_file(device, save, request)).await;
    let copied = match saved.map_err(kept)? {
        Ok(()) if by_shell => deadline.apply(device.read_by_shell(&save.written_to)).await,
        Ok(()) => deadline.apply(device.read(&save.written_to)).await,
        Err(refused) => Err(refused),
    };
    let deleted = Deadline::after(DELETE_TIMEOUT)
        .apply(device.delete(&paths))
        .await;
    match (copied, deleted) {
        (copied, Ok(())) => copied,
        (Err(source), Err(_)) | (Ok(_), Err(source)) => Err(kept(source)),
    }
}

/// The text of the configuration in a UCS.
fn ucs_text(bytes: &[u8], passphrase: Option<&str>) -> Result<String, bigip_archive::open::Error> {
    let give = || Ok(passphrase.unwrap_or_default().to_owned());
    let options = bigip_archive::open::Options {
        format: Some(bigip_archive::open::Format::Ucs),
        passphrase: passphrase.is_some().then_some(&give),
        ..Default::default()
    };
    Ok(bigip_archive::open(bytes, &options)?.text())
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
    /// The archive, if the caller asked for it. It is encrypted if the caller
    /// gave a passphrase.
    pub ucs: Option<Vec<u8>>,
    /// The new files are not encrypted, and only `permit_unencrypted_export`
    /// made the export possible.
    pub unencrypted_export: bool,
}

/// Saves the running configuration on the appliance, copies it over SSH, and
/// deletes the new files from the appliance.
///
/// `name` is the name of the new files. With a `passphrase`, the appliance
/// encrypts the UCS, and an SCF is not supported. The passphrase goes to the standard input of tmsh, and it is
/// not in a command or in an error. `limit` is for the full exchange, but not
/// for the deletion.
///
/// # Errors
/// Returns an error if a connection, login, command, download or conversion
/// fails, or if the exchange takes too long. Before a save, returns
/// [`SshError::ExportForbidden`] if there is no passphrase and the appliance
/// permits no export without one, [`SshError::Unencrypted`] if there is no
/// passphrase and the appliance is in FIPS mode or Common Criteria mode,
/// [`SshError::ScfPassphrase`] for an SCF with a
/// passphrase, [`SshError::Passphrase`] for a passphrase that
/// tmsh cannot take, and [`SshError::Exists`] if the appliance has a file with
/// the name. Returns [`SshError::Kept`] if a new file can still be on the
/// appliance, and [`SshError::Archive`] with the copied UCS if only its
/// configuration cannot be read.
///
/// For a UCS, BIG-IP first saves its running configuration, so changes that
/// nobody saved become permanent.
pub fn fetch(
    from: &SshConnection,
    collect: Collect,
    name: &UcsName,
    passphrase: Option<&SecretValue>,
    limit: Option<Duration>,
) -> Result<Collected, SshError> {
    fetch_with(from, collect, name, passphrase, limit, false)
}

/// As [`fetch`]. With `permit_unencrypted_export`, it also collects files
/// without encryption from an appliance in FIPS mode or Common Criteria mode,
/// or whose mode it cannot read. [`Collected::unencrypted_export`] then says so.
///
/// # Errors
/// As [`fetch`].
pub fn fetch_with(
    from: &SshConnection,
    collect: Collect,
    name: &UcsName,
    passphrase: Option<&SecretValue>,
    limit: Option<Duration>,
    permit_unencrypted_export: bool,
) -> Result<Collected, SshError> {
    let deadline = Deadline::after(limit);
    let passphrase = passphrase
        .map(|value| value.reveal_text().map_err(|_| SshError::Passphrase))
        .transpose()?;
    let word = passphrase
        .map(|text| bigip_secrets::ucs_passphrase(text).ok_or(SshError::Passphrase))
        .transpose()?;
    if passphrase.is_some() && collect != Collect::Ucs {
        return Err(SshError::ScfPassphrase);
    }
    run(async {
        let device = deadline.apply(ShellSession::open(from)).await?;
        let mut unencrypted_export = false;
        let mut forbidden = false;
        if passphrase.is_none() {
            let reason = deadline.apply(forbids_unencrypted(&device)).await?;
            forbidden = deadline.apply(forbids_export(&device)).await?;
            unencrypted_export = forbidden || reason.is_some();
            if !permit_unencrypted_export {
                if let Some(reason) = reason {
                    return Err(SshError::Unencrypted(reason));
                }
                if forbidden {
                    return Err(SshError::ExportForbidden);
                }
            }
        }
        let socket = match super::agent_socket(&from.username) {
            Some(path) if word.is_some() => {
                let there = deadline.apply(device.existing(&[&path])).await?;
                there.is_empty().then_some(path)
            }
            _ => None,
        };
        let copy = async |save: Save| {
            let request = request(&save.command, word.as_ref().map(|word| word.as_str()));
            let collected =
                collect_file(&device, &save, request, unencrypted_export, deadline).await;
            collected.map_err(|error| match error {
                SshError::NotSaved { ref output, .. } | SshError::Command { ref output, .. }
                    if forbidden && export::is_about_export(output) =>
                {
                    SshError::ExportRefused(Box::new(error))
                }
                error => error,
            })
        };
        let scf = match collect {
            Collect::Scf | Collect::Both => Some(copy(scf_save(name)).await?),
            Collect::Ucs => None,
        };
        let ucs = match collect {
            Collect::Ucs | Collect::Both => Some(copy(ucs_save(name)).await),
            Collect::Scf => None,
        };
        // The archive is good also if the socket stays.
        if let Some(path) = &socket {
            let _ = Deadline::after(DELETE_TIMEOUT)
                .apply(device.delete(&[path]))
                .await;
        }
        let ucs = ucs.transpose()?;
        device.close().await;
        let (text, ucs) = match (scf, ucs) {
            (Some(scf), ucs) => (String::from_utf8_lossy(&scf).into_owned(), ucs),
            (None, Some(ucs)) => match ucs_text(&ucs, passphrase) {
                Ok(text) => (text, Some(ucs)),
                Err(error) => {
                    return Err(SshError::Archive {
                        source: Box::new(error),
                        copy: Copied(ucs),
                    });
                }
            },
            (None, None) => (String::new(), None),
        };
        Ok(Collected {
            scf: text,
            ucs,
            unencrypted_export,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scf_save_builds_tmsh_command_and_path() {
        let save = scf_save(&"f5_fetch_1".parse().unwrap());
        assert_eq!(
            request(&save.command, None).command,
            "tmsh -q -c 'save sys config file f5_fetch_1.scf no-passphrase'"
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
        assert_eq!(
            request(&save.command, None).command,
            "tmsh -q -c 'save sys ucs f5_fetch_1'"
        );
        assert_eq!(save.written_to, "/var/local/ucs/f5_fetch_1.ucs");
    }
}

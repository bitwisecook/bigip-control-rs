// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Saves the configuration of a device as a UCS archive on this computer.
//!
//! ```no_run
//! use std::path::Path;
//!
//! use bigip_device::{backup, managed::RestConnection};
//!
//! let device = RestConnection::new("bigip-a.example.test", "admin", "secret");
//! let passphrase = std::env::var("BACKUP_PASSPHRASE").unwrap_or_default();
//! let path = Path::new("backups/bigip-a.ucs");
//! let saved = backup::save(device, path, Some(&passphrase))?;
//! println!("{} bytes", saved.bytes);
//! # Ok::<(), backup::Error>(())
//! ```

use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use sha2::{Digest, Sha256};

#[cfg(feature = "ssh")]
use crate::ssh;
use crate::{
    appliance::{UcsCollectionError, UcsName, UcsNameError},
    managed::{ReadConnection, ReadError},
};

const SIZE_LIMIT: u64 = 16 * 1024 * 1024 * 1024;

/// A UCS archive on this computer.
///
/// A UCS contains the private keys and the password hashes of the device. Thus
/// only the current user can read the file.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Backup {
    /// The device that made the archive: the REST identity, or the SSH host.
    pub device: String,
    pub path: PathBuf,
    pub bytes: u64,
    /// The digest of the file, in hexadecimal. An
    /// [archive driver](crate::archive::Provenance) gives the same digest.
    pub sha256: String,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("the file must have a name, such as bigip-a.ucs")]
    Name(#[from] UcsNameError),
    #[error("{0}")]
    Passphrase(&'static str),
    #[error("cannot write {}", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Connect(#[from] ReadError),
    #[error(transparent)]
    Collect(#[from] UcsCollectionError),
    #[cfg(feature = "ssh")]
    #[error(transparent)]
    Ssh(#[from] ssh::SshError),
}

/// Tells the device to save a UCS archive, and copies it to `path`.
///
/// The connection controls what protects the private keys in the archive:
///
/// | Connection | Passphrase | Archive on the device | Archive at `path` |
/// |---|---|---|---|
/// | REST | Necessary | Encrypted, and it stays there | Encrypted |
/// | SSH | Not possible, because a command line is not private | Not encrypted, and it is deleted after the copy | Not encrypted |
///
/// A connection that uses tmsh through REST is a REST connection here. On the
/// device, the archive has the name of the file and a number, so it does not
/// replace an archive that is there. The name of the file can have only letters,
/// digits, underscores and hyphens before its extension.
///
/// `path` contains a complete archive or does not exist. While the copy runs,
/// the file has `.partial` at the end of its name.
///
/// # Errors
/// Returns an error if `path` exists or is not writable, or if the passphrase is
/// not as the table shows, before the device saves anything. Returns an error if
/// the connection, the save, the copy or the deletion fails, or if the source is
/// an archive.
pub fn save(
    source: impl Into<ReadConnection>,
    path: &Path,
    passphrase: Option<&str>,
) -> Result<Backup, Error> {
    let stem: UcsName = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .parse()?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let name: UcsName = format!("{stem}-{}", time.as_micros()).parse()?;
    let source = source.into();
    if matches!(source, ReadConnection::Archive(_)) {
        return Err(Error::Connect(ReadError::Unsupported {
            operation: "a backup",
            driver: "a connection to a device",
        }));
    }
    let encrypts = matches!(source, ReadConnection::Rest(_));
    let passphrase = passphrase.filter(|passphrase| !passphrase.is_empty());
    if encrypts && passphrase.is_none() {
        return Err(Error::Passphrase(
            "a backup through REST must have a passphrase",
        ));
    }
    if !encrypts && passphrase.is_some() {
        return Err(Error::Passphrase(
            "SSH cannot send a passphrase safely. Use REST",
        ));
    }
    let partial = PartialFile::create(path)?;
    let mut output = Digested {
        file: &partial.file,
        digest: Sha256::new(),
        bytes: 0,
    };
    let device = match source {
        ReadConnection::Archive(_) => unreachable!("an archive has no device"),
        ReadConnection::Rest(connection) => {
            let device = connection.connect()?;
            let passphrase = passphrase.unwrap_or_default();
            device.collect_ucs(&name, passphrase, &mut output, SIZE_LIMIT)?;
            device
                .identity()
                .map_or(connection.host, |identity| identity.member.clone())
        }
        #[cfg(feature = "ssh")]
        ReadConnection::Ssh(connection) => {
            let archive = ssh::fetch_ucs(&connection, &name)?;
            output
                .write_all(&archive)
                .map_err(|source| partial.error(source))?;
            connection.host
        }
    };
    let (digest, bytes) = (output.digest, output.bytes);
    partial.finish(path)?;
    Ok(Backup {
        device,
        path: path.to_owned(),
        bytes,
        sha256: hex::encode(digest.finalize()),
    })
}

struct Digested<'a> {
    file: &'a File,
    digest: Sha256,
    bytes: u64,
}

impl Write for Digested<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let written = self.file.write(buffer)?;
        self.digest.update(&buffer[..written]);
        self.bytes += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// A file that disappears if the copy does not finish.
struct PartialFile {
    path: PathBuf,
    file: File,
    finished: bool,
}

impl PartialFile {
    fn create(path: &Path) -> Result<Self, Error> {
        let failed = |source| Error::File {
            path: path.to_owned(),
            source,
        };
        if path.try_exists().map_err(failed)? {
            return Err(failed(io::ErrorKind::AlreadyExists.into()));
        }
        let mut partial: OsString = path.into();
        partial.push(".partial");
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let partial = PathBuf::from(partial);
        let file = options.open(&partial).map_err(|source| Error::File {
            path: partial.clone(),
            source,
        })?;
        Ok(Self {
            path: partial,
            file,
            finished: false,
        })
    }

    fn error(&self, source: io::Error) -> Error {
        Error::File {
            path: self.path.clone(),
            source,
        }
    }

    fn finish(mut self, path: &Path) -> Result<(), Error> {
        self.file
            .sync_all()
            .and_then(|()| fs::rename(&self.path, path))
            .map_err(|source| self.error(source))?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        if !self.finished {
            // The error that stopped the copy is more useful than this one.
            let _ = fs::remove_file(&self.path);
        }
    }
}

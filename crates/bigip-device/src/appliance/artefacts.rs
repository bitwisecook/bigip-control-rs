// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Gets UCS archives from an appliance. The caller decodes them.

use std::fmt;
use std::io::Write;
use std::str::FromStr;

use crate::api::{self, object_path};
use crate::transport::Transport;

use super::Appliance;

const UCS_DOWNLOADS: &str = "/mgmt/shared/file-transfer/ucs-downloads";

/// The name of a UCS archive, without its extension.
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

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum UcsCollectionError {
    #[error("UCS save {name} was not acknowledged")]
    Save { name: UcsName, source: api::Error },
    #[error("UCS save {name} was acknowledged, download failed")]
    Download { name: UcsName, source: api::Error },
}

/// The state of the archive file that stays on the appliance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum UcsCleanup {
    /// The library does not delete the file, because no safe delete operation
    /// is on record.
    AwaitingDeleteEvidence,
}

#[derive(Debug, Eq, PartialEq)]
pub struct UcsReceipt {
    pub name: UcsName,
    pub bytes: u64,
    pub cleanup: UcsCleanup,
}

impl<T: Transport> Appliance<T> {
    /// Saves one UCS archive on the appliance, encrypted with the passphrase,
    /// then writes the file to `writer`.
    ///
    /// The archive stays on the appliance. Keep the passphrase, because the copy
    /// has the same encryption.
    ///
    /// # Errors
    /// The error contains the name of the archive and the phase that failed.
    /// After a save error, read the appliance to find out if the archive
    /// exists. After a download error, call [`Self::download_ucs`] again.
    pub fn collect_ucs(
        &self,
        name: &UcsName,
        passphrase: &str,
        writer: impl Write,
        size_limit: u64,
    ) -> Result<UcsReceipt, UcsCollectionError> {
        self.api()
            .save_ucs(&name.0, passphrase)
            .map_err(|source| UcsCollectionError::Save {
                name: name.clone(),
                source,
            })?;
        let bytes = self
            .download_ucs(name, writer, size_limit)
            .map_err(|source| UcsCollectionError::Download {
                name: name.clone(),
                source,
            })?;
        Ok(UcsReceipt {
            name: name.clone(),
            bytes,
            cleanup: UcsCleanup::AwaitingDeleteEvidence,
        })
    }

    /// Writes a UCS archive that exists to `writer`, and does not save a new
    /// one.
    ///
    /// # Errors
    /// Returns an error if a request or the writer fails, a range is wrong, or
    /// the file is larger than the limit.
    pub fn download_ucs(
        &self,
        name: &UcsName,
        writer: impl Write,
        size_limit: u64,
    ) -> Result<u64, api::Error> {
        let path = object_path(UCS_DOWNLOADS, &format!("{name}.ucs"));
        self.api().download(&path, writer, size_limit)
    }
}

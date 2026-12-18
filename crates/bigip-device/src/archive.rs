// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read-only views of the configuration in BIG-IP archives.

use std::{
    collections::BTreeMap,
    fmt,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    str::FromStr,
};

use bigip_adaptor::Call;
use bigip_adaptor::{Bound, Read as Load, archive::OpenedArchive};
use bigip_archive::{
    open::{ConfigSet, Error as OpenError, Limits, Options, Scope, open},
    ucs::ConfigMember,
};
use bigip_archive_input::{PassphraseOptions, resolve_passphrase};
use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use bigip_model::object::View;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Scf,
    Ucs,
    Qkview,
}

impl From<Format> for bigip_archive::open::Format {
    fn from(format: Format) -> Self {
        match format {
            Format::Scf => Self::Scf,
            Format::Ucs => Self::Ucs,
            Format::Qkview => Self::Qkview,
        }
    }
}

/// A name that is not the name of an archive format.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("an archive format is scf, ucs or qkview")]
pub struct FormatError;

impl FromStr for Format {
    type Err = FormatError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "scf" => Ok(Self::Scf),
            "ucs" => Ok(Self::Ucs),
            "qkview" => Ok(Self::Qkview),
            _ => Err(FormatError),
        }
    }
}

/// Returns options that never ask a person, because a library call can run in a
/// service without a terminal.
#[must_use]
pub fn without_prompt(passphrase: Option<String>) -> PassphraseOptions {
    PassphraseOptions {
        explicit: passphrase,
        allow_prompt: false,
        ..PassphraseOptions::default()
    }
}

#[derive(Debug, Serialize)]
pub struct Provenance {
    pub format: Format,
    pub path: PathBuf,
    pub sha256: String,
    pub members: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("cannot read the archive {}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("snapshot size exceeds its input limit")]
    Size,
    #[error(transparent)]
    Archive(#[from] OpenError),
    /// The adaptor could not make a view of the archive.
    #[error(transparent)]
    View(Box<bigip_adaptor::Problem>),
}

/// The configuration files of an archive, and where they came from.
pub struct ArchiveSnapshot {
    pub provenance: Provenance,
    /// The files of traffic objects, with their partitions.
    pub sources: Vec<ConfigMember>,
}

/// Configuration text can contain secrets, so it is not in the output.
impl fmt::Debug for ArchiveSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchiveSnapshot")
            .field("provenance", &self.provenance)
            .finish_non_exhaustive()
    }
}

impl ArchiveSnapshot {
    /// Opens an archive of the given format.
    ///
    /// The path and the digest identify the archive. The time of the file does
    /// not, because it is not a time from the appliance.
    ///
    /// # Errors
    /// Returns an error if the archive is unreadable, too large, malformed or
    /// not supported.
    pub fn open(
        path: &Path,
        format: Format,
        passphrase: &PassphraseOptions,
    ) -> Result<Self, Error> {
        let set = open_file(path, format, passphrase)?;
        Ok(Self::from_set(path, format, &set))
    }

    /// Returns all the configuration text in an archive.
    ///
    /// [`Self::sources`] contains only the files with traffic objects. This
    /// text also contains the base, user and script files, and the BIG-IP
    /// definitions if the archive has them.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::open`].
    pub fn all_text(
        path: &Path,
        format: Format,
        passphrase: &PassphraseOptions,
    ) -> Result<String, Error> {
        Ok(open_file(path, format, passphrase)?.text())
    }

    /// Parses an archive in memory. It opens no file and asks for no
    /// passphrase, so an encrypted archive is refused.
    ///
    /// # Errors
    /// Returns an error if the archive is too large, is encrypted or is not valid.
    pub fn from_bytes(bytes: &[u8], format: Format) -> Result<Self, Error> {
        let set = open_bytes(bytes, format, None)?;
        Ok(Self::from_set(Path::new("memory"), format, &set))
    }

    fn from_set(path: &Path, format: Format, set: &ConfigSet) -> Self {
        let sources: Vec<ConfigMember> = set
            .scope(Scope::Partition)
            .filter_map(|file| {
                Some(ConfigMember {
                    path: file.path.clone(),
                    partition: file.partition.clone(),
                    source: file.text()?.to_owned(),
                })
            })
            .collect();
        let members = if format == Format::Scf {
            Vec::new()
        } else {
            sources.iter().map(|member| member.path.clone()).collect()
        };
        Self {
            provenance: Provenance {
                format,
                path: path.to_owned(),
                sha256: set.sha256.clone(),
                members,
            },
            sources,
        }
    }
}

/// Opens an archive file. All format, limit and decryption logic is in
/// [`bigip_archive::open`].
pub(crate) fn open_file(
    path: &Path,
    format: Format,
    passphrase: &PassphraseOptions,
) -> Result<ConfigSet, Error> {
    open_bytes(&read_file(path)?, format, Some(passphrase))
}

pub(crate) fn open_bytes(
    bytes: &[u8],
    format: Format,
    passphrase: Option<&PassphraseOptions>,
) -> Result<ConfigSet, Error> {
    let provider = passphrase.map(|passphrase| move || resolve_passphrase(passphrase));
    let options = Options {
        format: Some(format.into()),
        passphrase: provider
            .as_ref()
            .map(|provider| provider as &bigip_archive::PassphraseProvider<'_>),
        limits: Limits::default(),
    };
    Ok(open(bytes, &options)?)
}

fn read_file(path: &Path) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let read_error = |source| Error::Read {
        path: path.to_owned(),
        source,
    };
    let metadata = std::fs::metadata(path).map_err(read_error)?;
    if !metadata.is_file() {
        return Err(read_error(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "expected a regular configuration snapshot file",
        )));
    }
    let limit = Limits::default().input;
    if metadata.len() > limit {
        return Err(Error::Size);
    }
    File::open(path)
        .map_err(read_error)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    Ok(bytes)
}

pub struct ArchiveDriver {
    provenance: Provenance,
    /// Every object of the archive, from the adaptor.
    view: View,
}

impl fmt::Debug for ArchiveDriver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchiveDriver")
            .field("provenance", &self.provenance)
            .field("objects", &self.view.objects().count())
            .finish_non_exhaustive()
    }
}

impl ArchiveDriver {
    /// Opens a read-only archive for an estate preview.
    ///
    /// # Errors
    /// Returns an error if the archive is unreadable, too large, malformed or
    /// not supported.
    pub fn open(
        path: &Path,
        format: Format,
        passphrase: &PassphraseOptions,
    ) -> Result<Self, Error> {
        Self::from_set(path, format, open_file(path, format, passphrase)?)
    }

    /// Makes an index of an SCF, a decrypted UCS or a `QKView` that is in
    /// memory.
    ///
    /// # Errors
    /// Returns an error if the archive is too large, is encrypted or is not valid.
    pub fn from_bytes(bytes: &[u8], format: Format) -> Result<Self, Error> {
        Self::from_set(
            Path::new("memory"),
            format,
            open_bytes(bytes, format, None)?,
        )
    }

    fn from_set(path: &Path, format: Format, set: ConfigSet) -> Result<Self, Error> {
        let provenance = ArchiveSnapshot::from_set(path, format, &set).provenance;
        let source = Bound::Codec(std::sync::Arc::new(OpenedArchive(set)));
        // The archive gives every object, whatever kind the read names.
        let read = Load::kind("ltm virtual");
        let view = bigip_adaptor::load(&Call::new(), "archive", &source, &read)
            .map_err(|problem| Error::View(Box::new(problem)))?;
        Ok(Self { provenance, view })
    }

    #[must_use]
    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// Returns the paths of the supported objects. A name with two
    /// definitions, such as a DNS name with two record types, is not in the
    /// result.
    pub fn inventory(&self) -> impl Iterator<Item = (Kind, &str)> {
        let managed: Vec<_> = self
            .view
            .objects()
            .filter_map(|object| Some((managed_kind(object.kind())?, object.name()?)))
            .collect();
        let mut counts = BTreeMap::<_, usize>::new();
        for found in &managed {
            *counts.entry(*found).or_default() += 1;
        }
        counts
            .into_iter()
            .filter(|&(_, count)| count == 1)
            .map(|(found, _)| found)
    }

    /// Reads only the fields in a plan.
    ///
    /// If a field is missing or not supported, the result is `Unknown`. An
    /// observation from an archive cannot authorise a write.
    ///
    /// BIG-IP DNS can have one name for many record types. The `record_type` in
    /// `desired` then selects the object, and without it the result is
    /// `Unknown`.
    #[must_use]
    pub fn observe(&self, id: &ObjectId, desired: &Value) -> Observation {
        let options = crate::managed::view::Options {
            revision: crate::managed::view::Revision::Fixed(format!(
                "archive:{}",
                self.provenance.sha256
            )),
            implicit_empty_rules: self.provenance.format != Format::Qkview,
        };
        crate::managed::view::observe_in(&self.view, id, desired, &options)
    }
}

/// The managed kind of a catalogue kind.
fn managed_kind(kind: &bigip_model::object::Kind) -> Option<Kind> {
    let kind = kind.as_str();
    Some(match kind {
        "ltm rule" => Kind::Rule,
        "ltm virtual" => Kind::Virtual,
        "ltm pool" => Kind::Pool,
        _ if kind.starts_with("ltm monitor ") => Kind::Monitor,
        _ if kind.starts_with("gtm pool ") => Kind::DnsPool,
        _ if kind.starts_with("gtm wideip ") => Kind::WideIp,
        _ => return None,
    })
}

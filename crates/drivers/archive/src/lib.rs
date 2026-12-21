// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A thin driver over `bigip-archive`. It gets bytes from its transport,
//! gives them to [`bigip_archive::open()`], and returns the files of the
//! archive with their scope and provenance. All format, decryption and limit
//! logic is in `bigip-archive`.

#[cfg(feature = "certificates")]
pub mod certificates;

use bigip_archive::open::{Error, Limits, Options};
use bigip_call::{Call, Class, Problem};
use bigip_transport::ByteSource;

pub use bigip_archive::{
    PassphraseProvider, UcsError,
    open::{ConfigSet, File, Format, Scope},
};

/// Parses the explicit format name used by the archive bindings.
///
/// # Errors
/// The name does not identify a supported archive format.
pub fn parse_format(name: &str) -> Result<Format, Problem> {
    match name {
        "scf" => Ok(Format::Scf),
        "ucs" => Ok(Format::Ucs),
        "qkview" => Ok(Format::Qkview),
        _ => Err(Problem::new(
            Class::Invalid,
            "bigip.archive.format",
            "an archive format is scf, ucs or qkview",
        )),
    }
}

/// The files of one archive, and the name of its source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub set: ConfigSet,
    /// The name of the source, from its transport.
    pub name: String,
}

/// How to open an archive.
#[derive(Clone, Copy, Default)]
pub struct Open<'a> {
    /// The format that the caller expects. Without it, the driver finds it.
    pub format: Option<Format>,
    /// Gives the passphrase of an encrypted UCS.
    pub passphrase: Option<&'a PassphraseProvider<'a>>,
}

impl std::fmt::Debug for Open<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Open")
            .field("format", &self.format)
            .field("passphrase", &self.passphrase.is_some())
            .finish()
    }
}

/// Opens an archive of any format: a UCS, an encrypted UCS, a `QKView` or a
/// saved configuration file.
///
/// # Errors
/// `exhausted` over a limit, `missing-input` for an encrypted archive without a
/// passphrase, and `invalid` for bytes that are not an archive of the format.
/// A failed read of the source keeps the class that its transport gave.
pub fn open(call: &Call, source: &dyn ByteSource, how: Open<'_>) -> Result<Opened, Problem> {
    let limits = Limits::default();
    let bytes = source.read_all(call, limits.input)?;
    let options = Options {
        format: how.format,
        passphrase: how.passphrase,
        limits,
    };
    let set = bigip_archive::open(&bytes, &options).map_err(|error| problem(&error))?;
    Ok(Opened {
        set,
        name: source.name().into(),
    })
}

/// The archive driver over one source of bytes, such as a local file, bytes
/// in memory or a file on the device.
#[derive(Debug)]
pub struct ArchiveDriver<S> {
    source: S,
}

impl<S: ByteSource> ArchiveDriver<S> {
    /// A driver over the source.
    pub fn new(source: S) -> Self {
        Self { source }
    }

    /// The source.
    pub fn source(&self) -> &S {
        &self.source
    }

    /// Opens the archive of the source, as [`open`].
    ///
    /// # Errors
    /// As [`open`].
    pub fn open(&self, call: &Call, how: Open<'_>) -> Result<Opened, Problem> {
        open(call, &self.source, how)
    }
}

fn problem(error: &Error) -> Problem {
    let (class, code) = match error {
        Error::Limit(_) => (Class::Exhausted, "bigip.archive.limit"),
        Error::Encrypted => (Class::MissingInput, "bigip.archive.passphrase"),
        Error::Decrypt(_) => (Class::Invalid, "bigip.archive.decrypt"),
        Error::Format(_) => (Class::Invalid, "bigip.archive.format"),
        Error::Encoding(_) => (Class::Invalid, "bigip.archive.encoding"),
        Error::Duplicate(_) => (Class::Invalid, "bigip.archive.duplicate"),
        Error::Empty => (Class::Invalid, "bigip.archive.empty"),
        _ => (Class::Invalid, "bigip.archive.invalid"),
    };
    let mut problem = Problem::new(class, code, error.to_string());
    // The same bytes meet the same limit again.
    problem.retry = bigip_call::Advice::Never;
    problem
}

#[cfg(test)]
mod tests;

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Certificates and SSL profiles, from a device or an archive.
//!
//! REST, tmsh and archives all give the same types.
//!
//! ```no_run
//! use bigip_device::{managed::RestConnection, tls};
//!
//! let device = RestConnection::new("bigip.example.test", "reader", "secret");
//! let mut found = tls::certificates(device)?.certificates;
//! found.retain(|certificate| certificate.key.is_elliptic(256));
//! found.sort_by_key(|certificate| certificate.expires);
//! # Ok::<(), bigip_device::managed::ReadError>(())
//! ```

mod files;
mod profiles;
#[cfg(not(target_family = "wasm"))]
mod rest;
mod text;

use std::{
    fmt,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bigip_conf_tree::value::ObjectPath;
use bigip_model::Report;
use serde::{Serialize, Serializer};

use crate::{
    archive::{Format, contents},
    managed::ReadError,
};
#[cfg(not(target_family = "wasm"))]
use crate::{
    archive::{contents_of_file, without_prompt},
    managed::{ReadConnection, RestConnection, TmshList, TmshTransport, read_tmsh},
};

use text::Names;

const CERTIFICATE: &str = "sys file ssl-cert";
const CLIENT_SSL: &str = "ltm profile client-ssl";
const SERVER_SSL: &str = "ltm profile server-ssl";
const CIPHER_GROUP: &str = "ltm cipher group";
const CIPHER_RULE: &str = "ltm cipher rule";

/// The certificates of a device or an archive.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Certificates {
    /// In order of path. A file with more than one certificate has one entry
    /// for each of them. tmsh gives only the first certificate of a file.
    pub certificates: Vec<Certificate>,
    /// The certificate objects that the source names but does not describe.
    pub unread: Vec<Unread>,
}

/// A certificate object without readable contents. For example, an SCF has the
/// name of each certificate file, but not the file.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Unread {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Certificate {
    /// The object that holds the certificate file.
    #[serde(serialize_with = "as_text")]
    pub path: ObjectPath,
    /// The position of this certificate in the file. The first is 1.
    pub position: usize,
    /// The names in BIG-IP order, for example `CN=www.example.test,O=Example`.
    pub subject: String,
    pub issuer: String,
    /// JSON has this as seconds from the start of 1970.
    #[serde(serialize_with = "as_seconds")]
    pub expires: SystemTime,
    pub key: PublicKey,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PublicKey {
    #[serde(serialize_with = "as_text")]
    pub algorithm: KeyAlgorithm,
    pub bits: u32,
    /// The BIG-IP name of the curve, for example `prime256v1`.
    pub curve: Option<String>,
}

impl PublicKey {
    /// Returns true for an elliptic curve key of this size. The size of the
    /// NIST curve P-256, or `prime256v1`, is 256.
    #[must_use]
    pub fn is_elliptic(&self, bits: u32) -> bool {
        self.algorithm == KeyAlgorithm::Ec && self.bits == bits
    }
}

/// `RSA 2048`, or `EC 256 prime256v1`.
impl fmt::Display for PublicKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let algorithm = self.algorithm.to_string().to_ascii_uppercase();
        write!(formatter, "{algorithm} {}", self.bits)?;
        match &self.curve {
            Some(curve) => write!(formatter, " {curve}"),
            None => Ok(()),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[non_exhaustive]
pub enum KeyAlgorithm {
    Dsa,
    Ec,
    Rsa,
    /// A word that this library does not know.
    Other(String),
}

impl From<&str> for KeyAlgorithm {
    /// BIG-IP adds the half of the key pair, as in `rsa-public`.
    fn from(word: &str) -> Self {
        let word = word
            .strip_suffix("-public")
            .or_else(|| word.strip_suffix("-private"))
            .unwrap_or(word);
        match word {
            "dsa" => Self::Dsa,
            "ec" => Self::Ec,
            "rsa" => Self::Rsa,
            _ => Self::Other(word.to_owned()),
        }
    }
}

impl fmt::Display for KeyAlgorithm {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Dsa => "dsa",
            Self::Ec => "ec",
            Self::Rsa => "rsa",
            Self::Other(word) => word,
        })
    }
}

/// A client SSL or server SSL profile, with the settings that it inherits.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SslProfile {
    #[serde(serialize_with = "as_text")]
    pub path: ObjectPath,
    pub side: Side,
    /// `None` if the source does not have the parent that sets the ciphers.
    pub ciphers: Option<Ciphers>,
    /// The post-quantum key exchange groups that the profile can use. An empty
    /// list means that the profile has none. `None` means that the source does
    /// not have a definition that decides this.
    ///
    /// Only TLS 1.3 uses these groups. Thus a profile that disables TLS 1.3 has
    /// none, although its cipher group names some.
    pub post_quantum: Option<Vec<String>>,
}

impl SslProfile {
    /// Returns true if the profile can make a post-quantum key exchange.
    /// Returns `None` if the source cannot show that.
    #[must_use]
    pub fn is_post_quantum(&self) -> Option<bool> {
        self.post_quantum.as_ref().map(|groups| !groups.is_empty())
    }
}

/// The part that BIG-IP has in the TLS connection.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// A client SSL profile, for connections from clients.
    Client,
    /// A server SSL profile, for connections to pool members.
    Server,
}

impl fmt::Display for Side {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Client => "client",
            Self::Server => "server",
        })
    }
}

/// The source of the cipher suites of a profile.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ciphers {
    /// A cipher string, for example `ECDHE:!RC4`.
    Suites(String),
    /// A cipher group.
    Group(#[serde(serialize_with = "as_text")] ObjectPath),
}

impl fmt::Display for Ciphers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Suites(suites) => formatter.write_str(suites),
            Self::Group(path) => path.fmt(formatter),
        }
    }
}

/// Reads every certificate in the certificate files of a device or an archive.
///
/// # Errors
/// Returns an error if the driver fails, or its answer is not valid. A
/// certificate without readable contents is not an error. Refer to
/// [`Certificates::unread`].
#[cfg(not(target_family = "wasm"))]
pub fn certificates(source: impl Into<ReadConnection>) -> Result<Certificates, ReadError> {
    let listed = |transport: &dyn TmshTransport| {
        let output = read_tmsh(transport, &TmshList::every(&[CERTIFICATE]))?.text;
        Ok(text::certificates(&output, Names::FromRoot, None))
    };
    match source.into() {
        ReadConnection::Archive(file) => {
            let passphrase = without_prompt(file.passphrase);
            archived_certificates(&contents_of_file(&file.path, file.format, &passphrase)?)
        }
        ReadConnection::Rest(connection @ RestConnection { tmsh: false, .. }) => {
            rest::certificates(&connection.connect()?)
        }
        ReadConnection::Rest(connection) => listed(&connection.connect()?),
        #[cfg(feature = "ssh")]
        ReadConnection::Ssh(connection) => listed(&connection),
    }
}

/// Reads every client SSL and server SSL profile.
///
/// # Errors
/// Returns an error if the driver fails, or its answer is not valid.
#[cfg(not(target_family = "wasm"))]
pub fn ssl_profiles(source: impl Into<ReadConnection>) -> Result<Vec<SslProfile>, ReadError> {
    const KINDS: [&str; 4] = [CLIENT_SSL, SERVER_SSL, CIPHER_GROUP, CIPHER_RULE];
    let listed = |transport: &dyn TmshTransport| {
        let output = read_tmsh(transport, &TmshList::every(&KINDS))?.text;
        text::profiles(&output, Names::FromRoot).resolve()
    };
    match source.into() {
        ReadConnection::Archive(file) => {
            let passphrase = without_prompt(file.passphrase);
            let contents = contents_of_file(&file.path, file.format, &passphrase)?;
            text::profiles(&contents.text, Names::Full).resolve()
        }
        ReadConnection::Rest(connection @ RestConnection { tmsh: false, .. }) => {
            rest::profiles(&connection.connect()?)?.resolve()
        }
        ReadConnection::Rest(connection) => listed(&connection.connect()?),
        #[cfg(feature = "ssh")]
        ReadConnection::Ssh(connection) => listed(&connection),
    }
}

/// Does the same as [`certificates`], for an archive in memory. It opens no
/// file, so a browser can use it.
///
/// # Errors
/// Returns an error if the archive is too large, is encrypted or is not valid.
pub fn certificates_in(archive: &[u8], format: Format) -> Result<Certificates, ReadError> {
    archived_certificates(&contents(archive, format, None)?)
}

/// Does the same as [`ssl_profiles`], for an archive in memory.
///
/// # Errors
/// Returns an error if the archive is too large, is encrypted or is not valid.
pub fn ssl_profiles_in(archive: &[u8], format: Format) -> Result<Vec<SslProfile>, ReadError> {
    text::profiles(&contents(archive, format, None)?.text, Names::Full).resolve()
}

fn archived_certificates(contents: &crate::archive::Contents) -> Result<Certificates, ReadError> {
    let files = match &contents.archive {
        Some(archive) => files::certificate_files(archive)?,
        None => files::Files::default(),
    };
    Ok(text::certificates(
        &contents.text,
        Names::Full,
        Some(&files),
    ))
}

fn object_path(text: &str) -> Result<ObjectPath, ReadError> {
    ObjectPath::parse_qualified(text)
        .map_err(|error| ReadError::invalid("configuration", error.to_string()))
}

/// Returns `None` for a time that this computer cannot hold.
fn time(seconds: i64) -> Option<SystemTime> {
    let distance = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        UNIX_EPOCH.checked_sub(distance)
    } else {
        UNIX_EPOCH.checked_add(distance)
    }
}

/// Returns an error and its causes as one line.
fn reason(error: &(dyn std::error::Error + 'static)) -> String {
    Report::new(error).to_string()
}

fn as_seconds<S: Serializer>(time: &SystemTime, serializer: S) -> Result<S::Ok, S::Error> {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()),
        Err(before) => i64::try_from(before.duration().as_secs()).map(|seconds| -seconds),
    };
    serializer.serialize_i64(seconds.map_err(serde::ser::Error::custom)?)
}

fn as_text<S: Serializer>(value: &impl fmt::Display, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

#[cfg(test)]
mod tests;

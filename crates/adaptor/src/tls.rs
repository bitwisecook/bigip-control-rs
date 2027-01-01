// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The TLS findings: the certificates and the SSL profiles of a view.
//!
//! The findings read the objects of a view, whatever the source. REST, tmsh
//! and an archive give the same certificate fields. tmsh gives only the first
//! certificate of a bundle.
//!
//! ```
//! use bigip_adaptor::{View, tls};
//!
//! fn elliptic(view: &View) -> Vec<String> {
//!     let mut found = tls::certificates(view).certificates;
//!     found.retain(|certificate| certificate.key.is_elliptic(256));
//!     found.sort_by_key(|certificate| certificate.expires);
//!     found.iter().map(|certificate| certificate.path.to_string()).collect()
//! }
//! ```

mod profiles;
pub mod rollout;

use std::{
    fmt,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bigip_call::{Class, Problem};
use bigip_conf_tree::value::ObjectPath;
use bigip_object::{
    FieldState, Kind, ObjectRef, Observation, Presence, ReadRefusal, UnreadReason, Value, View,
};

use profiles::{Configuration, Group, Profile};

/// The kind of a certificate file.
const CERTIFICATE: &str = "sys/file/ssl-cert";
const CLIENT_SSL: &str = "ltm/profile/client-ssl";
const SERVER_SSL: &str = "ltm/profile/server-ssl";
const CIPHER_GROUP: &str = "ltm/cipher/group";
const CIPHER_RULE: &str = "ltm/cipher/rule";

/// The kinds that the findings read.
#[must_use]
pub fn kinds() -> [Kind; 5] {
    [
        CERTIFICATE,
        CLIENT_SSL,
        SERVER_SSL,
        CIPHER_GROUP,
        CIPHER_RULE,
    ]
    .map(Kind::new)
}

/// The certificates of a view.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Certificates {
    /// In order of path. A file with more than one certificate has one entry
    /// for each of them. tmsh gives only the first certificate of a file.
    pub certificates: Vec<Certificate>,
    /// The certificate objects that the view names but does not describe.
    pub unread: Vec<Unread>,
}

/// A certificate object without facts. For example, an SCF has the name of
/// each certificate file, but not the file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unread {
    /// The full path of the object.
    pub path: String,
    /// Why the view has no facts.
    pub reason: String,
}

/// Expiry metadata for the configured certificate objects in a single view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CertificateExpiryInventory {
    /// Authority of the view. Carry this with object keys when combining views.
    pub authority: String,
    /// Oldest answer time in the view, if known.
    pub read_at: Option<SystemTime>,
    /// Whether the view covered certificate objects in every partition.
    /// This describes inventory coverage independently of readable expiry values.
    pub complete: bool,
    /// A refusal to read this kind, if the view recorded one.
    pub refusal: Option<ReadRefusal>,
    /// Present or unresolved objects, ordered by key. Proven absences are omitted.
    pub files: Vec<CertificateFileExpiry>,
}

/// Expiry evidence for a configured certificate file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CertificateFileExpiry {
    /// The file's object key.
    pub key: ObjectRef,
    /// The expiry reported on the file object, as signed Unix seconds.
    pub expires_unix_seconds: Result<i64, ExpiryUnavailable>,
}

/// Why an expiry could not be determined.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ExpiryUnavailable {
    /// The source could not establish whether the named file exists.
    #[error("certificate file presence is unknown ({0})")]
    PresenceUnknown(UnreadReason),
    /// The source did not read the field.
    #[error("certificate expiry was unread ({0})")]
    Unread(UnreadReason),
    /// The field had no expiry value.
    #[error("certificate expiry was unset")]
    Missing,
    /// The field was unparseable or had an unexpected type.
    #[error("certificate expiry was not a Unix timestamp")]
    Invalid,
    /// The timestamp cannot be represented on this host.
    #[error("certificate expiry is outside the host timestamp range")]
    OutOfRange,
}

/// Projects expiry from a view of certificate files. This uses only the
/// file-level expiry field in the supplied view and makes no requests.
/// A bundle contributes the expiry reported on the file object.
/// For per-certificate details, use [`certificates`].
#[must_use]
pub fn certificate_expiry_inventory(view: &View) -> CertificateExpiryInventory {
    let kind = Kind::new(CERTIFICATE);
    let refusal = view.refusal(&kind).cloned();
    let files = view
        .observations()
        .values()
        .filter(|file| file.key.kind == kind)
        .filter_map(|file| {
            let expires = match &file.presence {
                Presence::Present => file_expiry(file),
                Presence::Unknown(reason) => {
                    Err(ExpiryUnavailable::PresenceUnknown(reason.clone()))
                }
                Presence::Absent => return None,
            };
            Some(CertificateFileExpiry {
                key: file.key.clone(),
                expires_unix_seconds: expires,
            })
        })
        .collect();
    CertificateExpiryInventory {
        authority: view.authority().to_owned(),
        read_at: view.read_at(),
        complete: refusal.is_none() && view.is_complete(&kind),
        refusal,
        files,
    }
}

fn file_expiry(file: &Observation) -> Result<i64, ExpiryUnavailable> {
    match file.fields.get("expiration-date") {
        Some(FieldState::Known {
            value: Value::Integer(seconds),
            ..
        }) => Ok(*seconds),
        Some(FieldState::Unread(reason)) => Err(ExpiryUnavailable::Unread(reason.clone())),
        Some(FieldState::Known { .. } | FieldState::Opaque(_)) => Err(ExpiryUnavailable::Invalid),
        Some(FieldState::ExplicitNull | FieldState::Unset) => Err(ExpiryUnavailable::Missing),
        None => Err(ExpiryUnavailable::Unread(UnreadReason::NotRequested)),
    }
}

/// One certificate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Certificate {
    /// The object that holds the certificate file.
    pub path: ObjectPath,
    /// The position of this certificate in the file. The first is 1.
    pub position: usize,
    /// The names in BIG-IP order, for example `CN=www.example.test,O=Example`.
    pub subject: String,
    /// The name of the issuer, in the same order.
    pub issuer: String,
    /// The end of the validity.
    pub expires: SystemTime,
    /// The public key.
    pub key: PublicKey,
}

/// The public key of a certificate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicKey {
    /// The algorithm.
    pub algorithm: KeyAlgorithm,
    /// The size, in bits.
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

/// The algorithm of a key.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[non_exhaustive]
pub enum KeyAlgorithm {
    /// DSA.
    Dsa,
    /// An elliptic curve.
    Ec,
    /// RSA.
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
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SslProfile {
    /// The full path.
    pub path: ObjectPath,
    /// Client or server.
    pub side: Side,
    /// `None` if the view does not have the parent that sets the ciphers.
    pub ciphers: Option<Ciphers>,
    /// The post-quantum key exchange groups that the profile can use. An empty
    /// list means that the profile has none. `None` means that the view does
    /// not have a definition that decides this.
    ///
    /// Only TLS 1.3 uses these groups. Thus a profile that disables TLS 1.3 has
    /// none, although its cipher group names some.
    pub post_quantum: Option<Vec<String>>,
}

impl SslProfile {
    /// Returns true if the profile can make a post-quantum key exchange.
    /// Returns `None` if the view cannot show that.
    #[must_use]
    pub fn is_post_quantum(&self) -> Option<bool> {
        self.post_quantum.as_ref().map(|groups| !groups.is_empty())
    }
}

/// The part that BIG-IP has in the TLS connection.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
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
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Ciphers {
    /// A cipher string, for example `ECDHE:!RC4`.
    Suites(String),
    /// A cipher group.
    Group(ObjectPath),
}

impl fmt::Display for Ciphers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Suites(suites) => formatter.write_str(suites),
            Self::Group(path) => path.fmt(formatter),
        }
    }
}

/// An SSL profile or a cipher group that does not have a full path.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{0} is not a full path")]
pub struct NotAPath(pub String);

/// The full name of an object.
fn name(found: &Observation) -> String {
    found.key.name.as_deref().unwrap_or_default().to_owned()
}

/// The present objects of a kind in a view.
fn present<'v>(view: &'v View, kind: &str) -> impl Iterator<Item = &'v Observation> {
    let kind = Kind::new(kind);
    view.observations()
        .values()
        .filter(move |found| found.key.kind == kind && found.presence == Presence::Present)
}

/// Every certificate in the certificate files of a view. A certificate file
/// without facts is not lost: it is in [`Certificates::unread`].
#[must_use]
pub fn certificates(view: &View) -> Certificates {
    let mut result = Certificates::default();
    for file in present(view, CERTIFICATE) {
        let path = name(file);
        match certificates_of(file) {
            Ok(found) => result.certificates.extend(found),
            Err(reason) => result.unread.push(Unread { path, reason }),
        }
    }
    result
        .certificates
        .sort_by_cached_key(|found| (found.path.to_string(), found.position));
    result
        .unread
        .sort_by(|left, right| left.path.cmp(&right.path));
    result
}

/// The certificates of one file. A bundle has a part for each certificate,
/// the first one too. Any other file has the facts of its one certificate.
fn certificates_of(file: &Observation) -> Result<Vec<Certificate>, String> {
    let path = ObjectPath::parse_qualified(&name(file)).map_err(|error| error.to_string())?;
    let mut parts: Vec<(usize, &Observation)> = file
        .parts
        .iter()
        .map(|(name, part)| {
            let position = name.rsplit_once('.').and_then(|(_, n)| n.parse().ok());
            (position.unwrap_or(usize::MAX), part)
        })
        .collect();
    parts.sort_by_key(|(position, _)| *position);
    let each: Vec<&Observation> = if parts.is_empty() {
        vec![file]
    } else {
        parts.into_iter().map(|(_, part)| part).collect()
    };
    each.into_iter()
        .enumerate()
        .map(|(index, found)| {
            Ok(Certificate {
                path: path.clone(),
                position: index + 1,
                subject: text(found, "subject").unwrap_or_default(),
                issuer: text(found, "issuer").unwrap_or_default(),
                expires: time(integer(found, "expiration-date")?)
                    .ok_or("the expiry date is out of range")?,
                key: PublicKey {
                    algorithm: KeyAlgorithm::from(
                        text(found, "key-type").unwrap_or_default().as_str(),
                    ),
                    bits: u32::try_from(integer(found, "certificate-key-size")?)
                        .map_err(|_| "the key size is out of range")?,
                    curve: text(found, "certificate-key-curve-name")
                        .filter(|curve| curve != "none"),
                },
            })
        })
        .collect()
}

/// Whether a certificate and a key are a pair: they have the same public key.
///
/// # Errors
/// A source that does not give one of the two public keys, or a key that has a
/// passphrase. The answer is never a false `no`. See [`crate::field::value`].
pub fn is_pair(certificate: &Observation, key: &Observation) -> Result<bool, Problem> {
    Ok(public_key(certificate)? == public_key(key)?)
}

fn public_key(file: &Observation) -> Result<&Value, Problem> {
    let missing = || {
        let text = format!("{} has no public key", file.key);
        Problem::new(Class::Invalid, crate::field::NOT_READABLE, text).target(file.key.to_string())
    };
    crate::field::value(file, "public-key")?.ok_or_else(missing)
}

fn text(found: &Observation, field: &str) -> Option<String> {
    match found.fields.get(field)?.value()? {
        Value::Text(text) => Some(text.to_string()),
        _ => None,
    }
}

/// A number that the facts of a certificate need.
fn integer(found: &Observation, field: &str) -> Result<i64, String> {
    match found.fields.get(field) {
        Some(state) => match state.value() {
            Some(Value::Integer(number)) => Ok(*number),
            _ => match state {
                FieldState::Opaque(text) => Err(format!("{field} is not a number: {text}")),
                _ => Err("the source does not give the facts of the certificate".into()),
            },
        },
        None => Err("the source does not give the facts of the certificate".into()),
    }
}

fn time(seconds: i64) -> Option<SystemTime> {
    let distance = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        UNIX_EPOCH.checked_sub(distance)
    } else {
        UNIX_EPOCH.checked_add(distance)
    }
}

/// Every client SSL and server SSL profile of a view, with what it inherits.
///
/// # Errors
/// A profile or a cipher group that does not have a full path.
pub fn ssl_profiles(view: &View) -> Result<Vec<SslProfile>, NotAPath> {
    let mut configuration = Configuration::default();
    for rule in present(view, CIPHER_RULE) {
        let groups = set(rule, "dh-groups").unwrap_or_else(|| "DEFAULT".into());
        configuration.rules.insert(name(rule), groups);
    }
    for group in present(view, CIPHER_GROUP) {
        let group_rules = Group {
            allow: links(group, "allow"),
            require: links(group, "require"),
            exclude: links(group, "exclude"),
        };
        configuration.groups.insert(name(group), group_rules);
    }
    for (kind, side) in [(CLIENT_SSL, Side::Client), (SERVER_SSL, Side::Server)] {
        for profile in present(view, kind) {
            let settings = Profile {
                parent: set(profile, "defaults-from").filter(|parent| parent != "none"),
                cipher_group: set(profile, "cipher-group"),
                ciphers: set(profile, "ciphers"),
                options: set(profile, "options").map(|options| {
                    let block = options
                        .trim()
                        .strip_prefix('{')
                        .and_then(|o| o.strip_suffix('}'));
                    block.unwrap_or(&options).trim().to_owned()
                }),
            };
            configuration
                .profiles
                .insert((side, name(profile)), settings);
        }
    }
    configuration.resolve()
}

/// A setting that the object states. A setting that it leaves out is `None`,
/// so the profile inherits it. A default of the pack is a setting too.
fn set(found: &Observation, field: &str) -> Option<String> {
    match found.fields.get(field)? {
        FieldState::Known {
            value: Value::Text(text),
            ..
        } => Some(text.to_string()),
        _ => None,
    }
}

fn links(found: &Observation, field: &str) -> Vec<String> {
    match found.fields.get(field).and_then(FieldState::value) {
        Some(Value::List(items)) => items.iter().map(ToString::to_string).collect(),
        _ => vec![],
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Pure input handling for the estate compiler.

mod canonical;
mod catalog;
mod schema;
mod yaml;

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::Value;
use thiserror::Error;

pub use catalog::{
    AssignmentGrant, AssignmentKey, Catalog, DefinitionGrant, DefinitionKind, DefinitionPin,
    DeploymentKey, ImportMode, ResolvedAssignment, ResolvedImport,
};

/// The role assigned by the caller to a document in a stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentRole {
    Definition,
    Assignment,
    Snapshot,
    ClaimSet,
    Mandate,
}

impl DocumentRole {
    const fn tag(self) -> &'static str {
        match self {
            Self::Definition => "estate.definition",
            Self::Assignment => "estate.assignment",
            Self::Snapshot => "estate.snapshot",
            Self::ClaimSet => "estate.claim-set",
            Self::Mandate => "estate.mandate",
        }
    }
}

/// A one-based input line and column.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// Origin of a value. The path is a JSON pointer relative to the document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Location {
    pub file: String,
    pub document: usize,
    pub path: String,
    pub position: Position,
}

impl fmt::Display for Location {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "{}:{}:{} (document {}, path \"{}\")",
            self.file, self.position.line, self.position.column, self.document, self.path,
        )
    }
}

/// A strict trial document that retains its source locations.
#[derive(Clone)]
pub struct Document {
    record: Record,
    digest: Digest,
}

#[derive(Clone)]
struct Record {
    file: String,
    index: usize,
    role: DocumentRole,
    value: Value,
    positions: BTreeMap<String, Position>,
}

impl fmt::Debug for Document {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Document")
            .field("role", &self.role())
            .field("source", &self.location(""))
            .field("digest", &self.digest)
            .finish_non_exhaustive()
    }
}

/// Content identity under the frozen trial schema.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Digest([u8; 32]);

impl Digest {
    /// Fingerprint a typed record using the shared estate trial encoding.
    ///
    /// # Errors
    ///
    /// Returns an error when the record has no valid JSON wire representation.
    pub fn of<T: Serialize>(domain_tag: &str, value: &T) -> Result<Self, serde_json::Error> {
        digest_payload(domain_tag, value)
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(out, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl Serialize for Digest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Digest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = String::deserialize(deserializer)?;
        let mut bytes = [0; 32];
        if wire.len() != 64
            || !wire
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(D::Error::custom("expected a lower-case SHA-256 digest"));
        }
        let (pairs, _) = wire.as_bytes().as_chunks::<2>();
        for (byte, pair) in bytes.iter_mut().zip(pairs) {
            let digit = |n: u8| {
                if n.is_ascii_digit() {
                    n - b'0'
                } else {
                    n - b'a' + 10
                }
            };
            *byte = (digit(pair[0]) << 4) | digit(pair[1]);
        }
        Ok(Self(bytes))
    }
}

pub(crate) fn digest_payload<T: Serialize>(
    tag: &str,
    value: &T,
) -> Result<Digest, serde_json::Error> {
    Ok(canonical::digest_payload(
        tag,
        &serde_json::to_value(value)?,
    ))
}

/// A failed definition read or resolution.
#[derive(Debug, Error)]
pub enum DefinitionError {
    #[error("{at}: {reason}")]
    Input { at: Location, reason: &'static str },
    #[error("{second}: duplicate key (first value at {first})")]
    DuplicateKey {
        first: Box<Location>,
        second: Box<Location>,
    },
    #[error("{at}: unknown field")]
    UnknownField { at: Location },
    #[error("{second}: changed content under an immutable pin (first accepted at {first})")]
    PinConflict {
        first: Box<Location>,
        second: Box<Location>,
    },
    #[error("{at}: the selected reference is outside the authenticated assignment grant")]
    OutsideGrant { at: Location },
    #[error("{at}: the selected immutable record is unavailable")]
    Unavailable { at: Location },
}

impl Document {
    fn new(
        file: String,
        index: usize,
        role: DocumentRole,
        value: Value,
        positions: BTreeMap<String, Position>,
    ) -> Result<Self, DefinitionError> {
        let record = Record {
            file,
            index,
            role,
            value,
            positions,
        };
        schema::validate(&record)?;
        let digest = canonical::digest(role, &record.value);
        Ok(Self { record, digest })
    }

    /// The role supplied by the caller when reading the stream.
    #[must_use]
    pub const fn role(&self) -> DocumentRole {
        self.record.role
    }

    /// The immutable data under its declared role.
    #[must_use]
    pub const fn value(&self) -> &Value {
        &self.record.value
    }

    /// The validated contents' identity, independent of file and whitespace.
    #[must_use]
    pub const fn digest(&self) -> Digest {
        self.digest
    }

    /// Find a source position for a value in this document.
    #[must_use]
    pub fn location(&self, path: &str) -> Option<Location> {
        self.record.location(path)
    }

    fn failure_at(&self, path: &str) -> Location {
        self.record.failure_at(path)
    }

    fn input_error(&self, path: &str, reason: &'static str) -> DefinitionError {
        self.record.input_error(path, reason)
    }
}

impl Record {
    fn location(&self, path: &str) -> Option<Location> {
        self.positions.get(path).map(|&position| Location {
            file: self.file.clone(),
            document: self.index,
            path: path.into(),
            position,
        })
    }

    fn failure_at(&self, path: &str) -> Location {
        let mut ancestor = path;
        while let Some((parent, _)) = ancestor.rsplit_once('/') {
            if let Some(at) = self.location(ancestor) {
                return at;
            }
            ancestor = parent;
        }
        Location {
            file: self.file.clone(),
            document: self.index,
            path: path.into(),
            position: self.positions.get(ancestor).copied().unwrap_or_default(),
        }
    }

    fn input_error(&self, path: &str, reason: &'static str) -> DefinitionError {
        DefinitionError::Input {
            at: self.failure_at(path),
            reason,
        }
    }
}

/// Read a bounded YAML stream of data under the caller's declared document roles.
///
/// `file` labels diagnostics. The caller supplies the input text and one role for
/// each document, in stream order.
///
/// # Errors
///
/// Fails on ambiguous YAML, an unexpected role, excess input, invalid fields or
/// a document count that differs from `roles`.
///
/// # Examples
///
/// ```
/// use bigip_estate::definitions::{DocumentRole, read_stream};
///
/// let yaml = "snapshot: inventory@2\nscope: {domain: branch}";
/// let records = read_stream("inventory.yaml", yaml, &[DocumentRole::Snapshot])?;
/// assert!(records[0].location("/snapshot").is_some());
/// # Ok::<(), bigip_estate::definitions::DefinitionError>(())
/// ```
pub fn read_stream(
    file: &str,
    input: &str,
    roles: &[DocumentRole],
) -> Result<Vec<Document>, DefinitionError> {
    yaml::read(file, input, roles)
}

fn pointer(parent: &str, key: &str) -> String {
    format!("{parent}/{}", key.replace('~', "~0").replace('/', "~1"))
}

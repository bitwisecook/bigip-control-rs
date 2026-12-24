// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Certificate, key and data group files of the device.
//!
//! A step adds a file under a new name or removes a file. It never changes the
//! content of a file, so the change of a reference is the switch, and the
//! earlier file stays until a later step removes it. An external data group
//! takes its file only at creation, so there a new data group is the switch. A
//! step names its content
//! by token and by digest. No content is in an edit, a preview or a journal.

use bigip_call::secret::SecretToken;
use bigip_call::{Class, Problem};
use bigip_object::ObjectRef;
use serde::{Deserialize, Serialize};

use super::network_objects::full_path;
use super::step::{DeviceStep, Review, incomplete};

/// The journal kind of one file object.
pub const KIND: &str = "sys/file-object";
/// The route of one install or removal.
pub const ROUTE: &str = "route:tmsh-file-object:1";
/// The most bytes that a step sends.
pub const LIMIT: u64 = 32 * 1024 * 1024;

/// The sort of a file object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileKind {
    /// A certificate or a bundle of certificates.
    SslCert,
    /// A private key.
    SslKey,
    /// The records of an external data group.
    DataGroup,
}

impl FileKind {
    /// Each sort.
    pub const ALL: [Self; 3] = [Self::SslCert, Self::SslKey, Self::DataGroup];

    /// The component of `/sys file`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SslCert => "ssl-cert",
            Self::SslKey => "ssl-key",
            Self::DataGroup => "data-group",
        }
    }
}

/// The type of the records of a data group file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordType {
    /// Addresses and networks.
    Ip,
    /// Whole numbers.
    Integer,
    /// Text.
    String,
}

impl RecordType {
    /// The native word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ip => "ip",
            Self::Integer => "integer",
            Self::String => "string",
        }
    }

    /// Parses the native word.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Ip, Self::Integer, Self::String]
            .into_iter()
            .find(|known| known.as_str() == word)
    }
}

/// The checksum that the device keeps for a file. It is not a defence against
/// a file that someone made to have the same SHA-1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checksum {
    /// The SHA-1 in lowercase hexadecimal.
    pub sha1: String,
    /// The number of bytes.
    pub size: u64,
}

/// The identity of a file object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileObject {
    /// The sort.
    pub kind: FileKind,
    /// The full path.
    pub name: String,
}

impl FileObject {
    /// The key of its step.
    #[must_use]
    pub fn key(&self) -> ObjectRef {
        ObjectRef::new(KIND, &format!("/{}{}", self.kind.as_str(), self.name))
    }

    /// The object that a key of a step names.
    #[must_use]
    pub fn from_key(key: &ObjectRef) -> Option<Self> {
        let name = key.name.as_deref()?.strip_prefix('/')?;
        let (kind, name) = name.split_at(name.find('/')?);
        let kind = FileKind::ALL.into_iter().find(|k| k.as_str() == kind)?;
        full_path(name).then(|| Self {
            kind,
            name: name.into(),
        })
    }
}

/// One change of a file object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FileStep {
    /// The device gets a file under a name that is free.
    Install {
        /// The object.
        object: FileObject,
        /// The content.
        content: SecretToken,
        /// The SHA-256 of the content.
        sha256: String,
        /// The checksum that the device must show.
        checksum: Checksum,
        /// The type of the records. Only a data group file has one.
        record_type: Option<RecordType>,
    },
    /// The device removes a file that nothing uses.
    Remove {
        /// The object.
        object: FileObject,
        /// The checksum of the file to remove.
        checksum: Checksum,
    },
}

/// The device's record of one file object. A field that was absent or
/// unrecognised has no value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "presence", rename_all = "snake_case", deny_unknown_fields)]
pub enum Observed {
    /// The device reported that the object does not exist.
    Absent,
    /// The object exists.
    Present {
        /// The checksum.
        checksum: Option<Checksum>,
        /// The type of the records of a data group file.
        record_type: Option<RecordType>,
        /// Whether an application service owns the object.
        owned: Option<bool>,
    },
}

fn hexadecimal(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

impl FileStep {
    /// The object that the step adds or removes.
    #[must_use]
    pub const fn object(&self) -> &FileObject {
        match self {
            Self::Install { object, .. } | Self::Remove { object, .. } => object,
        }
    }

    const fn checksum(&self) -> &Checksum {
        match self {
            Self::Install { checksum, .. } | Self::Remove { checksum, .. } => checksum,
        }
    }
}

impl DeviceStep for FileStep {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        self.object().key()
    }

    fn validate(&self) -> Result<(), Problem> {
        let invalid = |message| Err(Problem::new(Class::Invalid, "bigip.preview.path", message));
        let (object, checksum) = (self.object(), self.checksum());
        if !full_path(&object.name) {
            return invalid("a file object needs a full path of letters, digits, _, . and -");
        }
        if !hexadecimal(&checksum.sha1, 40) || !(1..=LIMIT).contains(&checksum.size) {
            return invalid("a file object needs a lowercase SHA-1 and a size of 1 byte to 32 MiB");
        }
        if let Self::Install {
            sha256,
            record_type,
            ..
        } = self
        {
            if !hexadecimal(sha256, 64) {
                return invalid("a file object needs a lowercase SHA-256");
            }
            if record_type.is_some() != (object.kind == FileKind::DataGroup) {
                return invalid("a data group file, and no other file, needs a type of record");
            }
        }
        Ok(())
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        let name = &self.object().name;
        let refuse = |class, code, message: String| Err(Problem::new(class, code, message));
        match (self, state) {
            (Self::Install { .. }, Observed::Absent) => Ok(Review::Change(format!(
                "installing {name} adds a file that nothing uses until a reference names it; \
                 the file stays if a later change fails"
            ))),
            (Self::Remove { .. }, Observed::Absent) => Ok(Review::Satisfied),
            (_, Observed::Present { checksum: None, .. }) => Err(incomplete(format!(
                "the device did not report a usable checksum of {name}"
            ))),
            (
                Self::Install {
                    checksum,
                    record_type,
                    ..
                },
                Observed::Present {
                    checksum: Some(now),
                    record_type: now_type,
                    ..
                },
            ) => {
                if checksum == now && record_type == now_type {
                    Ok(Review::Satisfied)
                } else {
                    refuse(
                        Class::Conflict,
                        "bigip.preview.exists",
                        format!("{name} exists with other content; give the new file a new name"),
                    )
                }
            }
            (
                Self::Remove { checksum, .. },
                Observed::Present {
                    checksum: Some(now),
                    owned,
                    ..
                },
            ) => {
                if checksum != now {
                    return refuse(
                        Class::Stale,
                        "bigip.preview.changed",
                        format!("{name} is not the file that was reviewed"),
                    );
                }
                match owned {
                    Some(false) => {}
                    Some(true) => {
                        return refuse(
                            Class::Conflict,
                            "bigip.ownership.other",
                            format!("{name} belongs to an application service"),
                        );
                    }
                    None => {
                        return Err(incomplete(
                            "the device did not report the owner of the object",
                        ));
                    }
                }
                Ok(Review::Change(format!(
                    "removing {name} deletes its content from the device, which keeps no copy"
                )))
            }
        }
    }
}

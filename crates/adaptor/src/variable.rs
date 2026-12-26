// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The value of a database variable, `sys/db`, in its own type. The
//! observation keeps the text of the device, and the range of the device gives
//! the type of that text.

use bigip_call::Problem;
use bigip_object::{Observation, Value, ValueRange, VariableValue};
use bigip_planner::variables::{DEFAULT, RANGE, VALUE};

use crate::field;

/// What only the file of the defaults says about a variable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Description {
    /// The text of F5 about the variable.
    pub text: Option<String>,
    /// Where the value applies, such as `common` or `local`. `ConfigSync` sends
    /// only a variable of `common`.
    pub realm: Option<String>,
}

/// The value in its type. A text that the range does not permit is
/// [`VariableValue::Outside`].
///
/// # Errors
/// The errors of [`field::value`] for the value or its range. An SCF gives no
/// range, and no source gives the value of a secret.
pub fn value(variable: &Observation) -> Result<VariableValue, Problem> {
    typed(variable, VALUE)
}

/// The default of the device in its type.
///
/// # Errors
/// As for [`value`].
pub fn default_value(variable: &Observation) -> Result<VariableValue, Problem> {
    typed(variable, DEFAULT)
}

/// The values that the device permits.
///
/// # Errors
/// The errors of [`field::value`] for the range.
pub fn range(variable: &Observation) -> Result<ValueRange, Problem> {
    let range = field::value(variable, RANGE)?.map(ToString::to_string);
    Ok(ValueRange::read(range.as_deref().unwrap_or_default()))
}

fn typed(variable: &Observation, name: &str) -> Result<VariableValue, Problem> {
    let Some(value) = field::value(variable, name)?.map(Value::to_string) else {
        return Ok(VariableValue::Unset);
    };
    Ok(range(variable)?.value(&value))
}

/// The state of one fact of a definition file. An absent fact is not a default.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MetadataField<T> {
    /// The file gives a recognised fact.
    Known(T),
    /// The file does not give the fact.
    Missing,
    /// The parser cannot interpret the fact.
    Unsupported,
    /// The file gives an invalid or conflicting fact.
    Invalid,
    /// The fact is withheld from this unverified metadata report.
    Protected,
}

/// The type as the definition file spells it, before projection to a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DefinitionType {
    /// `enum`.
    Enum,
    /// `integer`.
    Integer,
    /// `Integer`, distinct spelling in the file.
    CapitalInteger,
    /// `unsigned_integer`.
    UnsignedInteger,
    /// `string`.
    String,
    /// `ipaddress`.
    IpAddress,
    /// `ipaddress_mgmt`.
    ManagementAddress,
    /// `port_list`.
    PortList,
}

/// Constraints supplied by the file. Keep each bound independently; an absent
/// minimum in a max-only rule is not an explicit minimum.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DefinitionRange {
    /// Words in the order and case of the file.
    Words(Vec<Box<str>>),
    /// A signed or unsigned integer with the bounds actually supplied.
    Integer {
        /// Whether a negative value is possible.
        signed: bool,
        /// Minimum supplied by the file.
        min: Option<i128>,
        /// Maximum supplied by the file.
        max: Option<i128>,
    },
    /// Text with independent length bounds.
    Text {
        /// Minimum length supplied by the file.
        min: Option<u64>,
        /// Maximum length supplied by the file.
        max: Option<u64>,
    },
    /// An address.
    Address {
        /// Whether this is a management address.
        management: bool,
    },
    /// A list of ports; the definition does not prove its grammar.
    Ports,
}

impl DefinitionRange {
    /// The existing value model, for decoding a default only. The natural
    /// integer bounds are not new facts supplied by the file.
    pub(crate) fn value_range(&self) -> ValueRange {
        match self {
            Self::Words(words) => ValueRange::Words(words.clone()),
            Self::Integer { signed, min, max } => {
                let low = if *signed { i128::from(i64::MIN) } else { 0 };
                let high = if *signed {
                    i128::from(i64::MAX)
                } else {
                    i128::from(u64::MAX)
                };
                ValueRange::Integer {
                    signed: *signed,
                    limits: Some((min.unwrap_or(low), max.unwrap_or(high))),
                }
            }
            Self::Text { min, max } => ValueRange::Text {
                min: *min,
                max: *max,
            },
            Self::Address { management } => ValueRange::Address {
                management: *management,
            },
            Self::Ports => ValueRange::Ports,
        }
    }
}

/// What an unverified file says about its `value` field. The report never
/// returns saved value text, and does not establish a running value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileValue {
    /// The file omitted the field; the running value is unknown.
    Omitted,
    /// The file gave an empty field.
    Empty,
    /// The file gave the explicit unset marker.
    Unset,
    /// The file supplied a field; the text is not retained.
    Present,
    /// The supplied field is protected.
    Protected,
    /// The file gave conflicting fields.
    Invalid,
}

/// One unambiguous definition supplied as bytes, not as a live observation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct VariableDefinition {
    /// Bare lower-case SDK key.
    pub key: String,
    /// Exact section heading, without its brackets.
    pub file_name: String,
    /// Type of this definition.
    pub kind: MetadataField<DefinitionType>,
    /// Permitted values, as supplied by the file.
    pub range: MetadataField<DefinitionRange>,
    /// The typed default, or its explicit field state.
    pub default: MetadataField<VariableValue>,
    /// Presence of the file's value, not knowledge of a live value.
    pub file_value: FileValue,
    /// Whether the file declares eligibility for an SCF.
    pub scf_config: MetadataField<bool>,
    /// Recognised realm; an unknown realm is not `common`.
    pub realm: MetadataField<DefinitionRealm>,
    /// Whether a comment was supplied. Arbitrary comment text is withheld.
    pub description: MetadataField<()>,
}

impl VariableDefinition {
    /// A file heading does not prove a native route name for any carrier.
    #[must_use]
    pub const fn native_name(&self) -> Option<&str> {
        None
    }
}

/// The realms seen in the reviewed inventory. This enum does not qualify
/// `ConfigSync` or prove what an unverified file will do on a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DefinitionRealm {
    /// `common`.
    Common,
    /// `local`.
    Local,
    /// `private_internal`.
    PrivateInternal,
    /// `private_local`.
    PrivateLocal,
}

/// A safe parser diagnostic. It contains no line text or field value.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DefinitionIssue {
    /// One-based line number, or zero for a file-level problem.
    pub line: usize,
    /// Class of the issue.
    pub kind: DefinitionIssueKind,
}

/// The parser rejected or could not interpret some of the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DefinitionIssueKind {
    /// File, line, field or entry limit exceeded.
    Limit,
    /// The bytes are not valid UTF-8.
    Encoding,
    /// Invalid heading or setting syntax.
    Syntax,
    /// Duplicate heading or case collision.
    DuplicateName,
    /// Duplicate setting in an entry.
    DuplicateField,
    /// Attribute or type outside the reviewed parser.
    Unsupported,
    /// Invalid constraint, default or other recognised field.
    InvalidField,
}

/// An offline definition report. Acquisition, authority, version and platform
/// have not been proved. A report cannot qualify a read route or a write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct VariableDefinitions {
    /// Only unique, syntactically valid canonical keys.
    pub entries: std::collections::BTreeMap<String, VariableDefinition>,
    /// Keys that cannot be looked up because multiple headings fold to them.
    pub ambiguous: std::collections::BTreeSet<String>,
    /// Diagnostics without raw source material.
    pub issues: Vec<DefinitionIssue>,
}

impl VariableDefinitions {
    /// The format of this report, independent of the BIG-IP version.
    pub const FORMAT_REVISION: u32 = 1;

    /// A report made from supplied bytes has no proved acquisition identity.
    #[must_use]
    pub const fn provenance_verified(&self) -> bool {
        false
    }
}

/// Inspect supplied definition bytes without contacting an appliance. This
/// opt-in metadata read leaves the existing device and archive views alone.
/// The result has no running value, native route name or verified acquisition
/// identity. It cannot admit a write, even if every definition parses.
#[must_use]
pub fn definitions(bytes: &[u8]) -> VariableDefinitions {
    crate::codec::variables::definitions(bytes)
}

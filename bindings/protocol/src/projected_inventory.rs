// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Transfer bounded REST observations to an offline SDK consumer.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use bigip_control::{
    Class, DeviceIdentity, FieldState, ObjectId, Observation, Problem, Provenance, UnreadReason,
    Value, managed::ProjectedInventory,
};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::observation::observation_out;

/// Encodes the discovery evidence returned by a native projected inventory read.
#[must_use]
pub fn document(inventory: &ProjectedInventory) -> Json {
    let millis = inventory
        .read_at
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis());
    json!({
        "authority": inventory.authority,
        "member": inventory.identity.member,
        "version": inventory.identity.version,
        "build": inventory.identity.build,
        "read_at_ms": millis,
        "observations": inventory.observations.iter().map(observation_out).collect::<Vec<_>>(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    authority: String,
    member: String,
    version: String,
    build: String,
    read_at_ms: u64,
    observations: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    key: RowKey,
    source: String,
    presence: String,
    revision: Option<String>,
    // This is a derived display value. Imported observations use the marker itself.
    #[serde(rename = "classification")]
    _classification: Option<serde::de::IgnoredAny>,
    fields: BTreeMap<Box<str>, Slot>,
    parts: Vec<Json>,
    // A document from before the nested blocks does not have this member.
    #[serde(default)]
    blocks: Vec<Json>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowKey {
    kind: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "lowercase", deny_unknown_fields)]
enum Slot {
    Known { value: Atom },
    Null,
    Unset,
    Unread,
    Opaque { raw: Box<str> },
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "lowercase",
    deny_unknown_fields
)]
pub(crate) enum Atom {
    Text(Box<str>),
    Integer(String),
    Flag(bool),
    Address(String),
    Endpoint(String),
    List(Vec<Self>),
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.inventory.document", message)
}

/// Decodes a document emitted by the host SDK. This validates its format and
/// does not authenticate its sender. Imported rows cannot prove scope coverage.
/// # Errors
/// Malformed metadata, row identity, field state or typed value.
pub fn read_document(text: &str) -> Result<ProjectedInventory, Problem> {
    let capture: Capture = serde_json::from_str(text)
        .map_err(|error| invalid(format!("inventory document: {error}")))?;
    let usable = |value: &str| !value.trim().is_empty() && !value.chars().any(char::is_control);
    if ![
        &capture.authority,
        &capture.member,
        &capture.version,
        &capture.build,
    ]
    .into_iter()
    .all(|value| usable(value))
    {
        return Err(invalid(
            "inventory document needs an authority, member, version and build",
        ));
    }
    let read_at = SystemTime::UNIX_EPOCH
        .checked_add(Duration::from_millis(capture.read_at_ms))
        .ok_or_else(|| invalid("inventory capture time is outside the platform range"))?;
    let observations = capture
        .observations
        .into_iter()
        .map(|row| row.observation(&capture.authority))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ProjectedInventory {
        identity: DeviceIdentity {
            member: capture.member,
            version: capture.version,
            build: capture.build,
        },
        authority: capture.authority,
        read_at,
        observations,
    })
}

impl Row {
    fn observation(self, authority: &str) -> Result<Observation, Problem> {
        let id = ObjectId::new(authority, &self.key.kind, &self.key.name);
        if self.source != "rest"
            || self.presence != "present"
            || !self.parts.is_empty()
            || !self.blocks.is_empty()
            || !id.is_qualified()
            || id.name().chars().any(char::is_control)
            || id.kind().path() != self.key.kind
            || id.kind().as_str().is_empty()
            || id.kind().as_str().contains('*')
        {
            return Err(invalid(
                "a projected inventory row needs a named, present REST object without parts or blocks",
            ));
        }
        let revision = self
            .revision
            .map(|text| {
                text.parse()
                    .map_err(|_| invalid("invalid inventory object generation"))
            })
            .transpose()?;
        let mut row = Observation::present(
            authority,
            id.object,
            Provenance {
                source: "rest".into(),
                revision,
                complete: false,
            },
        );
        row.fields = self
            .fields
            .into_iter()
            .map(|(name, slot)| {
                if name.trim().is_empty() || name.chars().any(char::is_control) {
                    return Err(invalid("invalid inventory field name"));
                }
                Ok((name, slot.state()?))
            })
            .collect::<Result<_, _>>()?;
        Ok(row)
    }
}

impl Slot {
    fn state(self) -> Result<FieldState, Problem> {
        Ok(match self {
            Self::Known { value } => FieldState::explicit(value.value()?),
            Self::Null => FieldState::ExplicitNull,
            Self::Unset => FieldState::Unset,
            Self::Unread => FieldState::Unread(UnreadReason::Unsupported),
            Self::Opaque { raw } => FieldState::Opaque(raw),
        })
    }
}

impl Atom {
    pub(crate) fn value(self) -> Result<Value, Problem> {
        Ok(match self {
            Self::Text(text) => Value::Text(text),
            Self::Integer(text) => Value::Integer(
                text.parse()
                    .map_err(|_| invalid("invalid inventory integer"))?,
            ),
            Self::Flag(flag) => Value::Flag(flag),
            Self::Address(text) => Value::Address(
                text.parse()
                    .map_err(|_| invalid("invalid inventory address"))?,
            ),
            Self::Endpoint(text) => Value::Endpoint(
                text.parse()
                    .map_err(|_| invalid("invalid inventory endpoint"))?,
            ),
            Self::List(items) => Value::List(
                items
                    .into_iter()
                    .map(Self::value)
                    .collect::<Result<_, _>>()?,
            ),
        })
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CString, c_char},
    path::Path,
};

use bigip_archive_input::{PassphraseOptions, resolve_passphrase};
use bigip_conf_tree::value::ObjectPath;
use bigip_control::{
    driver::archive::{Format, Open},
    estate::lifecycle::Observation,
    transport::file::File,
};
use bigip_control_protocol::adaptor::session::Session;
use serde_json::Value;

use crate::{
    ffi::{Out, OwnedText, Result, array, borrowed, reply, string, write_view},
    object::object_id,
};

pub struct Archive(Session);

impl Archive {
    pub fn reader(&self) -> &Session {
        &self.0
    }
}

pub enum ArchiveRead {
    Present(ArchiveValue, CString),
    Unknown,
    Absent,
    VersionedAbsent(CString),
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum ReadState {
    Invalid = 0,
    Unknown,
    Present,
    Absent,
    VersionedAbsent,
}

pub enum ArchiveValue {
    Null,
    Text(CString),
    Unsigned(u64),
    List(Vec<Self>),
    Object(Vec<(CString, Self)>),
}

#[repr(u32)]
pub enum ValueKind {
    Invalid = 0,
    Null,
    Text,
    Unsigned,
    List,
    Object,
}

impl TryFrom<Value> for ArchiveValue {
    type Error = Box<dyn std::error::Error>;

    fn try_from(value: Value) -> Result<Self> {
        Ok(match value {
            Value::Null => Self::Null,
            Value::String(value) => Self::Text(CString::new(value)?),
            Value::Number(value) => {
                Self::Unsigned(value.as_u64().ok_or("expected an unsigned managed value")?)
            }
            Value::Array(values) => Self::List(
                values
                    .into_iter()
                    .map(Self::try_from)
                    .collect::<Result<_>>()?,
            ),
            Value::Object(entries) => {
                let mut fields = entries
                    .into_iter()
                    .map(|(key, value)| Ok((CString::new(key)?, Self::try_from(value)?)))
                    .collect::<Result<Vec<_>>>()?;
                fields.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
                Self::Object(fields)
            }
            Value::Bool(_) => return Err("unsupported managed value".into()),
        })
    }
}

/// # Safety
/// Each non-null string must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_open(
    path: *const c_char,
    format: u32,
    passphrase: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<Archive>> {
    reply(error, "archive reader failed", || {
        let format = match format {
            1 => Format::Scf,
            2 => Format::Ucs,
            3 => Format::Qkview,
            _ => return Err("unknown archive format".into()),
        };
        // SAFETY: the caller passes null or a readable C string.
        let text = |input| unsafe { string(input) };
        let path = Path::new(text(path)?);
        let passphrase = (!passphrase.is_null())
            .then(|| text(passphrase).map(str::to_owned))
            .transpose()?;
        if !std::fs::metadata(path)?.is_file() {
            return Err("expected a regular configuration snapshot file".into());
        }
        let options = PassphraseOptions {
            explicit: passphrase,
            allow_prompt: false,
            ..PassphraseOptions::default()
        };
        let give = || resolve_passphrase(&options);
        let reader = Session::open_archive(
            &File::new(path),
            Open {
                format: Some(format),
                passphrase: Some(&give),
            },
        )?;
        Ok(Archive(reader))
    })
}

/// Releases an archive. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_free(_: Option<Box<Archive>>) {}

/// # Safety
/// A non-null kind and name must be readable C strings. Non-null fields must contain
/// `field_count` pointers, each null or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_read_object(
    archive: Option<&Archive>,
    kind: *const c_char,
    name: *const c_char,
    fields: *const *const c_char,
    field_count: usize,
    error: Out<'_, OwnedText>,
) -> Option<Box<ArchiveRead>> {
    reply(error, "archive observation failed", || {
        let archive = archive.ok_or("missing archive")?;
        // SAFETY: the caller passes null or a readable C string.
        let path = ObjectPath::parse(unsafe { string(name) }?)?;
        // SAFETY: the caller passes null or a readable C string.
        let kind = unsafe { string(kind) }?;
        let id = object_id(&path, kind, "snapshot")?;
        // SAFETY: the caller passes null or `field_count` strings.
        let projection = unsafe { read_fields(fields, field_count) }?;
        archive.0.observe(None, &id, &projection)?.try_into()
    })
}

/// # Safety
/// Non-null fields must contain `count` pointers, each null or a readable C
/// string.
pub unsafe fn read_fields(fields: *const *const c_char, count: usize) -> Result<Value> {
    const PROBLEM: &str = "expected a nonempty field array";
    // SAFETY: the caller has the same obligation.
    let fields = unsafe { array(fields, count, PROBLEM) }?;
    if fields.is_empty() {
        return Err(PROBLEM.into());
    }
    // SAFETY: each pointer in the array is null or a readable C string.
    let text = |field| unsafe { string(field) };
    fields
        .iter()
        .map(|&field| Ok((text(field)?.to_owned(), Value::Null)))
        .collect::<Result<_>>()
        .map(Value::Object)
}

impl TryFrom<Observation> for ArchiveRead {
    type Error = Box<dyn std::error::Error>;

    fn try_from(observation: Observation) -> Result<Self> {
        Ok(match observation {
            Observation::Present {
                value, revision, ..
            } => Self::Present(value.try_into()?, CString::new(revision)?),
            Observation::Unknown => Self::Unknown,
            Observation::Absent => Self::Absent,
            Observation::VersionedAbsent { revision } => {
                Self::VersionedAbsent(CString::new(revision)?)
            }
        })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_read_state(read: Option<&ArchiveRead>) -> ReadState {
    match read {
        None => ReadState::Invalid,
        Some(ArchiveRead::Unknown) => ReadState::Unknown,
        Some(ArchiveRead::Present(..)) => ReadState::Present,
        Some(ArchiveRead::Absent) => ReadState::Absent,
        Some(ArchiveRead::VersionedAbsent(_)) => ReadState::VersionedAbsent,
    }
}

/// Releases an observation. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_read_free(_: Option<Box<ArchiveRead>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_read_value(read: Option<&ArchiveRead>) -> Option<&ArchiveValue> {
    match read? {
        ArchiveRead::Present(value, _) => Some(value),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_read_revision(read: Option<&ArchiveRead>) -> *const c_char {
    borrowed(match read {
        Some(ArchiveRead::Present(_, revision) | ArchiveRead::VersionedAbsent(revision)) => {
            Some(revision)
        }
        _ => None,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_value_kind(value: Option<&ArchiveValue>) -> ValueKind {
    match value {
        None => ValueKind::Invalid,
        Some(ArchiveValue::Null) => ValueKind::Null,
        Some(ArchiveValue::Text(_)) => ValueKind::Text,
        Some(ArchiveValue::Unsigned(_)) => ValueKind::Unsigned,
        Some(ArchiveValue::List(_)) => ValueKind::List,
        Some(ArchiveValue::Object(_)) => ValueKind::Object,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_value_text(value: Option<&ArchiveValue>) -> *const c_char {
    borrowed(match value {
        Some(ArchiveValue::Text(value)) => Some(value),
        _ => None,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_value_unsigned(
    value: Option<&ArchiveValue>,
    output: Out<'_, u64>,
) -> bool {
    let number = match value {
        Some(ArchiveValue::Unsigned(value)) => Some(*value),
        _ => None,
    };
    write_view(output, number)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_value_size(value: Option<&ArchiveValue>) -> usize {
    match value {
        Some(ArchiveValue::List(values)) => values.len(),
        Some(ArchiveValue::Object(fields)) => fields.len(),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_value_at(
    value: Option<&ArchiveValue>,
    index: usize,
) -> Option<&ArchiveValue> {
    match value? {
        ArchiveValue::List(values) => values.get(index),
        _ => None,
    }
}

/// # Safety
/// A non-null key must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_value_field(
    value: Option<&ArchiveValue>,
    key: *const c_char,
) -> Option<&ArchiveValue> {
    let ArchiveValue::Object(fields) = value? else {
        return None;
    };
    // SAFETY: the caller passes null or a readable C string.
    let key = unsafe { string(key) }.ok()?;
    let index = fields
        .binary_search_by(|(name, _)| name.as_bytes().cmp(key.as_bytes()))
        .ok()?;
    Some(&fields[index].1)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_archive_value_field_name(
    value: Option<&ArchiveValue>,
    index: usize,
) -> *const c_char {
    borrowed(match value {
        Some(ArchiveValue::Object(fields)) => fields.get(index).map(|(name, _)| name),
        _ => None,
    })
}

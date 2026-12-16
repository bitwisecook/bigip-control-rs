// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CStr, CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr, slice,
};

use bigip_archive_input::PassphraseOptions;
use bigip_conf_tree::value::ObjectPath;
use bigip_control::{
    archive::{ArchiveDriver, Format},
    lifecycle::{Kind, ObjectId, Observation},
    managed::ReadDriver,
};
use serde_json::Value;

use super::boxed_reply;

pub struct Archive(ArchiveDriver);

impl Archive {
    pub(super) fn driver(&self) -> &ArchiveDriver {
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

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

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

pub(super) unsafe fn string<'a>(input: *const c_char) -> Result<&'a str> {
    if input.is_null() {
        return Err("missing required string".into());
    }
    Ok(unsafe { CStr::from_ptr(input) }.to_str()?)
}

/// # Safety
/// All non-null strings are readable and NUL-terminated. Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_open(
    path: *const c_char,
    format: u32,
    passphrase: *const c_char,
    error: *mut *mut c_char,
) -> *mut Archive {
    let result = catch_unwind(|| {
        let format = match format {
            1 => Format::Scf,
            2 => Format::Ucs,
            3 => Format::Qkview,
            _ => return Err("unknown archive format".into()),
        };
        let path = std::path::Path::new(unsafe { string(path) }?);
        let passphrase = if passphrase.is_null() {
            None
        } else {
            Some(unsafe { string(passphrase) }?.to_owned())
        };
        let options = PassphraseOptions {
            explicit: passphrase,
            allow_prompt: false,
            ..PassphraseOptions::default()
        };
        Ok(Archive(ArchiveDriver::open(path, format, &options)?))
    });
    unsafe { boxed_reply(result, "archive reader failed", error) }
}

/// # Safety
/// Archive is null or an owned handle returned by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_free(archive: *const Archive) {
    if !archive.is_null() {
        drop(unsafe { Box::from_raw(archive.cast_mut()) });
    }
}

/// # Safety
/// Archive is null or live. Non-null strings are NUL-terminated. Non-null error is writable.
/// A nonempty fields array contains `field_count` readable string pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_read_object(
    archive: *const Archive,
    kind: u32,
    name: *const c_char,
    fields: *const *const c_char,
    field_count: usize,
    error: *mut *mut c_char,
) -> *mut ArchiveRead {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let archive = unsafe { archive.as_ref() }.ok_or("missing archive")?;
        let path = ObjectPath::parse(unsafe { string(name) }?)?;
        let id = object_id(&path, kind, "snapshot")?;
        let projection = unsafe { read_fields(fields, field_count) }?;
        ReadDriver::observe(&archive.0, "archive", &id, &projection)?.try_into()
    }));
    unsafe { boxed_reply(result, "archive observation failed", error) }
}

pub(super) fn object_id(path: &ObjectPath, kind: u32, authority: &str) -> Result<ObjectId> {
    let kind = match kind {
        1 => Kind::Virtual,
        2 => Kind::Pool,
        3 => Kind::Monitor,
        4 => Kind::Rule,
        5 => Kind::DnsPool,
        6 => Kind::WideIp,
        _ => return Err("unknown managed object kind".into()),
    };
    Ok(ObjectId {
        authority: authority.into(),
        partition: path.partition().short_name().into(),
        kind,
        name: path.to_string(),
    })
}

pub(super) unsafe fn read_fields(fields: *const *const c_char, count: usize) -> Result<Value> {
    if count == 0 || fields.is_null() || count > isize::MAX as usize / size_of::<*const c_char>() {
        return Err("expected a nonempty field array".into());
    }
    let fields = unsafe { slice::from_raw_parts(fields, count) };
    fields
        .iter()
        .map(|&field| Ok((unsafe { string(field) }?.to_owned(), Value::Null)))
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

/// # Safety
/// Read is null or a live observation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_read_state(read: *const ArchiveRead) -> ReadState {
    match unsafe { read.as_ref() } {
        None => ReadState::Invalid,
        Some(ArchiveRead::Unknown) => ReadState::Unknown,
        Some(ArchiveRead::Present(..)) => ReadState::Present,
        Some(ArchiveRead::Absent) => ReadState::Absent,
        Some(ArchiveRead::VersionedAbsent(_)) => ReadState::VersionedAbsent,
    }
}

/// # Safety
/// Read is null or an owned observation returned by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_read_free(read: *const ArchiveRead) {
    if !read.is_null() {
        drop(unsafe { Box::from_raw(read.cast_mut()) });
    }
}

/// # Safety
/// Read is null or a live observation. The value is borrowed from it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_read_value(read: *const ArchiveRead) -> *const ArchiveValue {
    match unsafe { read.as_ref() } {
        Some(ArchiveRead::Present(value, _)) => ptr::from_ref(value),
        _ => ptr::null(),
    }
}

/// # Safety
/// Read is null or a live observation. The revision is borrowed from it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_read_revision(read: *const ArchiveRead) -> *const c_char {
    match unsafe { read.as_ref() } {
        Some(ArchiveRead::Present(_, revision) | ArchiveRead::VersionedAbsent(revision)) => {
            revision.as_ptr()
        }
        _ => ptr::null(),
    }
}

/// # Safety
/// Value is null or borrowed from a live observation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_value_kind(value: *const ArchiveValue) -> ValueKind {
    match unsafe { value.as_ref() } {
        None => ValueKind::Invalid,
        Some(ArchiveValue::Null) => ValueKind::Null,
        Some(ArchiveValue::Text(_)) => ValueKind::Text,
        Some(ArchiveValue::Unsigned(_)) => ValueKind::Unsigned,
        Some(ArchiveValue::List(_)) => ValueKind::List,
        Some(ArchiveValue::Object(_)) => ValueKind::Object,
    }
}

/// # Safety
/// Value is null or borrowed from a live observation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_value_text(value: *const ArchiveValue) -> *const c_char {
    match unsafe { value.as_ref() } {
        Some(ArchiveValue::Text(value)) => value.as_ptr(),
        _ => ptr::null(),
    }
}

/// # Safety
/// Value is null or borrowed from a live observation. Non-null output is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_value_unsigned(
    value: *const ArchiveValue,
    output: *mut u64,
) -> bool {
    if let (Some(ArchiveValue::Unsigned(value)), Some(output)) =
        (unsafe { value.as_ref() }, unsafe { output.as_mut() })
    {
        *output = *value;
        true
    } else {
        false
    }
}

/// # Safety
/// Value is null or borrowed from a live observation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_value_size(value: *const ArchiveValue) -> usize {
    match unsafe { value.as_ref() } {
        Some(ArchiveValue::List(values)) => values.len(),
        Some(ArchiveValue::Object(fields)) => fields.len(),
        _ => 0,
    }
}

/// # Safety
/// Value is null or borrowed from a live observation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_value_at(
    value: *const ArchiveValue,
    index: usize,
) -> *const ArchiveValue {
    match unsafe { value.as_ref() } {
        Some(ArchiveValue::List(values)) => values.get(index).map_or(ptr::null(), ptr::from_ref),
        _ => ptr::null(),
    }
}

/// # Safety
/// Value is null or borrowed from a live observation. A non-null key is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_value_field(
    value: *const ArchiveValue,
    key: *const c_char,
) -> *const ArchiveValue {
    match (unsafe { value.as_ref() }, unsafe { string(key) }) {
        (Some(ArchiveValue::Object(fields)), Ok(key)) => fields
            .binary_search_by(|(name, _)| name.as_bytes().cmp(key.as_bytes()))
            .map_or(ptr::null(), |index| ptr::from_ref(&fields[index].1)),
        _ => ptr::null(),
    }
}

/// # Safety
/// Value is null or borrowed from a live observation. The field name is borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_value_field_name(
    value: *const ArchiveValue,
    index: usize,
) -> *const c_char {
    match unsafe { value.as_ref() } {
        Some(ArchiveValue::Object(fields)) => fields
            .get(index)
            .map_or(ptr::null(), |(name, _)| name.as_ptr()),
        _ => ptr::null(),
    }
}

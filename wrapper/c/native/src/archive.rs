// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CStr, CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr, slice,
};

use serde_json::Value;
use tcl_bigip::value::ObjectPath;
use tcl_bigip_io::PassphraseOptions;
use tcl_bigip_rest::{
    archive::{ArchiveDriver, Format},
    lifecycle::{Kind, ObjectId, Observation},
    managed::ReadDriver,
};

use super::boxed_reply;

pub struct Archive(ArchiveDriver);

pub struct ArchiveRead(Option<(ArchiveValue, CString)>);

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

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

impl TryFrom<Value> for ArchiveValue {
    type Error = Box<dyn std::error::Error>;

    fn try_from(value: Value) -> Result<Self> {
        Ok(match value {
            Value::Null => Self::Null,
            Value::String(value) => Self::Text(CString::new(value)?),
            Value::Number(value) => {
                Self::Unsigned(value.as_u64().ok_or("expected an unsigned archive value")?)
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
            Value::Bool(_) => return Err("unsupported archive value".into()),
        })
    }
}

unsafe fn string<'a>(input: *const c_char) -> Result<&'a str> {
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
        let kind = match kind {
            1 => Kind::Virtual,
            2 => Kind::Pool,
            3 => Kind::Monitor,
            4 => Kind::Rule,
            5 => Kind::DnsPool,
            6 => Kind::WideIp,
            _ => return Err("unknown archive object kind".into()),
        };
        let name = unsafe { string(name) }?;
        let path = ObjectPath::parse(name)?;
        let id = ObjectId {
            authority: "snapshot".into(),
            partition: path.partition().short_name().to_owned(),
            kind,
            name: path.to_string(),
        };
        if field_count == 0
            || fields.is_null()
            || field_count > isize::MAX as usize / size_of::<*const c_char>()
        {
            return Err("expected a nonempty field array".into());
        }
        let fields = unsafe { slice::from_raw_parts(fields, field_count) };
        let fields = fields
            .iter()
            .map(|&field| Ok((unsafe { string(field) }?.to_owned(), Value::Null)))
            .collect::<Result<_>>()?;
        let observation = ReadDriver::observe(&archive.0, "archive", &id, &Value::Object(fields))?;
        let value = match observation {
            Observation::Present {
                value, revision, ..
            } => Some((value.try_into()?, CString::new(revision)?)),
            Observation::Unknown => None,
            _ => return Err("unexpected archive observation state".into()),
        };
        Ok(ArchiveRead(value))
    }));
    unsafe { boxed_reply(result, "archive observation failed", error) }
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
    unsafe { read.as_ref() }
        .and_then(|read| read.0.as_ref())
        .map_or(ptr::null(), |(value, _)| ptr::from_ref(value))
}

/// # Safety
/// Read is null or a live observation. The revision is borrowed from it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_archive_read_revision(read: *const ArchiveRead) -> *const c_char {
    unsafe { read.as_ref() }
        .and_then(|read| read.0.as_ref())
        .map_or(ptr::null(), |(_, revision)| revision.as_ptr())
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

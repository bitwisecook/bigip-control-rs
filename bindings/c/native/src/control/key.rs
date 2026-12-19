// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The key of an object.

use std::ffi::{CString, c_char};

use bigip_control::ObjectRef;

use crate::ffi::Out;

use super::device::DeviceHandle;
use super::error::{ErrorOut, Outcome, borrowed, invalid, status, text};
use super::value::text_in;
/// The key of an object: its catalogue kind and its full name.
pub struct KeyHandle {
    pub(super) key: ObjectRef,
    kind: CString,
    name: CString,
}

impl KeyHandle {
    pub(super) fn new(key: ObjectRef) -> Self {
        Self {
            kind: text(&key.kind.path()),
            name: text(key.name.as_deref().unwrap_or_default()),
            key,
        }
    }
}

/// The key of an object of a catalogue kind, such as `ltm/pool`. No I/O.
///
/// # Safety
/// The kind and the path are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_key(
    device: Option<&DeviceHandle>,
    kind: *const c_char,
    path: *const c_char,
    out: Out<'_, Option<Box<KeyHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable strings.
        let (kind, path) = unsafe { (text_in(kind, "kind")?, text_in(path, "path")?) };
        Ok(KeyHandle::new(device.device.key(kind, path)?))
    })
}

/// The catalogue kind of a key.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_key_kind(key: Option<&KeyHandle>) -> *const c_char {
    borrowed(key.map(|k| &k.kind))
}

/// The full name of a key.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_key_name(key: Option<&KeyHandle>) -> *const c_char {
    borrowed(key.map(|k| &k.name))
}

/// Frees a key. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_key_free(_: Option<Box<KeyHandle>>) {}

pub(super) fn key_of(key: Option<&KeyHandle>) -> Outcome<&ObjectRef> {
    key.map(|k| &k.key).ok_or_else(|| invalid("missing key"))
}

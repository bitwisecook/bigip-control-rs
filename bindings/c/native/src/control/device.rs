// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The device of an authority, and its loads.

use std::ffi::{CString, c_char};

use bigip_control::blocking::{self};
use bigip_control::{Kind, Read};

use crate::ffi::{Out, array};

use super::call::{CallHandle, wait};
use super::error::{ErrorOut, Outcome, borrowed, invalid, status};
use super::key::KeyHandle;
use super::value::{text_in, texts_in};
use super::view::ViewHandle;
/// A device of the adaptor.
pub struct DeviceHandle {
    pub(super) device: blocking::Device,
    pub(super) authority: CString,
}

/// Frees a device. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_free(_: Option<Box<DeviceHandle>>) {}

/// The authority of a device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_authority(device: Option<&DeviceHandle>) -> *const c_char {
    borrowed(device.map(|d| &d.authority))
}

/// What a load reads, and the limit of its wait.
#[repr(C)]
pub struct LoadOptions {
    kind: *const c_char,
    keys: *const Option<&'static KeyHandle>,
    key_count: usize,
    follow: *const *const c_char,
    follow_count: usize,
    whole: bool,
    call: Option<&'static CallHandle>,
}

/// Loads objects into an immutable view: every object of `kind`, or the
/// `keys`, and every object that a `follow` path reaches.
///
/// # Safety
/// The options and each text, key and array that they point at are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_load(
    device: Option<&DeviceHandle>,
    options: Option<&LoadOptions>,
    out: Out<'_, Option<Box<ViewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let options = options.ok_or_else(|| invalid("missing options"))?;
        // SAFETY: the caller promises readable arrays and texts.
        let (keys, follow) = unsafe {
            (
                array(options.keys, options.key_count, "invalid keys")
                    .map_err(|e| invalid(e.to_string()))?,
                texts_in(options.follow, options.follow_count)?,
            )
        };
        let mut read = Read {
            names: keys
                .iter()
                .map(|k| {
                    k.map(|k| k.key.clone())
                        .ok_or_else(|| invalid("missing key"))
                })
                .collect::<Outcome<_>>()?,
            follow,
            whole: options.whole,
            ..Read::default()
        };
        if !options.kind.is_null() {
            // SAFETY: a non-null kind is readable.
            read.kind = Some(Kind::new(unsafe { text_in(options.kind, "kind") }?));
        } else if read.names.is_empty() {
            return Err(invalid("give a kind or keys"));
        }
        let device = device.device.clone();
        let view = wait(options.call, || None, move |call| device.load(call, read))?;
        Ok(ViewHandle::new(&view))
    })
}

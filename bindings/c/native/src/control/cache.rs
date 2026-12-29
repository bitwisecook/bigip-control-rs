// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The caches of a device, the names of its drivers and the names of its
//! objects.

use std::ffi::c_char;
use std::time::{Duration, UNIX_EPOCH};

use crate::ffi::Out;

use super::call::{CallHandle, wait};
use super::connection::{DriverHandle, change};
use super::device::DeviceHandle;
use super::error::{ErrorOut, done, invalid, status};
use super::key::KeyHandle;
use super::value::text_in;
use super::view::ViewHandle;

/// What a cache holds now.
#[repr(C)]
pub struct CCacheStatus {
    entries: usize,
    bytes: usize,
    hits: u64,
    misses: u64,
    writes: usize,
}

/// Gives a real driver another name, for provenance, errors and the journal.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_set_name(
    driver: Option<&mut DriverHandle>,
    name: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    change(driver, error, |inner| {
        // SAFETY: the caller promises a readable string.
        Ok(inner.named(unsafe { text_in(name, "driver name") }?))
    })
}

/// When the read of the oldest answer in the view started, in milliseconds
/// after the start of 1970 in UTC.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_read_at(view: Option<&ViewHandle>, out: Out<'_, i64>) -> bool {
    let time = view.and_then(|view| view.view.read_at());
    let time = time.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let time = time.and_then(|time| i64::try_from(time.as_millis()).ok());
    crate::ffi::write_view(out, time)
}

/// The keys of the objects of a kind.
pub struct KeysHandle(Vec<KeyHandle>);

/// Reads the key of each object of a kind from the device.
///
/// # Safety
/// The kind is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_names(
    device: Option<&DeviceHandle>,
    kind: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<KeysHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable string.
    unsafe { bigip_device_names_kept(device, kind, 0, call, out, error) }
}

/// As `bigip_device_names`, with answers that are less than `max_age_ms` old.
///
/// # Safety
/// The kind is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_names_kept(
    device: Option<&DeviceHandle>,
    kind: *const c_char,
    max_age_ms: u64,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<KeysHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable string.
    let kind = unsafe { text_in(kind, "kind") };
    status(out, error, || {
        let kind = kind?.to_owned();
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let device = device.device.clone();
        let max_age = Duration::from_millis(max_age_ms);
        let names = wait(
            call,
            || None,
            move |call| device.names_kept(call, &kind, max_age),
        )?;
        Ok(KeysHandle(names.into_iter().map(KeyHandle::new).collect()))
    })
}

/// The number of keys.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_keys_count(keys: Option<&KeysHandle>) -> usize {
    keys.map_or(0, |keys| keys.0.len())
}

/// A key, lent until the keys are freed.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_keys_at(keys: Option<&KeysHandle>, index: usize) -> Option<&KeyHandle> {
    keys?.0.get(index)
}

/// Frees keys. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_keys_free(_: Option<Box<KeysHandle>>) {}

/// The caches in the driver of a device.
pub struct CachesHandle(Vec<CCacheStatus>);

/// What each cache in the driver of the device holds. No I/O to the device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_caches(
    device: Option<&DeviceHandle>,
    out: Out<'_, Option<Box<CachesHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let caches = device.device.caches()?.into_iter();
        Ok(CachesHandle(
            caches
                .map(|cache| CCacheStatus {
                    entries: cache.entries,
                    bytes: cache.bytes,
                    hits: cache.hits,
                    misses: cache.misses,
                    writes: cache.writes,
                })
                .collect(),
        ))
    })
}

/// The number of caches.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_caches_count(caches: Option<&CachesHandle>) -> usize {
    caches.map_or(0, |caches| caches.0.len())
}

/// The status of a cache, lent until the caches are freed.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_caches_at(
    caches: Option<&CachesHandle>,
    index: usize,
) -> Option<&CCacheStatus> {
    caches?.0.get(index)
}

/// Frees the statuses. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_caches_free(_: Option<Box<CachesHandle>>) {}

/// Empties each cache of the device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_clear_caches(
    device: Option<&DeviceHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        device.device.clear_caches()
    })
}

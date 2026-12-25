// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Caches and lists of drivers, and the reads that can use a cache.

use std::ffi::c_char;
use std::time::{Duration, UNIX_EPOCH};

use bigip_control::blocking::{self, CacheOptions};

use crate::ffi::{Out, array};

use super::call::{CallHandle, wait};
use super::connection::{DriverHandle, Raw, change};
use super::device::{DeviceHandle, LoadOptions};
use super::error::{ErrorOut, Outcome, done, invalid, status};
use super::key::KeyHandle;
use super::value::text_in;
use super::view::ViewHandle;

/// `BIGIP_ANY_AGE` in `bigip/cache.h`.
const ANY_AGE: u64 = u64::MAX;

/// How long a cache keeps an answer, and how much memory it can use.
#[repr(C)]
pub struct CCacheOptions {
    max_age_ms: u64,
    max_bytes: usize,
}

/// What a cache holds now.
#[repr(C)]
pub struct CCacheStatus {
    entries: usize,
    bytes: usize,
    hits: u64,
    misses: u64,
    writes: usize,
}

/// The driver in a handle, for a cache or a list.
fn inner(driver: Option<&DriverHandle>) -> Outcome<blocking::Driver> {
    match driver {
        Some(DriverHandle::Adaptor(driver, _)) => Ok(driver.clone()),
        Some(DriverHandle::Tmui(_)) => Err(invalid(
            "a tmui driver goes to a REST or tmsh driver with bigip_driver_set_tmui",
        )),
        None => Err(invalid("missing driver")),
    }
}

/// A driver with a cache in front. The driver stays the caller's.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_cached(
    driver: Option<&DriverHandle>,
    options: Option<&CCacheOptions>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let options = options.ok_or_else(|| invalid("missing cache options"))?;
        let mut kept = CacheOptions::new(Duration::from_millis(options.max_age_ms));
        if options.max_bytes > 0 {
            kept = kept.max_bytes(options.max_bytes);
        }
        Ok(DriverHandle::Adaptor(
            inner(driver)?.cached(kept),
            Raw::Tree,
        ))
    })
}

/// A list of drivers of one device, in order. The drivers stay the caller's.
///
/// # Safety
/// The array has `count` readable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_list(
    drivers: *const Option<&DriverHandle>,
    count: usize,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises a readable array.
        let drivers = unsafe { array(drivers, count, "invalid drivers") }
            .map_err(|error| invalid(error.to_string()))?;
        let drivers = drivers.iter().map(|driver| inner(*driver));
        let drivers = drivers.collect::<Outcome<Vec<_>>>()?;
        Ok(DriverHandle::Adaptor(
            blocking::Driver::list(drivers),
            Raw::Tree,
        ))
    })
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

/// As `bigip_device_load`, with answers that are less than `max_age_ms` old.
///
/// # Safety
/// The options and each text, key and array that they point at are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_load_kept(
    device: Option<&DeviceHandle>,
    options: Option<&LoadOptions>,
    max_age_ms: u64,
    out: Out<'_, Option<Box<ViewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let options = options.ok_or_else(|| invalid("missing options"))?;
        // SAFETY: the caller promises readable options.
        let read = unsafe { options.read() }?;
        let device = device.device.clone();
        let age = match max_age_ms {
            ANY_AGE => Duration::MAX,
            age => Duration::from_millis(age),
        };
        let view = wait(
            options.call,
            || None,
            move |call| device.load_kept(call, read, age),
        )?;
        Ok(ViewHandle::new(&view))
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

/// The key of each object of a kind, without its settings.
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
    let kind = unsafe { text_in(kind, "kind") };
    status(out, error, || {
        let kind = kind?.to_owned();
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let device = device.device.clone();
        let names = wait(call, || None, move |call| device.names(call, &kind))?;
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

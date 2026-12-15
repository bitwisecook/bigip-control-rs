// SPDX-License-Identifier: MIT

use std::{
    ffi::c_char,
    panic::{AssertUnwindSafe, catch_unwind},
    slice, str,
};

use tcl_bigip_rest::{
    api::{Class, DeviceIdentity},
    appliance::Error,
    managed::ReadError,
    profile::{Counter, RuleTiming, TimingSample, parse_rule_timing},
};

use crate::{Bytes, archive::string, boxed_reply, session::Session};

#[repr(C)]
pub struct OptionalCounter {
    value: u64,
    present: bool,
}

impl From<Option<Counter>> for OptionalCounter {
    fn from(counter: Option<Counter>) -> Self {
        Self {
            value: counter.map_or(0, |value| value.0),
            present: counter.is_some(),
        }
    }
}

#[repr(C)]
pub struct TimingEvent {
    event: Bytes,
    priority: OptionalCounter,
    executions: OptionalCounter,
    failures: OptionalCounter,
    aborts: OptionalCounter,
    min_cycles: OptionalCounter,
    avg_cycles: OptionalCounter,
    max_cycles: OptionalCounter,
}

#[repr(u32)]
pub enum ReadStatus {
    Ok = 0,
    DriverError,
    Denied,
    Unauthenticated,
    WrongDevice,
}

#[repr(C)]
pub struct ReadDevice {
    member: Bytes,
    version: Bytes,
    build: Bytes,
}

impl From<&DeviceIdentity> for ReadDevice {
    fn from(device: &DeviceIdentity) -> Self {
        Self {
            member: device.member.as_bytes().into(),
            version: device.version.as_bytes().into(),
            build: device.build.as_bytes().into(),
        }
    }
}

/// # Safety
/// Session is null or live, rule is a readable C string, and non-null
/// status and error outputs are writable and cannot alias the inputs or each other.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_sample_rule_timing(
    session: *const Session,
    rule: *const c_char,
    status: *mut ReadStatus,
    error: *mut *mut c_char,
) -> *mut TimingSample {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { session.as_ref() }
            .ok_or_else(|| ReadError::Driver("missing read session".into()))?;
        let rule = unsafe { string(rule) }.map_err(|error| ReadError::Driver(error.to_string()))?;
        session.reader.profile_timing(rule)
    }));
    unsafe { read_reply(result, "rule timing read failed", status, error) }
}

pub(super) unsafe fn read_reply<T>(
    result: std::thread::Result<Result<T, ReadError>>,
    panic_message: &str,
    status: *mut ReadStatus,
    error: *mut *mut c_char,
) -> *mut T {
    if !status.is_null() {
        let code = match &result {
            Ok(Ok(_)) => ReadStatus::Ok,
            Ok(Err(ReadError::Rest(Error::WrongDevice(_)))) => ReadStatus::WrongDevice,
            Ok(Err(error)) => match error.class() {
                Some(Class::Denied) => ReadStatus::Denied,
                Some(Class::Unauthenticated) => ReadStatus::Unauthenticated,
                _ => ReadStatus::DriverError,
            },
            Err(_) => ReadStatus::DriverError,
        };
        unsafe { status.write(code) };
    }
    unsafe {
        boxed_reply(
            result.map(|sample| sample.map_err(Into::into)),
            panic_message,
            error,
        )
    }
}

/// # Safety
/// A non-null sample pointer must be a live result from a timing read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_timing_sample_free(sample: *const TimingSample) {
    if !sample.is_null() {
        drop(unsafe { Box::from_raw(sample.cast_mut()) });
    }
}

/// # Safety
/// A non-null sample pointer must be a live result from a timing read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_timing_sample_rule(
    sample: *const TimingSample,
) -> *const RuleTiming {
    unsafe { sample.as_ref() }.map_or(std::ptr::null(), |value| &raw const value.timing)
}

/// # Safety
/// A non-null sample pointer must be live. A non-null output pointer is
/// writable and must not alias the sample.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_timing_sample_device(
    sample: *const TimingSample,
    output: *mut ReadDevice,
) -> bool {
    let Some(value) = (unsafe { sample.as_ref() }) else {
        return false;
    };
    if output.is_null() {
        return false;
    }
    unsafe { output.write((&value.device).into()) };
    true
}

/// # Safety
/// A non-null timing pointer must refer to an owned or borrowed live result.
/// A non-null output pointer is writable and does not alias timing data.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_warning(
    timing: *const RuleTiming,
    output: *mut Bytes,
) -> bool {
    let Some(warning) = unsafe { timing.as_ref() }.and_then(|sample| sample.warning.as_ref())
    else {
        return false;
    };
    if output.is_null() {
        return false;
    }
    unsafe { output.write(warning.as_bytes().into()) };
    true
}

/// # Safety
/// Rule is a readable C string and document points to its readable byte range.
/// A non-null error pointer is writable and does not alias either input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_parse_rule_timing(
    rule: *const c_char,
    document: Bytes,
    error: *mut *mut c_char,
) -> *mut RuleTiming {
    let result = catch_unwind(|| {
        let rule = unsafe { string(rule) }?;
        let bytes = if document.length == 0 {
            &[]
        } else {
            if document.data.is_null() || document.length > isize::MAX as usize {
                return Err("invalid rule timing buffer".into());
            }
            unsafe { slice::from_raw_parts(document.data, document.length) }
        };
        Ok(parse_rule_timing(rule, str::from_utf8(bytes)?)?)
    });
    unsafe { boxed_reply(result, "rule timing parser failed", error) }
}

/// # Safety
/// A non-null timing pointer must be a live result from the timing parser.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_free(timing: *const RuleTiming) {
    if !timing.is_null() {
        drop(unsafe { Box::from_raw(timing.cast_mut()) });
    }
}

/// # Safety
/// A non-null timing pointer must refer to an owned or borrowed live result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_path(timing: *const RuleTiming) -> Bytes {
    unsafe { timing.as_ref() }.map_or_else(
        || Bytes::from(&[][..]),
        |sample| sample.path.as_bytes().into(),
    )
}

/// # Safety
/// A non-null timing pointer must refer to an owned or borrowed live result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_generation(
    timing: *const RuleTiming,
) -> OptionalCounter {
    unsafe { timing.as_ref() }
        .and_then(|sample| sample.generation)
        .into()
}

/// # Safety
/// A non-null timing pointer must refer to an owned or borrowed live result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_event_count(timing: *const RuleTiming) -> usize {
    unsafe { timing.as_ref() }.map_or(0, |sample| sample.events.len())
}

/// # Safety
/// A non-null timing pointer must refer to an owned or borrowed live result.
/// A non-null output pointer is writable and does not alias the result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_event(
    timing: *const RuleTiming,
    index: usize,
    output: *mut TimingEvent,
) -> bool {
    let Some(row) = unsafe { timing.as_ref() }.and_then(|sample| sample.events.get(index)) else {
        return false;
    };
    if output.is_null() {
        return false;
    }
    unsafe {
        output.write(TimingEvent {
            event: row.event.as_bytes().into(),
            priority: row.priority.into(),
            executions: row.executions.into(),
            failures: row.failures.into(),
            aborts: row.aborts.into(),
            min_cycles: row.min_cycles.into(),
            avg_cycles: row.avg_cycles.into(),
            max_cycles: row.max_cycles.into(),
        });
    }
    true
}

// SPDX-License-Identifier: MIT

use std::{ffi::c_char, panic::catch_unwind, slice, str};

use tcl_bigip_rest::profile::{Counter, RuleTiming, parse_rule_timing};

use crate::{Bytes, archive::string, boxed_reply};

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
/// A non-null timing pointer must be a live result from the timing parser.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_path(timing: *const RuleTiming) -> Bytes {
    unsafe { timing.as_ref() }.map_or_else(
        || Bytes::from(&[][..]),
        |sample| sample.path.as_bytes().into(),
    )
}

/// # Safety
/// A non-null timing pointer must be a live result from the timing parser.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_generation(
    timing: *const RuleTiming,
) -> OptionalCounter {
    unsafe { timing.as_ref() }
        .and_then(|sample| sample.generation)
        .into()
}

/// # Safety
/// A non-null timing pointer must be a live result from the timing parser.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rule_timing_event_count(timing: *const RuleTiming) -> usize {
    unsafe { timing.as_ref() }.map_or(0, |sample| sample.events.len())
}

/// # Safety
/// A non-null timing pointer must be a live result from the timing parser.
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

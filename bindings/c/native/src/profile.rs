// SPDX-License-Identifier: MIT

use std::{ffi::c_char, str};

use bigip_control::{
    DeviceIdentity,
    profile::{Counter, EventTiming, RuleTiming, TimingSample, parse_rule_timing},
};

use bigip_control_protocol::driver::rest::sample_rule_timing;

use bigip_control_protocol::adaptor::session::Session as Reader;

use crate::{
    control::{
        CallHandle, DriverHandle, ErrorOut, ProvidersHandle,
        raw::{On, argument},
    },
    ffi::{Bytes, Out, OwnedText, reply, string, write_view},
};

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

impl From<&EventTiming> for TimingEvent {
    fn from(row: &EventTiming) -> Self {
        Self {
            event: row.event.as_bytes().into(),
            priority: row.priority.into(),
            executions: row.executions.into(),
            failures: row.failures.into(),
            aborts: row.aborts.into(),
            min_cycles: row.min_cycles.into(),
            avg_cycles: row.avg_cycles.into(),
            max_cycles: row.max_cycles.into(),
        }
    }
}

#[repr(C)]
pub struct ReadDevice {
    pub(crate) member: Bytes,
    pub(crate) version: Bytes,
    pub(crate) build: Bytes,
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

/// Reads the timing counters of an iRule through a REST driver.
///
/// # Safety
/// A non-null rule must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_sample_rule_timing(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    rule: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<TimingSample>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    on.read(out, error, || {
        // SAFETY: the caller passes null or a readable C string.
        let rule = unsafe { string(rule) }.map_err(argument)?.to_owned();
        Ok(move |session: &Reader| Ok(sample_rule_timing(session, &rule)?))
    })
}

/// Releases a timing sample. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_timing_sample_free(_: Option<Box<TimingSample>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_timing_sample_rule(sample: Option<&TimingSample>) -> Option<&RuleTiming> {
    sample.map(|sample| &sample.timing)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_timing_sample_device(
    sample: Option<&TimingSample>,
    output: Out<'_, ReadDevice>,
) -> bool {
    write_view(output, sample.map(|sample| (&sample.device).into()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rule_timing_warning(
    timing: Option<&RuleTiming>,
    output: Out<'_, Bytes>,
) -> bool {
    let warning = timing.and_then(|timing| timing.warning.as_ref());
    write_view(output, warning.map(|warning| warning.as_bytes().into()))
}

/// # Safety
/// A non-null rule must be a readable C string. The document must be readable
/// for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_parse_rule_timing(
    rule: *const c_char,
    document: Bytes,
    error: Out<'_, OwnedText>,
) -> Option<Box<RuleTiming>> {
    reply(error, "rule timing parser failed", || {
        // SAFETY: the caller passes null or a readable C string.
        let rule = unsafe { string(rule) }?;
        // SAFETY: the caller passes a readable document.
        let document = unsafe { document.readable() }.map_err(|_| "invalid rule timing buffer")?;
        Ok(parse_rule_timing(rule, str::from_utf8(document)?)?)
    })
}

/// Releases a parsed timing. Null is safe, but a timing that a sample lends is
/// not.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rule_timing_free(_: Option<Box<RuleTiming>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rule_timing_path(timing: Option<&RuleTiming>) -> Bytes {
    timing.map(|timing| timing.path.as_str()).into()
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rule_timing_generation(timing: Option<&RuleTiming>) -> OptionalCounter {
    timing.and_then(|timing| timing.generation).into()
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rule_timing_event_count(timing: Option<&RuleTiming>) -> usize {
    timing.map_or(0, |timing| timing.events.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rule_timing_event(
    timing: Option<&RuleTiming>,
    index: usize,
    output: Out<'_, TimingEvent>,
) -> bool {
    let row = timing.and_then(|timing| timing.events.get(index));
    write_view(output, row.map(TimingEvent::from))
}

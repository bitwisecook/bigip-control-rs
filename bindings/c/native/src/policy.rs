// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::ffi::{CString, NulError, c_char};

use bigip_control::projection::MonitorPolicy as Policy;

use crate::ffi::{Out, OwnedText, Result, reply, string};

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum MonitorMode {
    Inherit = 1,
    Disabled,
    AllOf,
    AtLeast,
}

/// The mode, the minimum and the monitors of a policy.
pub fn parts(policy: Policy) -> std::result::Result<(MonitorMode, usize, Vec<CString>), NulError> {
    let (mode, minimum, monitors) = match policy {
        Policy::Inherit => (MonitorMode::Inherit, 0, Vec::new()),
        Policy::Disabled => (MonitorMode::Disabled, 0, Vec::new()),
        Policy::AllOf(monitors) => (MonitorMode::AllOf, 0, monitors),
        Policy::AtLeast { minimum, monitors } => (MonitorMode::AtLeast, minimum, monitors),
    };
    let monitors = monitors
        .into_iter()
        .map(|path| CString::new(path.to_string()))
        .collect::<std::result::Result<_, _>>()?;
    Ok((mode, minimum, monitors))
}

/// `bigip_monitor_policy`, followed by the text that it lends.
#[repr(C)]
pub struct MonitorPolicy {
    mode: MonitorMode,
    minimum: usize,
    monitors: *const *const c_char,
    monitor_count: usize,
    pointers: Vec<*const c_char>,
    texts: Vec<CString>,
}

impl MonitorPolicy {
    pub fn parse(source: &str) -> Result<Self> {
        let (mode, minimum, texts) = parts(source.parse()?)?;
        let pointers: Vec<_> = texts.iter().map(|text| text.as_ptr()).collect();
        Ok(Self {
            mode,
            minimum,
            monitors: pointers.as_ptr(),
            monitor_count: texts.len(),
            pointers,
            texts,
        })
    }
}

/// # Safety
/// A non-null source must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_monitor_policy_parse(
    source: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<MonitorPolicy>> {
    reply(error, "monitor policy parser failed", || -> Result<_> {
        // SAFETY: the caller passes a readable C string.
        MonitorPolicy::parse(unsafe { string(source) }?)
    })
}

/// Releases a policy and its text. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_monitor_policy_free(_: Option<Box<MonitorPolicy>>) {}

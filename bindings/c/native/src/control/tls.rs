// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Certificate file expiry from an already loaded view.

use std::{
    ffi::{CString, c_char},
    ptr,
    time::{SystemTime, UNIX_EPOCH},
};

use bigip_control::{
    UnreadReason,
    tls::{self, CertificateFileExpiry, ExpiryUnavailable},
};

use crate::ffi::Out;

use super::{
    error::{ErrorOut, borrowed, invalid, status, text},
    key::KeyHandle,
    view::ViewHandle,
};

const EXPIRES: u32 = 1;
const PRESENCE_UNKNOWN: u32 = 2;
const UNREAD: u32 = 3;
const MISSING: u32 = 4;
const INVALID: u32 = 5;
const OUT_OF_RANGE: u32 = 6;
const UNAVAILABLE: u32 = 7;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Timestamp {
    seconds: i64,
    nanoseconds: u32,
}

impl Timestamp {
    pub(super) fn from_time(time: SystemTime) -> Option<Self> {
        let nanos = match time.duration_since(UNIX_EPOCH) {
            Ok(duration) => i128::try_from(duration.as_nanos()).ok()?,
            Err(error) => -i128::try_from(error.duration().as_nanos()).ok()?,
        };
        let unit = 1_000_000_000;
        Some(Self {
            seconds: i64::try_from(nanos.div_euclid(unit)).ok()?,
            nanoseconds: u32::try_from(nanos.rem_euclid(unit)).ok()?,
        })
    }
}

struct Row {
    key: KeyHandle,
    expires: Timestamp,
    state: u32,
    unread_reason: u32,
    reason_detail: Option<CString>,
}

impl Row {
    fn new(file: CertificateFileExpiry) -> Self {
        let (state, expiry, unread) = match file.expires_unix_seconds {
            Ok(seconds) => (
                EXPIRES,
                Timestamp {
                    seconds,
                    nanoseconds: 0,
                },
                None,
            ),
            Err(reason) => {
                let (state, unread) = match reason {
                    ExpiryUnavailable::PresenceUnknown(reason) => (PRESENCE_UNKNOWN, Some(reason)),
                    ExpiryUnavailable::Unread(reason) => (UNREAD, Some(reason)),
                    ExpiryUnavailable::Missing => (MISSING, None),
                    ExpiryUnavailable::Invalid => (INVALID, None),
                    ExpiryUnavailable::OutOfRange => (OUT_OF_RANGE, None),
                    _ => (UNAVAILABLE, None),
                };
                (state, Timestamp::default(), unread)
            }
        };
        let (unread_reason, reason_detail) = match unread {
            None => (0, None),
            Some(UnreadReason::NotRequested) => (1, None),
            Some(UnreadReason::NotVisible) => (2, None),
            Some(UnreadReason::Truncated) => (3, None),
            Some(UnreadReason::Unsupported) => (4, None),
            Some(UnreadReason::Failed(detail)) => (5, Some(text(&detail))),
        };
        Self {
            key: KeyHandle::new(file.key),
            expires: expiry,
            state,
            unread_reason,
            reason_detail,
        }
    }
}

#[repr(C)]
pub struct ExpiryRow {
    key: *const KeyHandle,
    expires: Timestamp,
    state: u32,
    unread_reason: u32,
    reason_detail: *const c_char,
}

#[repr(C)]
pub struct InventoryRefusal {
    class_name: *const c_char,
    code: *const c_char,
    message: *const c_char,
}

pub struct ExpiryInventory {
    authority: CString,
    read_at: Option<Timestamp>,
    complete: bool,
    refusal: Option<(CString, CString, CString)>,
    files: Vec<Row>,
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_certificate_expiry(
    view: Option<&ViewHandle>,
    out: Out<'_, Option<Box<ExpiryInventory>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let view = view.ok_or_else(|| invalid("missing certificate expiry view"))?;
        let report = tls::certificate_expiry_inventory(&view.view);
        Ok(ExpiryInventory {
            authority: text(&report.authority),
            complete: report.complete,
            read_at: report.read_at.and_then(Timestamp::from_time),
            refusal: report
                .refusal
                .map(|r| (text(&r.class), text(&r.code), text(&r.message))),
            files: report.files.into_iter().map(Row::new).collect(),
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_expiry_free(_: Option<Box<ExpiryInventory>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_expiry_authority(
    report: Option<&ExpiryInventory>,
) -> *const c_char {
    report.map_or(ptr::null(), |report| report.authority.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_expiry_complete(report: Option<&ExpiryInventory>) -> bool {
    report.is_some_and(|report| report.complete)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_expiry_read_at(
    report: Option<&ExpiryInventory>,
    out: Out<'_, Timestamp>,
) -> bool {
    let (Some(time), Some(out)) = (report.and_then(|report| report.read_at), out) else {
        return false;
    };
    out.write(time);
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_expiry_refusal(
    report: Option<&ExpiryInventory>,
    out: Out<'_, InventoryRefusal>,
) -> bool {
    let (Some((class_name, code, message)), Some(out)) =
        (report.and_then(|report| report.refusal.as_ref()), out)
    else {
        return false;
    };
    out.write(InventoryRefusal {
        class_name: class_name.as_ptr(),
        code: code.as_ptr(),
        message: message.as_ptr(),
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_expiry_count(report: Option<&ExpiryInventory>) -> usize {
    report.map_or(0, |report| report.files.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_expiry_at(
    report: Option<&ExpiryInventory>,
    index: usize,
    out: Out<'_, ExpiryRow>,
) -> bool {
    let (Some(row), Some(out)) = (report.and_then(|report| report.files.get(index)), out) else {
        return false;
    };
    out.write(ExpiryRow {
        key: &raw const row.key,
        expires: row.expires,
        state: row.state,
        unread_reason: row.unread_reason,
        reason_detail: borrowed(row.reason_detail.as_ref()),
    });
    true
}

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

struct CertificateFinding {
    path: CString,
    position: usize,
    subject: CString,
    issuer: CString,
    expires: Timestamp,
    key_algorithm: CString,
    key_bits: u32,
    key_curve: Option<CString>,
}

#[repr(C)]
pub struct CertificateFindingRow {
    path: *const c_char,
    position: usize,
    subject: *const c_char,
    issuer: *const c_char,
    expires: Timestamp,
    key_algorithm: *const c_char,
    key_bits: u32,
    key_curve: *const c_char,
}

#[repr(C)]
pub struct CertificateUnreadRow {
    path: *const c_char,
    reason: *const c_char,
}

pub struct CertificateFindings {
    certificates: Vec<CertificateFinding>,
    unread: Vec<(CString, CString)>,
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_certificate_findings(
    view: Option<&ViewHandle>,
    out: Out<'_, Option<Box<CertificateFindings>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let view = view.ok_or_else(|| invalid("missing certificate findings view"))?;
        let report = tls::certificates(&view.view);
        let certificates = report
            .certificates
            .into_iter()
            .map(|certificate| {
                let expires = Timestamp::from_time(certificate.expires)
                    .ok_or_else(|| invalid("certificate expiry exceeds the C timestamp range"))?;
                Ok(CertificateFinding {
                    path: text(&certificate.path.to_string()),
                    position: certificate.position,
                    subject: text(&certificate.subject),
                    issuer: text(&certificate.issuer),
                    expires,
                    key_algorithm: text(&certificate.key.algorithm.to_string()),
                    key_bits: certificate.key.bits,
                    key_curve: certificate.key.curve.as_deref().map(text),
                })
            })
            .collect::<Result<_, bigip_control::Error>>()?;
        Ok(CertificateFindings {
            certificates,
            unread: report
                .unread
                .iter()
                .map(|row| (text(&row.path), text(&row.reason)))
                .collect(),
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_findings_free(_: Option<Box<CertificateFindings>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_findings_count(report: Option<&CertificateFindings>) -> usize {
    report.map_or(0, |report| report.certificates.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_findings_at(
    report: Option<&CertificateFindings>,
    index: usize,
    out: Out<'_, CertificateFindingRow>,
) -> bool {
    let (Some(row), Some(out)) = (
        report.and_then(|report| report.certificates.get(index)),
        out,
    ) else {
        return false;
    };
    out.write(CertificateFindingRow {
        path: row.path.as_ptr(),
        position: row.position,
        subject: row.subject.as_ptr(),
        issuer: row.issuer.as_ptr(),
        expires: row.expires,
        key_algorithm: row.key_algorithm.as_ptr(),
        key_bits: row.key_bits,
        key_curve: borrowed(row.key_curve.as_ref()),
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_findings_unread_count(
    report: Option<&CertificateFindings>,
) -> usize {
    report.map_or(0, |report| report.unread.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_certificate_findings_unread_at(
    report: Option<&CertificateFindings>,
    index: usize,
    out: Out<'_, CertificateUnreadRow>,
) -> bool {
    let (Some((path, reason)), Some(out)) =
        (report.and_then(|report| report.unread.get(index)), out)
    else {
        return false;
    };
    out.write(CertificateUnreadRow {
        path: path.as_ptr(),
        reason: reason.as_ptr(),
    });
    true
}

struct SslProfileFinding {
    path: CString,
    side: u32,
    cipher_kind: u32,
    ciphers: Option<CString>,
    post_quantum: Option<Vec<CString>>,
}

#[repr(C)]
pub struct SslProfileFindingRow {
    path: *const c_char,
    side: u32,
    cipher_kind: u32,
    ciphers: *const c_char,
    post_quantum_known: bool,
    post_quantum_count: usize,
}

pub struct SslProfileFindings(Vec<SslProfileFinding>);

#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_ssl_profile_findings(
    view: Option<&ViewHandle>,
    out: Out<'_, Option<Box<SslProfileFindings>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let view = view.ok_or_else(|| invalid("missing SSL profile findings view"))?;
        let profiles = tls::ssl_profiles(&view.view).map_err(|error| invalid(error.to_string()))?;
        Ok(SslProfileFindings(
            profiles
                .into_iter()
                .map(|profile| {
                    let side = match profile.side {
                        tls::Side::Client => 1,
                        tls::Side::Server => 2,
                    };
                    let (cipher_kind, ciphers) = match profile.ciphers {
                        None => (0, None),
                        Some(tls::Ciphers::Suites(suites)) => (1, Some(text(&suites))),
                        Some(tls::Ciphers::Group(path)) => (2, Some(text(&path.to_string()))),
                    };
                    SslProfileFinding {
                        path: text(&profile.path.to_string()),
                        side,
                        cipher_kind,
                        ciphers,
                        post_quantum: profile
                            .post_quantum
                            .map(|groups| groups.iter().map(|group| text(group)).collect()),
                    }
                })
                .collect(),
        ))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_ssl_profile_findings_free(_: Option<Box<SslProfileFindings>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_ssl_profile_findings_count(report: Option<&SslProfileFindings>) -> usize {
    report.map_or(0, |report| report.0.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_ssl_profile_findings_at(
    report: Option<&SslProfileFindings>,
    index: usize,
    out: Out<'_, SslProfileFindingRow>,
) -> bool {
    let (Some(row), Some(out)) = (report.and_then(|report| report.0.get(index)), out) else {
        return false;
    };
    out.write(SslProfileFindingRow {
        path: row.path.as_ptr(),
        side: row.side,
        cipher_kind: row.cipher_kind,
        ciphers: borrowed(row.ciphers.as_ref()),
        post_quantum_known: row.post_quantum.is_some(),
        post_quantum_count: row.post_quantum.as_ref().map_or(0, Vec::len),
    });
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_ssl_profile_findings_group(
    report: Option<&SslProfileFindings>,
    profile: usize,
    group: usize,
) -> *const c_char {
    report
        .and_then(|report| report.0.get(profile))
        .and_then(|profile| profile.post_quantum.as_ref())
        .and_then(|groups| groups.get(group))
        .map_or(ptr::null(), |name| name.as_ptr())
}

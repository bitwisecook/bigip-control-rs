// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::time::{SystemTime, UNIX_EPOCH};

use bigip_control::{
    UnreadReason, View,
    tls::{self, CertificateFileExpiry, ExpiryUnavailable},
};
use serde_json::{Value as Json, json};

pub(crate) fn inventory(view: &View) -> String {
    let report = tls::certificate_expiry_inventory(view);
    json!({
        "authority": report.authority,
        "readAtUnixNs": report.read_at.map(unix_nanoseconds),
        "complete": report.complete,
        "refusal": report.refusal.map(|r| json!({"class": r.class, "code": r.code, "message": r.message})),
        "files": report.files.into_iter().map(file_out).collect::<Vec<_>>(),
    })
    .to_string()
}

pub(crate) fn unix_nanoseconds(time: SystemTime) -> String {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos().to_string(),
        Err(error) => format!("-{}", error.duration().as_nanos()),
    }
}

fn file_out(file: CertificateFileExpiry) -> Json {
    let key = json!({"kind": file.key.kind.path(), "name": file.key.name.as_deref()});
    let (state, reason) = match file.expires_unix_seconds {
        Ok(seconds) => {
            return json!({"key": key, "state": "expires", "expiresUnixNs": (i128::from(seconds) * 1_000_000_000).to_string()});
        }
        Err(ExpiryUnavailable::PresenceUnknown(reason)) => ("presence-unknown", Some(reason)),
        Err(ExpiryUnavailable::Unread(reason)) => ("unread", Some(reason)),
        Err(ExpiryUnavailable::Missing) => ("missing", None),
        Err(ExpiryUnavailable::Invalid) => ("invalid", None),
        Err(ExpiryUnavailable::OutOfRange) => ("out-of-range", None),
        Err(_) => ("unavailable", None),
    };
    let (unread_reason, detail): (Option<&str>, Option<&str>) = match reason.as_ref() {
        Some(UnreadReason::NotRequested) => (Some("not-requested"), None),
        Some(UnreadReason::NotVisible) => (Some("not-visible"), None),
        Some(UnreadReason::Truncated) => (Some("truncated"), None),
        Some(UnreadReason::Unsupported) => (Some("unsupported"), None),
        Some(UnreadReason::Failed(detail)) => (Some("failed"), Some(detail.as_ref())),
        None => (None, None),
    };
    json!({"key": key, "state": state, "unreadReason": unread_reason, "detail": detail})
}

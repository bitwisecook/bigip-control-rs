// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Transfer configured certificate expiry from a loaded view.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bigip_control::{
    UnreadReason, View,
    tls::{self, ExpiryUnavailable},
};

use crate::key::PyKey;

type Refusal = (String, String, String);
type Unavailable = (&'static str, Option<&'static str>, Option<String>);
type Row = (PyKey, Option<i128>, Option<Unavailable>);
pub(crate) type Inventory = (String, Option<i128>, bool, Option<Refusal>, Vec<Row>);

pub(crate) fn unix_ns(time: SystemTime) -> i128 {
    let nanos = |duration: Duration| {
        i128::from(duration.as_secs()) * 1_000_000_000 + i128::from(duration.subsec_nanos())
    };
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => nanos(duration),
        Err(error) => -nanos(error.duration()),
    }
}

fn unread(reason: UnreadReason) -> (&'static str, Option<String>) {
    match reason {
        UnreadReason::NotRequested => ("not-requested", None),
        UnreadReason::NotVisible => ("not-visible", None),
        UnreadReason::Truncated => ("truncated", None),
        UnreadReason::Unsupported => ("unsupported", None),
        UnreadReason::Failed(text) => ("failed", Some(text.into())),
    }
}

fn unavailable(reason: ExpiryUnavailable) -> Unavailable {
    let (state, reason) = match reason {
        ExpiryUnavailable::PresenceUnknown(reason) => ("presence-unknown", Some(reason)),
        ExpiryUnavailable::Unread(reason) => ("unread", Some(reason)),
        ExpiryUnavailable::Missing => ("missing", None),
        ExpiryUnavailable::Invalid => ("invalid", None),
        ExpiryUnavailable::OutOfRange => ("out-of-range", None),
        _ => ("unavailable", None),
    };
    let (unread_reason, detail) = reason.map_or((None, None), |reason| {
        let (kind, detail) = unread(reason);
        (Some(kind), detail)
    });
    (state, unread_reason, detail)
}

pub(crate) fn certificate_expiry_inventory(view: &View) -> Inventory {
    let report = tls::certificate_expiry_inventory(view);
    (
        report.authority,
        report.read_at.map(unix_ns),
        report.complete,
        report
            .refusal
            .map(|r| (r.class.into(), r.code.into(), r.message.into())),
        report
            .files
            .into_iter()
            .map(|file| {
                let key = PyKey(file.key);
                match file.expires_unix_seconds {
                    Ok(seconds) => (key, Some(i128::from(seconds) * 1_000_000_000), None),
                    Err(reason) => (key, None, Some(unavailable(reason))),
                }
            })
            .collect(),
    )
}

type CertificateRow = (
    String,
    usize,
    String,
    String,
    i128,
    String,
    u32,
    Option<String>,
);
pub(crate) type Findings = (Vec<CertificateRow>, Vec<(String, String)>);

pub(crate) fn certificate_findings(view: &View) -> Findings {
    let report = tls::certificates(view);
    (
        report
            .certificates
            .into_iter()
            .map(|certificate| {
                (
                    certificate.path.to_string(),
                    certificate.position,
                    certificate.subject,
                    certificate.issuer,
                    unix_ns(certificate.expires),
                    certificate.key.algorithm.to_string(),
                    certificate.key.bits,
                    certificate.key.curve,
                )
            })
            .collect(),
        report
            .unread
            .into_iter()
            .map(|file| (file.path, file.reason))
            .collect(),
    )
}

type Ciphers = (&'static str, String);
pub(crate) type Profile = (String, &'static str, Option<Ciphers>, Option<Vec<String>>);

pub(crate) fn ssl_profile_findings(view: &View) -> Result<Vec<Profile>, bigip_control::Error> {
    let profiles = tls::ssl_profiles(view).map_err(|error| {
        bigip_control::Problem::new(
            bigip_control::Class::Invalid,
            "bigip.preview.path",
            error.to_string(),
        )
    })?;
    Ok(profiles
        .into_iter()
        .map(|profile| {
            (
                profile.path.to_string(),
                match profile.side {
                    tls::Side::Client => "client",
                    tls::Side::Server => "server",
                },
                profile.ciphers.map(|ciphers| match ciphers {
                    tls::Ciphers::Suites(suites) => ("suites", suites),
                    tls::Ciphers::Group(path) => ("group", path.to_string()),
                }),
                profile.post_quantum,
            )
        })
        .collect())
}

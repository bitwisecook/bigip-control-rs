// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Licence evidence from the running device, and the drafts of licence steps.

use bigip_call::secret::SecretToken;
use bigip_call::{Class, Native, Problem};
use bigip_conf_tree::tmsh::show;
pub use bigip_planner::baseline::license::{Facts, LicenseFile, LicenseStep, Observed, Running};
use serde::Serialize;
use serde_json::Value as Json;

pub(crate) const PATH: &str = "/mgmt/tm/sys/license";
const NOT_LOADED: &str = "Can't load license, may not be operational";

/// Selected fields of the running licence report. Missing fields are unknown.
/// The dates use the device's format. This report does not establish expiry
/// against a clock or whether a particular module can serve traffic.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LicenseStatus {
    /// Software version covered by the reported licence.
    pub licensed_version: Option<String>,
    /// Platform identifier in the licence report.
    pub platform_id: Option<String>,
    /// End date, when reported.
    pub license_end_date: Option<String>,
    /// Service-check date, when reported.
    pub service_check_date: Option<String>,
}

fn reported(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

pub(crate) fn from_rest(stats: Option<&Json>) -> LicenseStatus {
    let field = |key| reported(stats.and_then(|stats| stats[key]["description"].as_str()));
    LicenseStatus {
        licensed_version: field("licensedVersion"),
        platform_id: field("platformId"),
        license_end_date: field("licenseEndDate"),
        service_check_date: field("serviceCheckDate"),
    }
}

pub(crate) fn from_tmsh(text: &str) -> LicenseStatus {
    let show = show::field_fmt(text);
    let [section] = show.sections.as_slice() else {
        return LicenseStatus::default();
    };
    if !show.complete || section.header != "sys license" {
        return LicenseStatus::default();
    }
    let field = |key| {
        let mut fields = section.fields.iter().filter(|field| field.path == key);
        let value = fields.next().map(|field| field.value.as_str());
        if fields.next().is_some() {
            return None;
        }
        reported(value)
    };
    LicenseStatus {
        licensed_version: field("licensed-version"),
        platform_id: field("platform-id"),
        license_end_date: field("license-end-date"),
        service_check_date: field("service-check-date"),
    }
}

/// Whether a reply without an error says that no licence is loaded. 21.1.0.4
/// exits 0 with this text on the output.
pub(crate) fn says_not_loaded(text: &str) -> bool {
    text.trim() == NOT_LOADED
}

pub(crate) fn not_loaded(problem: &Problem) -> bool {
    problem.delivery == bigip_call::Delivery::Answered
        && problem.native.text.as_deref().is_some_and(says_not_loaded)
}

pub(crate) fn needs_protected_reply() -> Problem {
    bigip_call::secret::problem(
        "not_allowed",
        "the licence report needs a transport that protects device replies",
    )
}

// Native licence replies can include registration data, including on failure.
pub(crate) fn read_error(problem: &Problem) -> Problem {
    let mut redacted = Problem::new(
        problem.class,
        "bigip.driver.raised",
        "the device licence report could not be read",
    )
    .delivered(problem.delivery)
    .native(Native {
        status: problem.native.status,
        ..Native::default()
    });
    redacted.retry = problem.retry;
    redacted.retry_class = problem.retry_class;
    redacted
}

pub(crate) fn sha256(text: &str) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(text.as_bytes()))
}

pub(crate) fn is_registration_key(text: &str) -> bool {
    (5..=64).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A date of the device as `YYYYMMDD`.
fn date(text: &str) -> Option<String> {
    let digits: String = text.chars().filter(|c| !matches!(c, '/' | '-')).collect();
    (digits.len() == 8 && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some(digits)
}

/// The facts of the running licence that a step compares. `None` for a report
/// that does not give each of them clearly.
pub(crate) fn running(text: &str) -> Option<Running> {
    if says_not_loaded(text) {
        return Some(Running::NotLoaded);
    }
    let show = show::field_fmt(text);
    let [section] = show.sections.as_slice() else {
        return None;
    };
    if !show.complete || section.header != "sys license" {
        return None;
    }
    let field = |key| {
        let mut fields = section.fields.iter().filter(|field| field.path == key);
        let value = fields.next().map(|field| field.value.trim());
        fields.next().is_none().then_some(value)
    };
    let day = |key| match field(key)? {
        None | Some("" | "none") => Some(None),
        Some(text) => date(text).map(Some),
    };
    let key = field("registration-key")?.filter(|key| !key.is_empty())?;
    Some(Running::Loaded(Facts {
        registration_sha256: sha256(key),
        service_check_date: day("service-check-date")?,
        end_date: day("license-end-date")?,
    }))
}

fn unusable(message: &str) -> Problem {
    Problem::new(Class::Invalid, "bigip.preview.path", message)
}

/// The activation of a registration key. The token names the same key for the
/// driver. Only a digest of the key is kept.
///
/// # Errors
/// `invalid` for text that is not one registration key.
pub fn activation(token: SecretToken, key: &str) -> Result<LicenseStep, Problem> {
    if !is_registration_key(key) {
        return Err(unusable("the text is not one registration key"));
    }
    Ok(LicenseStep::Activate {
        key: token,
        registration_sha256: sha256(key),
    })
}

/// The reload of a licence text that F5 issued for the dossier of this
/// device. The token names the same text for the driver. Only digests and
/// dates of the text are kept.
///
/// # Errors
/// `invalid` for text without one registration key, one authorization and a
/// service-check date.
pub fn reload(token: SecretToken, text: &str) -> Result<LicenseStep, Problem> {
    let field = |key: &str| {
        let mut found = text.lines().filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case(key)
                .then(|| value.trim())
                .filter(|value| !value.is_empty())
        });
        let value = found.next();
        found
            .next()
            .is_none()
            .then_some(value)
            .ok_or_else(|| unusable("the licence text repeats a field"))
    };
    let day = |key| match field(key)? {
        None => Ok(None),
        Some(text) => date(text)
            .map(Some)
            .ok_or_else(|| unusable("the licence text has an unusable date")),
    };
    if text.len() > 256 * 1024 || text.contains(['\r', '\0']) {
        return Err(unusable("the licence text is not plain text"));
    }
    let key = field("Registration Key")?.filter(|key| is_registration_key(key));
    let (Some(key), Some(_), Some(checked)) =
        (key, field("Authorization")?, day("Service check date")?)
    else {
        return Err(unusable(
            "the licence text needs a registration key, an authorization and a service-check date",
        ));
    };
    Ok(LicenseStep::Reload {
        text: token,
        text_sha256: sha256(text),
        facts: Facts {
            registration_sha256: sha256(key),
            service_check_date: Some(checked),
            end_date: day("License end")?,
        },
    })
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Licence evidence from the running device.

use bigip_call::{Native, Problem};
use bigip_conf_tree::tmsh::show;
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

pub(crate) fn not_loaded(problem: &Problem) -> bool {
    problem.delivery == bigip_call::Delivery::Answered
        && problem
            .native
            .text
            .as_deref()
            .is_some_and(|text| text.trim() == NOT_LOADED)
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

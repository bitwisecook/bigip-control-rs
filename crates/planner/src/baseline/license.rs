// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Licence activation with a registration key, and the reload of a licence
//! text that was issued elsewhere.
//!
//! A step names its key or text by token and by SHA-256. No value is in an
//! edit, a preview or a journal.

use bigip_call::secret::SecretToken;
use bigip_call::{Class, Problem};
use bigip_object::{Kind, ObjectRef};
use serde::{Deserialize, Serialize};

use super::step::{DeviceStep, Review, incomplete};

/// The journal kind of the device licence.
pub const KIND: &str = "sys/license/step";
/// The route of one activation or reload.
pub const ROUTE: &str = "route:tmsh-license:1";

/// The facts that a licence text and the running report share.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Facts {
    /// The SHA-256 of the registration key.
    pub registration_sha256: String,
    /// The service-check date, as `YYYYMMDD`.
    pub service_check_date: Option<String>,
    /// The end date, as `YYYYMMDD`. A perpetual licence has none.
    pub end_date: Option<String>,
}

/// One licence change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum LicenseStep {
    /// The device exchanges a registration key with the F5 licence server.
    Activate {
        /// The registration key.
        key: SecretToken,
        /// The SHA-256 of the key.
        registration_sha256: String,
    },
    /// The device gets a licence text and reloads it without the licence
    /// server.
    Reload {
        /// The licence text.
        text: SecretToken,
        /// The SHA-256 of the text.
        text_sha256: String,
        /// The facts that the running licence must show.
        facts: Facts,
    },
}

/// The licence file of the device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LicenseFile {
    /// There is no file.
    Absent,
    /// The SHA-256 of the file.
    Sha256(String),
}

/// The licence that the device runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Running {
    /// The device reported that it has no licence loaded.
    NotLoaded,
    /// The selected facts of the report.
    Loaded(Facts),
}

/// The observed licence. A missing value is unknown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    /// The file. An account without a shell cannot read it.
    pub file: Option<LicenseFile>,
    /// The running licence.
    pub running: Option<Running>,
    /// The licence readiness flag.
    pub ready: Option<bool>,
}

/// The key of the device licence.
#[must_use]
pub fn key() -> ObjectRef {
    ObjectRef::new(Kind::new(KIND), "/device")
}

fn sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn date(text: Option<&String>) -> bool {
    text.is_none_or(|text| text.len() == 8 && text.bytes().all(|byte| byte.is_ascii_digit()))
}

impl LicenseStep {
    fn registration(&self) -> &str {
        match self {
            Self::Activate {
                registration_sha256,
                ..
            } => registration_sha256,
            Self::Reload { facts, .. } => &facts.registration_sha256,
        }
    }

    /// Whether the running licence shows what this step asks for.
    fn runs(&self, running: &Running) -> bool {
        match (self, running) {
            (_, Running::NotLoaded) => false,
            (Self::Activate { .. }, Running::Loaded(now)) => {
                now.registration_sha256 == self.registration()
            }
            (Self::Reload { facts, .. }, Running::Loaded(now)) => now == facts,
        }
    }
}

impl DeviceStep for LicenseStep {
    const KIND: &'static str = KIND;
    const ROUTE: &'static str = ROUTE;
    type State = Observed;

    fn key(&self) -> ObjectRef {
        key()
    }

    fn validate(&self) -> Result<(), Problem> {
        let valid = sha256(self.registration())
            && match self {
                Self::Activate { .. } => true,
                Self::Reload {
                    text_sha256, facts, ..
                } => {
                    sha256(text_sha256)
                        && facts.service_check_date.is_some()
                        && date(facts.service_check_date.as_ref())
                        && date(facts.end_date.as_ref())
                }
            };
        if valid {
            return Ok(());
        }
        Err(Problem::new(
            Class::Invalid,
            "bigip.preview.path",
            "a licence step needs lowercase SHA-256 digests and dates as YYYYMMDD",
        ))
    }

    fn review(&self, state: &Observed) -> Result<Review, Problem> {
        let running = state
            .running
            .as_ref()
            .ok_or_else(|| incomplete("the device did not report a usable licence"))?;
        let ready = state
            .ready
            .ok_or_else(|| incomplete("the device did not report licence readiness"))?;
        let stored = match self {
            Self::Activate { .. } => true,
            Self::Reload { text_sha256, .. } => match &state.file {
                Some(LicenseFile::Sha256(now)) => now == text_sha256,
                Some(LicenseFile::Absent) => false,
                None => {
                    return Err(incomplete(
                        "the account cannot read the licence file, which a reload must compare",
                    ));
                }
            },
        };
        if stored && ready && self.runs(running) {
            return Ok(Review::Satisfied);
        }
        let action = match self {
            Self::Activate { .. } => {
                "activating the registration key contacts the F5 licence server and uses the key"
            }
            Self::Reload { .. } => "reloading the licence text replaces the licence file",
        };
        Ok(Review::Change(format!(
            "{action}; it can restart services, interrupt traffic and disable modules that the new licence does not cover, traffic can stop until a restart that the device asks for, and the earlier licence is not kept"
        )))
    }

    // The reload is the last act of a step, so only a changed running
    // licence shows that a step without an acknowledgement ran to its end.
    fn proves(&self, before: &Observed, now: &Observed) -> bool {
        before.running != now.running
    }
}

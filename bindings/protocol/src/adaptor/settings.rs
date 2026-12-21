// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Driver settings for versioned binding requests.

use std::{fmt, path::PathBuf, time::Duration};

use bigip_control::driver::archive::{Format, parse_format};
#[cfg(feature = "ssh")]
use bigip_control::transport::ssh::SshConnection;
use serde::{Deserialize, Deserializer, de::Error as _};

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ConnectionSettings {
    Archive(ArchiveSettings),
    Rest(RestSettings),
    #[cfg(feature = "ssh")]
    Ssh(SshConnection),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArchiveSettings {
    pub(crate) path: PathBuf,
    #[serde(deserialize_with = "format")]
    pub(crate) format: Format,
    pub(crate) passphrase: Option<String>,
}

fn format<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Format, D::Error> {
    let name = String::deserialize(deserializer)?;
    parse_format(&name).map_err(D::Error::custom)
}

impl fmt::Debug for ArchiveSettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchiveSettings")
            .field("path", &self.path)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

/// Settings for HTTPS with basic authentication to one appliance.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestSettings {
    pub host: String,
    pub username: String,
    pub password: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_verify_tls")]
    pub verify_tls: bool,
    /// The limit for one request, which includes the response.
    #[serde(
        default = "default_timeout",
        rename = "timeout_seconds",
        deserialize_with = "seconds"
    )]
    pub timeout: Duration,
    /// Run tmsh on the appliance, and do not use the native objects.
    #[serde(default)]
    pub tmsh: bool,
}

const fn default_port() -> u16 {
    443
}

const fn default_verify_tls() -> bool {
    true
}

const fn default_timeout() -> Duration {
    Duration::from_secs(30)
}

fn seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
    let seconds = f64::deserialize(deserializer)?;
    timeout_from_seconds(seconds).map_err(D::Error::custom)
}

/// The time is not more than zero, or it is too long.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("a timeout must be more than zero seconds and finite")]
pub struct TimeoutError;

/// Returns the time for a number of seconds from a host language.
///
/// # Errors
/// Returns an error if the number is not more than zero, or is too large.
pub fn timeout_from_seconds(seconds: f64) -> Result<Duration, TimeoutError> {
    Duration::try_from_secs_f64(seconds)
        .ok()
        .filter(|timeout| !timeout.is_zero())
        .ok_or(TimeoutError)
}

impl fmt::Debug for RestSettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RestSettings")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("verify_tls", &self.verify_tls)
            .field("timeout", &self.timeout)
            .field("tmsh", &self.tmsh)
            .finish_non_exhaustive()
    }
}

impl RestSettings {
    /// Returns settings for port 443, with verified TLS and a limit of 30
    /// seconds.
    #[must_use]
    pub fn new(
        host: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        Self {
            host: host.into(),
            username: username.into(),
            password: password.into(),
            port: default_port(),
            verify_tls: default_verify_tls(),
            timeout: default_timeout(),
            tmsh: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn rest_defaults_and_timeout_are_shared_by_wire_and_native_bindings() {
        let settings: RestSettings = serde_json::from_value(json!({
            "host": "bigip", "username": "reader", "password": "fixture-passphrase",
        }))
        .unwrap();
        let expected = RestSettings::new("bigip", "reader", "fixture-passphrase");
        assert_eq!(format!("{settings:?}"), format!("{expected:?}"));
        assert!(!format!("{settings:?}").contains("fixture-passphrase"));
        assert_eq!(timeout_from_seconds(0.5), Ok(Duration::from_millis(500)));
        for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert_eq!(timeout_from_seconds(seconds), Err(TimeoutError));
        }
    }

    #[test]
    fn archive_requests_use_the_driver_formats_and_hide_passphrases() {
        for (name, expected) in [
            ("scf", Format::Scf),
            ("ucs", Format::Ucs),
            ("qkview", Format::Qkview),
        ] {
            let settings: ConnectionSettings = serde_json::from_value(json!({
                "kind": "archive", "path": "test.snapshot", "format": name, "passphrase": "fixture-passphrase"
            })).unwrap();
            assert!(!format!("{settings:?}").contains("fixture-passphrase"));
            let ConnectionSettings::Archive(settings) = settings else {
                panic!("expected archive settings");
            };
            assert_eq!(settings.format, expected);
        }
        assert!(
            serde_json::from_value::<ConnectionSettings>(json!({
                "kind": "archive", "path": "test.snapshot", "format": "tar"
            }))
            .is_err()
        );
    }
}

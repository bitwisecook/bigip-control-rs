// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Deserializer, de::Error as _};

use crate::api::{Api, Error};
use crate::appliance::Appliance;
use crate::transport::{self, Access, Authentication, Client, Options};

use super::ReadError;

pub type NativeAppliance = Appliance<Client>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RESPONSE_LIMIT: u64 = 256 * 1024 * 1024;

/// Settings for HTTPS with basic authentication to one appliance.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestConnection {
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

impl fmt::Debug for RestConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RestConnection")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("verify_tls", &self.verify_tls)
            .field("timeout", &self.timeout)
            .field("tmsh", &self.tmsh)
            .finish_non_exhaustive()
    }
}

impl RestConnection {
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

    /// Connects, and reads the identity of the appliance. The connection can
    /// only read.
    ///
    /// # Errors
    /// Returns an error if the address is not valid, the request fails, or the
    /// appliance does not identify itself.
    pub fn connect(&self) -> Result<NativeAppliance, ReadError> {
        self.connect_with(Access::ReadOnly)
    }

    /// Connects as [`connect`](Self::connect) does, but the connection can also
    /// change the appliance.
    ///
    /// # Errors
    /// Returns the same errors as [`connect`](Self::connect).
    pub fn connect_for_writes(&self) -> Result<NativeAppliance, ReadError> {
        self.connect_with(Access::ReadWrite)
    }

    fn connect_with(&self, access: Access) -> Result<NativeAppliance, ReadError> {
        let Self { host, port, .. } = self;
        let authority = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        let client = Client::new(
            &authority,
            Authentication::Basic {
                user: &self.username,
                password: &self.password,
            },
            &Options {
                access,
                verify_tls: self.verify_tls,
                timeout: Some(self.timeout),
                connect_timeout: self.timeout.min(CONNECT_TIMEOUT),
                response_limit: RESPONSE_LIMIT,
            },
        )
        .map_err(Error::from)?;
        Ok(Appliance::connect(Api::new(client))?)
    }
}

/// Returns true if SSH is a safe alternative. That is so only if REST did not
/// open a connection, because then nothing was sent.
#[must_use]
pub fn allows_ssh_fallback(error: &Error) -> bool {
    matches!(error, Error::Transport(transport::Error::Connect(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_json_have_the_same_defaults_as_the_constructor() {
        let settings: RestConnection = serde_json::from_value(serde_json::json!({
            "host": "bigip", "username": "reader", "password": "secret",
        }))
        .unwrap();
        let expected = RestConnection::new("bigip", "reader", "secret");
        assert_eq!(format!("{settings:?}"), format!("{expected:?}"));
        assert!(!format!("{settings:?}").contains("secret"));
    }

    #[test]
    fn a_timeout_is_a_positive_time() {
        assert_eq!(timeout_from_seconds(0.5), Ok(Duration::from_millis(500)));
        for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert_eq!(timeout_from_seconds(seconds), Err(TimeoutError));
        }
    }
}

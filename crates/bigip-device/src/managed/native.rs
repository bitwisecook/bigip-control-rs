// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::time::Duration;

use crate::api::{Api, Error};
use crate::appliance::Appliance;
use crate::transport::{self, Access, Authentication, Client, Options};

pub type NativeAppliance = Appliance<Client>;

pub struct BasicConnection<'a> {
    pub host: &'a str,
    pub port: u16,
    pub username: &'a str,
    pub password: &'a str,
    pub verify_tls: bool,
    pub timeout_seconds: f64,
}

impl NativeAppliance {
    /// Create a managed session. Identity is checked when requested by the caller.
    pub fn basic(connection: &BasicConnection<'_>) -> Result<Self, Error> {
        let host = connection.host;
        let port = connection.port;
        let authority = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        let timeout = if connection.timeout_seconds > 0.0 {
            Some(
                Duration::try_from_secs_f64(connection.timeout_seconds)
                    .map_err(|error| transport::Error::Request(error.to_string()))?,
            )
        } else {
            None
        };
        let client = Client::new(
            &authority,
            Authentication::Basic {
                user: connection.username,
                password: connection.password,
            },
            &Options {
                access: Access::ReadOnly,
                verify_tls: connection.verify_tls,
                timeout,
                connect_timeout: timeout.map_or(Duration::from_secs(5), |value| {
                    value.min(Duration::from_secs(5))
                }),
                response_limit: 256 * 1024 * 1024,
            },
        )?;
        Ok(Self::new(Api::new(client)))
    }
}

/// SSH fallback is safe only when REST could not open the connection.
#[must_use]
pub fn allows_ssh_fallback(error: &Error) -> bool {
    matches!(error, Error::Transport(source)
        if source.delivery() == transport::Delivery::NotSent
            && matches!(source, transport::Error::Connect(_)))
}

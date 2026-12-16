// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_model::lifecycle::{ObjectId, Observation};
use std::path::PathBuf;

use bigip_archive_input::PassphraseOptions;
use serde::Deserialize;
use serde_json::Value;

use crate::archive::{ArchiveDriver, Format};

use super::{BasicConnection, NativeAppliance, ReadDriver, ReadError, TmshDriver};

/// Options for one read-only management carrier. Credentials are input only.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReadConnection {
    Archive {
        path: PathBuf,
        format: ArchiveFormat,
        passphrase: Option<String>,
    },
    Rest {
        host: String,
        username: String,
        password: String,
        #[serde(default = "https_port")]
        port: u16,
        #[serde(default = "verify_tls")]
        verify_tls: bool,
        #[serde(default = "read_timeout")]
        timeout_seconds: f64,
        #[serde(default)]
        tmsh: bool,
    },
    #[cfg(feature = "ssh")]
    Ssh {
        host: String,
        username: String,
        password: String,
        known_hosts: PathBuf,
        #[serde(default = "ssh_port")]
        port: u16,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormat {
    Scf,
    Ucs,
    Qkview,
}

impl From<ArchiveFormat> for Format {
    fn from(value: ArchiveFormat) -> Self {
        match value {
            ArchiveFormat::Scf => Self::Scf,
            ArchiveFormat::Ucs => Self::Ucs,
            ArchiveFormat::Qkview => Self::Qkview,
        }
    }
}

impl ReadConnection {
    /// Connect to the REST origin and establish the appliance identity.
    ///
    /// # Errors
    /// Rejects invalid REST options and failures to identify the connected peer.
    pub fn rest_appliance(&self) -> Result<NativeAppliance, ReadError> {
        let Self::Rest {
            host,
            username,
            password,
            port,
            verify_tls,
            timeout_seconds,
            ..
        } = self
        else {
            return Err(ReadError::Driver("expected a REST connection".into()));
        };
        if !timeout_seconds.is_finite() || *timeout_seconds <= 0.0 {
            return Err(ReadError::Driver(
                "timeout must be a positive finite number".into(),
            ));
        }
        Ok(NativeAppliance::basic(&BasicConnection {
            host,
            port: *port,
            username,
            password,
            verify_tls: *verify_tls,
            timeout_seconds: *timeout_seconds,
        })
        .map_err(crate::appliance::Error::from)?
        .identify()?)
    }
}

fn https_port() -> u16 {
    443
}
fn verify_tls() -> bool {
    true
}
fn read_timeout() -> f64 {
    30.0
}
#[cfg(feature = "ssh")]
fn ssh_port() -> u16 {
    22
}

/// A connected or archive-backed adaptor exposing only observations.
pub struct ReadSession {
    driver: Box<dyn ReadDriver + Send + Sync>,
    writer: Option<String>,
}

impl ReadSession {
    /// Open an archive or bind a connection to one management peer.
    ///
    /// # Errors
    /// Returns an archive or connection error, including failed REST identification.
    pub fn open(options: ReadConnection) -> Result<Self, ReadError> {
        match options {
            ReadConnection::Archive {
                path,
                format,
                passphrase,
            } => {
                let options = PassphraseOptions {
                    explicit: passphrase,
                    allow_prompt: false,
                    ..PassphraseOptions::default()
                };
                let archive = ArchiveDriver::open(&path, format.into(), &options)
                    .map_err(|error| ReadError::Driver(error.to_string()))?;
                Ok(Self {
                    driver: Box::new(archive),
                    writer: None,
                })
            }
            options @ ReadConnection::Rest { tmsh, .. } => {
                let session = options.rest_appliance()?;
                let writer = session
                    .identity()
                    .ok_or_else(|| ReadError::Driver("device identity was not established".into()))?
                    .member
                    .clone();
                let driver: Box<dyn ReadDriver + Send + Sync> = if tmsh {
                    Box::new(TmshDriver::new(writer.clone(), session))
                } else {
                    Box::new(session)
                };
                Ok(Self {
                    driver,
                    writer: Some(writer),
                })
            }
            #[cfg(feature = "ssh")]
            ReadConnection::Ssh {
                host,
                username,
                password,
                known_hosts,
                port,
            } => {
                let writer = host.clone();
                let carrier = SshCarrier {
                    host,
                    username,
                    password,
                    known_hosts,
                    port,
                };
                Ok(Self {
                    driver: Box::new(TmshDriver::new(writer.clone(), carrier)),
                    writer: Some(writer),
                })
            }
        }
    }

    /// Bind the native typed LTM reader to a configuration authority.
    #[must_use]
    pub fn ltm<'a>(&'a self, authority: &'a str) -> super::ltm::LtmReader<'a> {
        super::ltm::LtmReader::new(self, authority)
    }

    /// The identified REST device or the SSH host bound to this adaptor.
    #[must_use]
    pub fn writer(&self) -> Option<&str> {
        self.writer.as_deref()
    }

    /// Read iRule timing and stamp the result with a verified device identity.
    ///
    /// # Errors
    /// Rejects unsupported drivers, failed reads and a changed appliance identity.
    pub fn profile_timing(&self, rule: &str) -> Result<bigip_profiler::TimingSample, ReadError> {
        self.driver.profile_timing(rule)
    }

    /// Sample connections to a listener port with verified appliance identity.
    ///
    /// # Errors
    /// Rejects unsupported drivers, failed reads and a changed appliance identity.
    pub fn connection_sample(
        &self,
        query: super::ConnectionQuery,
    ) -> Result<super::ConnectionSample, ReadError> {
        self.driver.connection_sample(query)
    }

    /// Inspect a bound catalogue route through the connected driver's native REST interface.
    pub fn inspect_endpoint(
        &self,
        endpoint: &crate::routes::EndpointPath,
        method: crate::routes::InspectMethod,
    ) -> Result<crate::http::Response<Vec<u8>>, ReadError> {
        self.driver.inspect_endpoint(endpoint, method)
    }

    /// Read a projection without converting unverified results into absence.
    ///
    /// # Errors
    /// Reports wrong-writer and driver failures to the caller.
    pub fn observe(
        &self,
        expected_writer: Option<&str>,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadError> {
        let writer = self.writer();
        if let (Some(expected), Some(actual)) = (expected_writer, writer)
            && expected != actual
        {
            return Err(ReadError::Driver(
                "driver is bound to a different writer".into(),
            ));
        }
        self.driver
            .observe(writer.unwrap_or("archive"), id, projection)
    }
}

#[cfg(feature = "ssh")]
struct SshCarrier {
    host: String,
    username: String,
    password: String,
    known_hosts: PathBuf,
    port: u16,
}

#[cfg(feature = "ssh")]
impl super::TmshTransport for SshCarrier {
    fn list(&self, request: &super::TmshList<'_>) -> Result<String, ReadError> {
        crate::ssh::SshConnection {
            host: &self.host,
            port: self.port,
            user: &self.username,
            password: &self.password,
            known_hosts: self.known_hosts.clone(),
        }
        .list(request)
    }
}

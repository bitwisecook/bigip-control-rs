// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::fmt;
use std::path::PathBuf;

use bigip_model::lifecycle::{ObjectId, Observation};
use serde::Deserialize;
use serde_json::Value;

use crate::api::Api;
use crate::appliance::Appliance;
use crate::archive::{ArchiveDriver, Format, without_prompt};
use crate::declared;
use crate::transport::Transport;

#[cfg(feature = "ssh")]
use super::SshConnection;
use super::{ReadDriver, ReadError, RestConnection, TmshDriver};

/// Settings for one read-only connection.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReadConnection {
    Archive(ArchiveFile),
    Rest(RestConnection),
    #[cfg(feature = "ssh")]
    Ssh(SshConnection),
}

impl From<ArchiveFile> for ReadConnection {
    fn from(file: ArchiveFile) -> Self {
        Self::Archive(file)
    }
}

impl From<RestConnection> for ReadConnection {
    fn from(connection: RestConnection) -> Self {
        Self::Rest(connection)
    }
}

#[cfg(feature = "ssh")]
impl From<SshConnection> for ReadConnection {
    fn from(connection: SshConnection) -> Self {
        Self::Ssh(connection)
    }
}

/// An archive on this computer.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveFile {
    pub path: PathBuf,
    pub format: Format,
    /// The passphrase of an encrypted UCS.
    pub passphrase: Option<String>,
}

impl fmt::Debug for ArchiveFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchiveFile")
            .field("path", &self.path)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

/// A session with a device or an archive. It can only read.
pub struct ReadSession {
    driver: Box<dyn ReadDriver + Send + Sync>,
    writer: Option<String>,
}

impl fmt::Debug for ReadSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReadSession")
            .field("writer", &self.writer)
            .finish_non_exhaustive()
    }
}

impl ReadSession {
    /// Opens an archive, or binds a connection to one management peer.
    ///
    /// # Errors
    /// Returns an archive or connection error, or an error if a REST peer does
    /// not identify itself.
    pub fn open(connection: impl Into<ReadConnection>) -> Result<Self, ReadError> {
        match connection.into() {
            ReadConnection::Archive(file) => {
                let passphrase = without_prompt(file.passphrase);
                let archive = ArchiveDriver::open(&file.path, file.format, &passphrase)?;
                Ok(Self {
                    driver: Box::new(archive),
                    writer: None,
                })
            }
            ReadConnection::Rest(connection) => {
                let session = connection.connect()?;
                let writer = session.identity().map(|device| device.member.clone());
                let driver: Box<dyn ReadDriver + Send + Sync> = match &writer {
                    Some(writer) if connection.tmsh => {
                        Box::new(TmshDriver::new(writer.clone(), session))
                    }
                    _ => Box::new(session),
                };
                Ok(Self { driver, writer })
            }
            #[cfg(feature = "ssh")]
            ReadConnection::Ssh(connection) => {
                let writer = connection.host.clone();
                Ok(Self {
                    driver: Box::new(TmshDriver::new(writer.clone(), connection)),
                    writer: Some(writer),
                })
            }
        }
    }

    /// Binds a REST transport of the caller, for example one that uses an HTTP
    /// client with its own proxy or login.
    ///
    /// # Errors
    /// Returns an error if the appliance does not identify itself.
    pub fn over(transport: impl Transport + Send + Sync + 'static) -> Result<Self, ReadError> {
        let session = Appliance::connect(Api::new(transport))?;
        let writer = session.identity().map(|device| device.member.clone());
        Ok(Self {
            driver: Box::new(session),
            writer,
        })
    }

    /// Returns typed LTM reads for one configuration authority.
    #[must_use]
    pub fn ltm<'a>(&'a self, authority: &'a str) -> super::ltm::LtmReader<'a> {
        super::ltm::LtmReader::new(self, authority)
    }

    /// Returns the identity of the REST device or the SSH host. An archive has
    /// none.
    #[must_use]
    pub fn writer(&self) -> Option<&str> {
        self.writer.as_deref()
    }

    /// Reads iRule timing, with the identity of the appliance.
    ///
    /// # Errors
    /// Returns an error if the driver does not support timing, the read fails,
    /// or the appliance changed.
    pub fn profile_timing(&self, rule: &str) -> Result<bigip_profiler::TimingSample, ReadError> {
        self.driver.profile_timing(rule)
    }

    /// Reads the connections to a listener port, with the identity of the
    /// appliance.
    ///
    /// # Errors
    /// Returns an error if the driver does not support the table, the read
    /// fails, or the appliance changed.
    pub fn connection_sample(
        &self,
        query: super::ConnectionQuery,
    ) -> Result<super::ConnectionSample, ReadError> {
        self.driver.connection_sample(query)
    }

    /// Reads the full path of each application of the Declarative API.
    ///
    /// # Errors
    /// Returns an error if the driver is not a native REST driver, the device
    /// does not have the API, or the appliance changed.
    pub fn declared_applications(&self) -> Result<declared::Applications, ReadError> {
        self.driver.declared_applications()
    }

    /// Reads one application of the Declarative API as it is now.
    ///
    /// # Errors
    /// Returns an error if the driver is not a native REST driver, the read
    /// fails, or the appliance changed.
    pub fn declared_application(
        &self,
        application: &declared::ApplicationPath,
    ) -> Result<declared::ApplicationRead, ReadError> {
        self.driver.declared_application(application)
    }

    /// Finds what prevents a plan for an application of the Declarative API. It
    /// sends no change.
    ///
    /// # Errors
    /// Returns an error if the driver is not a native REST driver, a read
    /// fails, or the appliance changed.
    pub fn check_declared(&self, plan: &declared::Plan) -> Result<declared::Check, ReadError> {
        self.driver.check_declared(plan)
    }

    /// Reads any tmsh component: its configuration, its state or its manual
    /// page. The native REST driver also supports this, through the REST
    /// utility that runs a shell. An archive does not.
    ///
    /// # Errors
    /// Returns an error if the session reads an archive, the query is not valid,
    /// or tmsh refuses it.
    pub fn tmsh(&self, query: &super::tmsh::Query) -> Result<super::tmsh::Output, ReadError> {
        self.driver.tmsh(query)
    }

    /// Sends one inspection request to a catalogued route. Only a native REST
    /// driver supports this.
    ///
    /// # Errors
    /// Returns an error if the driver is not a native REST driver, the request
    /// fails, or the appliance changed.
    pub fn inspect_endpoint(
        &self,
        endpoint: &crate::routes::EndpointPath,
        method: crate::routes::InspectMethod,
    ) -> Result<crate::http::Response<Vec<u8>>, ReadError> {
        self.driver.inspect_endpoint(endpoint, method)
    }

    /// Reads the fields that the keys of `projection` name. An uncertain result
    /// is never reported as absence.
    ///
    /// # Errors
    /// Returns an error if the driver fails or has a different writer.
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
            return Err(ReadError::WrongWriter);
        }
        self.driver
            .observe(writer.unwrap_or("archive"), id, projection)
    }
}

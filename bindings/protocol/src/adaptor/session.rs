// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Connection state for the binding entry points that still return projections.

use crate::ReadError;
use bigip_adaptor::codec::{
    archive::{ArchiveCodec, ManagedArchive},
    rest::ManagedReads,
    tmsh::managed_read,
};
use bigip_control::{
    Call, ObjectId, Problem,
    driver::{
        archive::{self, Open},
        rest::RestDriver,
        tmsh::query::{Output, Query},
    },
    estate::{ObservationSource, lifecycle::Observation},
    transport::{ByteSource, HttpExchange, shell_over_rest::ShellOverRest},
};
use serde_json::Value;

use super::{settings::RestSettings, source::https};
use crate::driver::{pinned_rest::RestBinding, tmsh::describe_read_failure};

/// A connection retained by a C or Python read handle.
#[doc(hidden)]
pub struct Session(Reader);

impl std::fmt::Debug for Session {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Session").finish_non_exhaustive()
    }
}

enum Reader {
    Rest {
        binding: RestBinding,
        shell: bool,
    },
    Archive(Box<ManagedArchive>),
    #[cfg(feature = "ssh")]
    Ssh(bigip_control::transport::ssh::SshConnection),
    #[cfg(feature = "ssh")]
    ProvidedSsh(std::sync::Arc<bigip_control::transport::ssh::Ssh>),
}

impl Session {
    /// Open an archive through the adaptor's protected codec.
    ///
    /// # Errors
    /// The archive or its configuration could not be read.
    pub fn open_archive_codec(codec: &ArchiveCodec) -> Result<Self, Problem> {
        ManagedArchive::open(&Call::new(), codec)
            .map(Box::new)
            .map(|archive| Self(Reader::Archive(archive)))
    }

    /// Opens an archive with the binding's format and passphrase options.
    /// # Errors
    /// The archive or its configuration could not be read.
    pub fn open_archive(source: &impl ByteSource, options: Open<'_>) -> Result<Self, Problem> {
        let call = Call::new();
        let opened = archive::open(&call, source, options)?;
        let archive = ManagedArchive::from_set(&call, opened.set)?;
        Ok(Self(Reader::Archive(Box::new(archive))))
    }

    /// Opens an HTTPS connection pinned to the member and software build.
    /// # Errors
    /// The connection or appliance identification failed.
    pub fn open_rest(connection: &RestSettings) -> Result<Self, ReadError> {
        let wire =
            https(connection, Some(256 * 1024 * 1024)).map_err(|reason| ReadError::Invalid {
                subject: "management endpoint",
                reason: Box::new(reason),
            })?;
        Ok(Self(Reader::Rest {
            binding: RestBinding::connect(wire)?,
            shell: connection.tmsh,
        }))
    }

    /// Retains the SSH connection for typed reads.
    #[cfg(feature = "ssh")]
    #[must_use]
    pub fn open_ssh(connection: bigip_control::transport::ssh::SshConnection) -> Self {
        Self(Reader::Ssh(connection))
    }

    /// Opens a managed read session over a canonical tmsh connection.
    ///
    /// # Errors
    /// The connection has no suitable carrier, or the REST appliance identity failed.
    pub fn open_tmsh(
        connection: &bigip_control::transport::Connection,
        providers: Option<&bigip_control::blocking::Providers>,
    ) -> Result<Self, ReadError> {
        #[cfg(feature = "ssh")]
        if let Some(ssh) = connection.ssh_carrier() {
            if let Some(providers) = providers {
                providers.configure_connection(connection);
            }
            return Ok(Self(Reader::ProvidedSsh(ssh.clone())));
        }
        let origin = connection
            .shell_rest_origin()
            .filter(|origin| {
                origin.account() == connection.account()
                    && origin.authority() == connection.authority()
            })
            .ok_or(ReadError::Unsupported {
                operation: "tmsh",
                driver: "an SSH or shell-over-REST connection",
            })?;
        if let Some(providers) = providers {
            providers.configure_connection(origin);
        }
        Ok(Self(Reader::Rest {
            binding: RestBinding::connect(origin.clone())?,
            shell: true,
        }))
    }

    /// Opens a read session on a caller's HTTP exchange.
    /// # Errors
    /// The caller's exchange or the appliance identity failed.
    pub fn over(transport: impl HttpExchange + 'static) -> Result<Self, ReadError> {
        Ok(Self(Reader::Rest {
            binding: RestBinding::connect(transport)?,
            shell: false,
        }))
    }

    /// Opens the reads of tmsh through the shell of a REST exchange.
    /// # Errors
    /// The exchange or the appliance identity failed.
    pub fn over_shell(transport: impl HttpExchange + 'static) -> Result<Self, ReadError> {
        Ok(Self(Reader::Rest {
            binding: RestBinding::connect(transport)?,
            shell: true,
        }))
    }

    /// Keeps an SSH carrier that asks a credential provider at login.
    #[cfg(feature = "ssh")]
    #[must_use]
    pub fn over_ssh(ssh: std::sync::Arc<bigip_control::transport::ssh::Ssh>) -> Self {
        Self(Reader::ProvidedSsh(ssh))
    }

    pub(crate) fn rest(&self, operation: &'static str) -> Result<&RestBinding, ReadError> {
        match &self.0 {
            Reader::Rest {
                binding,
                shell: false,
            } => Ok(binding),
            _ => Err(ReadError::Unsupported {
                operation,
                driver: "the native REST driver",
            }),
        }
    }

    pub(crate) fn writer(&self) -> Option<&str> {
        match &self.0 {
            Reader::Rest { binding, .. } => Some(&binding.identity().member),
            Reader::Archive(_) => None,
            #[cfg(feature = "ssh")]
            Reader::Ssh(connection) => Some(&connection.host),
            #[cfg(feature = "ssh")]
            Reader::ProvidedSsh(connection) => Some(connection.host()),
        }
    }

    /// Projects the requested fields using the session's original driver.
    /// # Errors
    /// A transport, identity or projection error.
    pub fn observe(
        &self,
        writer: Option<&str>,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadError> {
        let projected = match &self.0 {
            Reader::Archive(reader) => reader.observe(id, projection)?,
            Reader::Rest { binding, shell } => {
                if writer.is_some_and(|expected| expected != binding.identity().member) {
                    return Err(ReadError::WrongWriter);
                }
                binding.read(id.name(), |wire, identity, call| {
                    if *shell {
                        let carrier = ShellOverRest::new(RestDriver::new(wire));
                        carrier
                            .driver()
                            .verify_appliance(call, identity, id.name())?;
                        let projected = managed_read(call, &carrier, id, projection)?;
                        carrier
                            .driver()
                            .verify_appliance(call, identity, id.name())?;
                        Ok(projected)
                    } else {
                        ManagedReads::pinned(wire, identity.clone())
                            .observe(call, writer, id, projection)
                    }
                })?
            }
            #[cfg(feature = "ssh")]
            Reader::Ssh(connection) => {
                if writer.is_some_and(|expected| expected != connection.host) {
                    return Err(ReadError::WrongWriter);
                }
                managed_read(&Call::new(), connection, id, projection)?
            }
            #[cfg(feature = "ssh")]
            Reader::ProvidedSsh(connection) => {
                if writer.is_some_and(|expected| expected != connection.host()) {
                    return Err(ReadError::WrongWriter);
                }
                managed_read(&Call::new(), connection.as_ref(), id, projection)?
            }
        };
        Ok(projected.into())
    }

    /// Runs a typed read over the retained tmsh carrier.
    /// # Errors
    /// The transport, identity or response validation failed.
    pub fn read_tmsh(&self, query: &Query) -> Result<Output, ReadError> {
        match &self.0 {
            Reader::Rest { binding, .. } => binding.read("tmsh query", |wire, identity, call| {
                let carrier = ShellOverRest::new(RestDriver::new(wire));
                carrier
                    .driver()
                    .verify_appliance(call, identity, "tmsh query")?;
                let output = query.run(call, &carrier).map_err(describe_read_failure)?;
                carrier
                    .driver()
                    .verify_appliance(call, identity, "tmsh query")?;
                Ok(output)
            }),
            #[cfg(feature = "ssh")]
            Reader::Ssh(connection) => Ok(query
                .run(&Call::new(), connection)
                .map_err(describe_read_failure)?),
            #[cfg(feature = "ssh")]
            Reader::ProvidedSsh(connection) => Ok(query
                .run(&Call::new(), connection.as_ref())
                .map_err(describe_read_failure)?),
            Reader::Archive(_) => Err(ReadError::Unsupported {
                operation: "a tmsh query",
                driver: "a connection to a device",
            }),
        }
    }
}

impl ObservationSource for Session {
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, Problem> {
        Ok(self.observe(Some(writer), id, projection)?)
    }
}

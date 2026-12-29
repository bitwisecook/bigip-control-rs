// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The connection of the raw reads, and of the preview of an estate.

use crate::ReadError;
use bigip_adaptor::codec::{archive::ManagedArchive, rest::ManagedReads, tmsh::managed_read};
use bigip_control::{
    Call, ObjectId, Problem,
    blocking::Providers,
    driver::{
        rest::RestDriver,
        tmsh::query::{Output, Query},
    },
    estate::{ObservationSource, lifecycle::Observation},
    managed::{InventoryRequest, ProjectedInventory},
    transport::{Connection, HttpExchange, shell_over_rest::ShellOverRest},
};
use serde_json::Value;

use crate::{
    ConnectedDriver,
    driver::{pinned_rest::RestBinding, tmsh::describe_read_failure},
};

/// The connection of one driver, pinned to its appliance.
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
    ProvidedSsh(std::sync::Arc<bigip_control::transport::ssh::Ssh>, Call),
}

impl Session {
    /// Opens the reads of the driver of one authority of an estate.
    ///
    /// # Errors
    /// The archive could not be read, the connection has no suitable carrier, or the identity
    /// of the appliance failed.
    pub(crate) fn open(driver: &ConnectedDriver, providers: &Providers) -> Result<Self, Problem> {
        match driver {
            ConnectedDriver::Archive(driver) => {
                let codec = driver.archive_codec(providers)?;
                let archive = ManagedArchive::open(&Call::new(), &codec).map_err(|problem| {
                    Problem::new(problem.class, "bigip.read.failed", problem.message)
                        .delivered(problem.delivery)
                })?;
                Ok(Self(Reader::Archive(Box::new(archive))))
            }
            ConnectedDriver::Rest(connection) => {
                providers.configure_connection(connection);
                Ok(Self::over(connection.clone())?)
            }
            ConnectedDriver::Tmsh(connection) => Self::open_tmsh(connection, providers),
        }
    }

    fn open_tmsh(connection: &Connection, providers: &Providers) -> Result<Self, Problem> {
        #[cfg(feature = "ssh")]
        if let Some(ssh) = connection.ssh_carrier() {
            providers.configure_connection(connection);
            return Ok(Self(Reader::ProvidedSsh(ssh.clone(), Call::new())));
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
        providers.configure_connection(origin);
        Ok(Self::over_shell(origin.clone())?)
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

    /// Keeps an SSH carrier that asks a credential provider at login. It sends nothing more
    /// after the call ends.
    #[cfg(feature = "ssh")]
    #[must_use]
    pub fn over_ssh(ssh: std::sync::Arc<bigip_control::transport::ssh::Ssh>, call: Call) -> Self {
        Self(Reader::ProvidedSsh(ssh, call))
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

    /// Projects a bounded inventory through the retained REST carrier.
    ///
    /// # Errors
    /// The carrier is incompatible, the appliance changed, or the inventory read failed.
    pub fn rest_inventory(
        &self,
        request: &InventoryRequest,
    ) -> Result<ProjectedInventory, ReadError> {
        self.rest("REST inventory")?
            .read(&request.authority, |wire, identity, call| {
                ManagedReads::pinned(wire, identity.clone()).inventory(call, request)
            })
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
            Reader::ProvidedSsh(connection, call) => Ok(query
                .run(call, connection.as_ref())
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
        let projected = match &self.0 {
            Reader::Archive(reader) => reader.observe(id, projection)?,
            Reader::Rest { binding, shell } => {
                if writer != binding.identity().member {
                    return Err(ReadError::WrongWriter.into());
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
                        ManagedReads::pinned(wire, identity.clone()).observe(
                            call,
                            Some(writer),
                            id,
                            projection,
                        )
                    }
                })?
            }
            #[cfg(feature = "ssh")]
            Reader::ProvidedSsh(connection, call) => {
                if writer != connection.host() {
                    return Err(ReadError::WrongWriter.into());
                }
                managed_read(call, connection.as_ref(), id, projection)?
            }
        };
        Ok(projected.into())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bigip_control::http::Uri;
    use bigip_transport::{HttpReply, HttpRequest};
    use serde_json::json;

    use super::*;
    use bigip_control::Class;

    struct Device {
        member_reads: AtomicUsize,
        moves: bool,
    }

    impl HttpExchange for Device {
        fn exchange(
            &self,
            _: &bigip_control::Call,
            request: &HttpRequest,
        ) -> Result<HttpReply, bigip_control::Problem> {
            let uri: Uri = request.path.parse().unwrap();
            assert_eq!(request.method, "GET");
            let body = match uri.path() {
                "/mgmt/tm/sys/version" => {
                    json!({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"}
                    }}}}})
                }
                "/mgmt/tm/cm/device" => {
                    let visits = self.member_reads.fetch_add(1, Ordering::Relaxed);
                    let member = if self.moves && visits >= 2 {
                        "west"
                    } else {
                        "east"
                    };
                    json!({"items": [{"selfDevice": true, "machineId": member}]})
                }
                "/mgmt/tm/ltm/virtual/~Common~frontend" => {
                    assert_eq!(uri.query(), Some("expandSubcollections=true"));
                    json!({"kind": "tm:ltm:virtual:virtualstate", "fullPath": "/Common/frontend",
                           "generation": 9, "rules": ["/Common/first", "/Common/second"]})
                }
                path => panic!("unexpected path {path}"),
            };
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[test]
    fn an_observation_keeps_the_spelling_of_fields_and_the_exact_build() {
        let id = ObjectId::new("site", "ltm/virtual", "/Common/frontend");
        let observe = |writer: &str, moves| {
            let session = Session::over(Device {
                member_reads: AtomicUsize::new(0),
                moves,
            })
            .unwrap();
            session.observe(writer, &id, &json!({"rule_paths": null}))
        };
        let observed = json!(observe("machineId:east", false).unwrap());
        assert_eq!(observed["revision"], "machineId:east:21.1.0.4:0.0.3:9");
        assert_eq!(
            observed["value"],
            json!({"rule_paths": ["/Common/first", "/Common/second"]})
        );
        let moved = observe("machineId:east", true).unwrap_err();
        assert_eq!(moved.code, "bigip.device.identity-changed");
        let other = observe("machineId:west", false).unwrap_err();
        assert_eq!(other.class, Class::Integrity);
    }
}

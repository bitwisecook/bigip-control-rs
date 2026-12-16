// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed LTM reads from a managed session.

use bigip_conf_tree::value::{Destination, ObjectPath};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use bigip_model::lifecycle::{Kind, ObjectId, Observation};

use super::{MonitorPolicy, MonitorPolicyError, ReadError, ReadSession};

const LTM_READ: &str = "LTM read";

/// The result of one typed read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LtmRead<T> {
    /// The value, and the revision at which the driver read it.
    Present { revision: String, value: T },
    /// The object does not exist. The revision is present if the authority
    /// gives one.
    Absent { revision: Option<String> },
    /// The driver cannot give a certain answer.
    Unknown,
}

/// The configuration of a virtual server from one observation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VirtualReadback {
    /// The address, with the route domain and port if they are configured.
    pub destination: Destination,
    /// The full path of the default pool, if there is one.
    pub pool: Option<ObjectPath>,
    /// The full paths of the iRules, in order.
    pub rules: Vec<ObjectPath>,
}

/// A member of an LTM pool. `endpoint` is `None` if its address is not known.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PoolMember {
    pub name: String,
    pub endpoint: Option<Destination>,
}

/// The members and monitor policy of a pool from one observation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PoolReadback {
    /// The members, in the order that the driver gives.
    pub members: Vec<PoolMember>,
    /// The monitor policy, with full paths.
    pub monitor_policy: MonitorPolicy,
}

/// The timing of a monitor from one observation.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub struct MonitorTiming {
    /// The time between probes, in seconds.
    pub interval: u64,
    /// The time after which the monitor fails, in seconds.
    pub timeout: u64,
}

/// Typed LTM reads for one configuration authority, through one session.
#[derive(Clone, Copy, Debug)]
pub struct LtmReader<'a> {
    session: &'a ReadSession,
    authority: &'a str,
}

impl<'a> LtmReader<'a> {
    pub(super) fn new(session: &'a ReadSession, authority: &'a str) -> Self {
        Self { session, authority }
    }

    /// Reads the address, with its route domain and port.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn virtual_destination(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<Destination>, ReadError> {
        self.property(Kind::Virtual, path, "destination", |raw: String| {
            destination(&raw)
        })
    }

    /// Reads the full path of the default pool, if there is one.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn virtual_pool(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<Option<ObjectPath>>, ReadError> {
        self.property(Kind::Virtual, path, "pool", |raw: Option<String>| {
            raw.map(|reference| linked_path(path, &reference))
                .transpose()
        })
    }

    /// Reads the full paths of the iRules, in order.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn virtual_rules(&self, path: &ObjectPath) -> Result<LtmRead<Vec<ObjectPath>>, ReadError> {
        self.property(Kind::Virtual, path, "rule_paths", |paths: Vec<String>| {
            linked_paths(path, &paths)
        })
    }

    /// Reads the address, default pool and ordered iRules in one observation.
    ///
    /// The result is [`LtmRead::Unknown`] if the driver cannot give all three.
    ///
    /// # Errors
    /// Returns an error if the driver fails or a value is not valid.
    pub fn virtual_configuration(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<VirtualReadback>, ReadError> {
        self.read(
            Kind::Virtual,
            path,
            &json!({"destination":null, "pool":null, "rule_paths":null}),
            |value| {
                let wire: VirtualProjection = decode(value)?;
                Ok(VirtualReadback {
                    destination: destination(&wire.destination)?,
                    pool: wire
                        .pool
                        .as_deref()
                        .map(|name| linked_path(path, name))
                        .transpose()?,
                    rules: linked_paths(path, &wire.rule_paths)?,
                })
            },
        )
    }

    /// Reads the names of the pool members, and their endpoints if they are
    /// known.
    ///
    /// The archive and tmsh drivers return an empty list only for a members
    /// block that is present and empty. If the block is missing or not clear,
    /// the result is [`LtmRead::Unknown`]. The REST driver makes sure that all
    /// pages are there.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn pool_members(&self, path: &ObjectPath) -> Result<LtmRead<Vec<PoolMember>>, ReadError> {
        self.property(Kind::Pool, path, "member_endpoints", pool_members)
    }

    /// Reads the members and monitor policy of a pool in one observation.
    ///
    /// The REST driver reads the policy and the pool generation before and
    /// after the members. The result is [`LtmRead::Unknown`] if the driver
    /// cannot give the two fields.
    ///
    /// # Errors
    /// Returns an error if the driver fails or a value is not valid.
    pub fn pool_configuration(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<PoolReadback>, ReadError> {
        self.read(
            Kind::Pool,
            path,
            &json!({"member_endpoints":null, "monitor_policy":null}),
            |value| {
                let wire: PoolProjection = decode(value)?;
                Ok(PoolReadback {
                    members: pool_members(wire.member_endpoints)?,
                    monitor_policy: wire.monitor_policy.into_policy(path)?,
                })
            },
        )
    }

    /// Reads the monitor policy of a pool, with full paths.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn pool_monitor_policy(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<MonitorPolicy>, ReadError> {
        self.property(
            Kind::Pool,
            path,
            "monitor_policy",
            |wire: PolicyProjection| wire.into_policy(path),
        )
    }

    /// Reads the Tcl source of an iRule.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn rule_source(&self, path: &ObjectPath) -> Result<LtmRead<String>, ReadError> {
        self.property(Kind::Rule, path, "source", Ok)
    }

    /// Reads the native type of a monitor, if the driver can give it.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn monitor_kind(&self, path: &ObjectPath) -> Result<LtmRead<String>, ReadError> {
        self.property(Kind::Monitor, path, "type", Ok)
    }

    /// Reads the interval and timeout of a monitor in one observation.
    ///
    /// The REST and tmsh drivers support only TCP monitors. The archive driver
    /// uses the fields in the configuration.
    ///
    /// # Errors
    /// Returns an error if the driver fails or a value is not valid.
    pub fn monitor_timing(&self, path: &ObjectPath) -> Result<LtmRead<MonitorTiming>, ReadError> {
        self.read(
            Kind::Monitor,
            path,
            &json!({"interval":null, "timeout":null}),
            decode,
        )
    }

    /// Reads the interval of a monitor, in seconds.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn monitor_interval(&self, path: &ObjectPath) -> Result<LtmRead<u64>, ReadError> {
        self.property(Kind::Monitor, path, "interval", Ok)
    }

    /// Reads the timeout of a monitor, in seconds.
    ///
    /// # Errors
    /// Returns an error if the driver fails or the value is not valid.
    pub fn monitor_timeout(&self, path: &ObjectPath) -> Result<LtmRead<u64>, ReadError> {
        self.property(Kind::Monitor, path, "timeout", Ok)
    }

    fn property<T, Wire: DeserializeOwned>(
        &self,
        kind: Kind,
        path: &ObjectPath,
        field: &str,
        convert: impl FnOnce(Wire) -> Result<T, ReadError>,
    ) -> Result<LtmRead<T>, ReadError> {
        self.read(kind, path, &json!({field: null}), |mut value| {
            let field = value
                .as_object_mut()
                .and_then(|object| object.remove(field))
                .ok_or_else(|| {
                    ReadError::invalid(LTM_READ, format!("the read of {path} omitted {field}"))
                })?;
            convert(decode(field)?)
        })
    }

    fn read<T>(
        &self,
        kind: Kind,
        path: &ObjectPath,
        fields: &Value,
        convert: impl FnOnce(Value) -> Result<T, ReadError>,
    ) -> Result<LtmRead<T>, ReadError> {
        let name = path.to_string();
        ObjectPath::parse_qualified(&name)
            .map_err(|error| ReadError::invalid("object path", error))?;
        let id = ObjectId {
            authority: self.authority.into(),
            partition: path.partition().short_name().into(),
            kind,
            name,
        };
        Ok(match self.session.observe(None, &id, fields)? {
            Observation::Present {
                revision, value, ..
            } => LtmRead::Present {
                revision,
                value: convert(value)?,
            },
            Observation::Unknown => LtmRead::Unknown,
            Observation::Absent => LtmRead::Absent { revision: None },
            Observation::VersionedAbsent { revision } => LtmRead::Absent {
                revision: Some(revision),
            },
        })
    }
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, ReadError> {
    serde_json::from_value(value).map_err(|error| ReadError::invalid(LTM_READ, error))
}

fn destination(text: &str) -> Result<Destination, ReadError> {
    Destination::parse(text).map_err(|error| ReadError::invalid("address", error))
}

fn linked_path(owner: &ObjectPath, reference: &str) -> Result<ObjectPath, ReadError> {
    owner
        .qualify_reference(reference)
        .map_err(|error| ReadError::invalid("object path", error))
}

fn linked_paths(owner: &ObjectPath, paths: &[String]) -> Result<Vec<ObjectPath>, ReadError> {
    paths.iter().map(|path| linked_path(owner, path)).collect()
}

fn pool_members(rows: Vec<MemberProjection>) -> Result<Vec<PoolMember>, ReadError> {
    rows.into_iter()
        .map(|row| {
            Ok(PoolMember {
                name: row.name,
                endpoint: row.endpoint.as_deref().map(destination).transpose()?,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct VirtualProjection {
    destination: String,
    pool: Option<String>,
    rule_paths: Vec<String>,
}

#[derive(Deserialize)]
struct PoolProjection {
    member_endpoints: Vec<MemberProjection>,
    monitor_policy: PolicyProjection,
}

#[derive(Deserialize)]
struct MemberProjection {
    name: String,
    endpoint: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum PolicyProjection {
    Inherit,
    Disabled,
    AllOf {
        monitors: Vec<String>,
    },
    AtLeast {
        minimum: usize,
        monitors: Vec<String>,
    },
}

impl PolicyProjection {
    fn into_policy(self, path: &ObjectPath) -> Result<MonitorPolicy, ReadError> {
        let qualify = |monitors: Vec<String>| {
            monitors
                .iter()
                .map(|name| linked_path(path, name))
                .collect::<Result<Vec<_>, _>>()
        };
        match self {
            Self::Inherit => Ok(MonitorPolicy::Inherit),
            Self::Disabled => Ok(MonitorPolicy::Disabled),
            Self::AllOf { monitors } if !monitors.is_empty() => {
                Ok(MonitorPolicy::AllOf(qualify(monitors)?))
            }
            Self::AtLeast { minimum, monitors } if (1..=monitors.len()).contains(&minimum) => {
                Ok(MonitorPolicy::AtLeast {
                    minimum,
                    monitors: qualify(monitors)?,
                })
            }
            _ => Err(ReadError::invalid(LTM_READ, MonitorPolicyError)),
        }
    }
}

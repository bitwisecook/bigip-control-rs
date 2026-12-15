// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed LTM observations from a managed read session.

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tcl_bigip::value::{Destination, ObjectPath};

use crate::lifecycle::{Kind, ObjectId, Observation};

use super::{MonitorPolicy, ReadError, ReadSession};

/// The state and revision established by one typed read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LtmRead<T> {
    /// The driver established the requested value.
    Present { revision: String, value: T },
    /// The driver verified absence, with a lifecycle revision when available.
    Absent { revision: Option<String> },
    /// The driver could not establish the requested property.
    Unknown,
}

/// Virtual-server configuration established by one managed observation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VirtualConfiguration {
    /// Listener endpoint, including its route domain and port when configured.
    pub destination: Destination,
    /// Qualified default pool path, if configured.
    pub pool: Option<ObjectPath>,
    /// Qualified iRule paths in configured attachment order.
    pub rules: Vec<ObjectPath>,
}

/// A named member of an LTM pool. Its address can be unresolved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PoolMember {
    pub name: String,
    pub endpoint: Option<Destination>,
}

/// Pool membership and monitor policy from a single managed observation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PoolConfiguration {
    /// Configured members in the order reported by the driver.
    pub members: Vec<PoolMember>,
    /// Configured monitor policy with qualified references.
    pub monitor_policy: MonitorPolicy,
}

/// Configured monitor probe timing from one observation.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub struct MonitorTiming {
    /// Probe interval in seconds.
    pub interval: u64,
    /// Failure timeout in seconds.
    pub timeout: u64,
}

/// Typed LTM reads for a configuration authority through one session.
pub struct LtmReader<'a> {
    session: &'a ReadSession,
    authority: &'a str,
}

impl<'a> LtmReader<'a> {
    pub(super) fn new(session: &'a ReadSession, authority: &'a str) -> Self {
        Self { session, authority }
    }

    /// Read the listener address, including any route domain and port.
    pub fn virtual_destination(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<Destination>, ReadError> {
        self.property(Kind::Virtual, path, "destination", |raw: String| {
            destination(&raw)
        })
    }

    /// Read the qualified default pool, if configured.
    pub fn virtual_pool(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<Option<ObjectPath>>, ReadError> {
        self.property(Kind::Virtual, path, "pool", |raw: Option<String>| {
            raw.map(|reference| linked_path(path, &reference))
                .transpose()
        })
    }

    /// Read qualified iRule attachments in their configured order.
    pub fn virtual_rules(&self, path: &ObjectPath) -> Result<LtmRead<Vec<ObjectPath>>, ReadError> {
        self.property(Kind::Virtual, path, "rule_paths", |paths: Vec<String>| {
            linked_paths(path, &paths)
        })
    }

    /// Read the listener, default pool and ordered iRule links together.
    ///
    /// The result is unknown if the driver cannot establish every field.
    ///
    /// # Errors
    /// Reports driver failures and invalid projections.
    pub fn virtual_configuration(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<VirtualConfiguration>, ReadError> {
        self.read(
            Kind::Virtual,
            path,
            &json!({"destination":null, "pool":null, "rule_paths":null}),
            |value| {
                let wire: VirtualProjection = decode(value)?;
                Ok(VirtualConfiguration {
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

    /// Read the names and resolvable endpoints of configured pool members.
    ///
    /// The archive and tmsh drivers report an empty list for an explicit
    /// empty members block. An omitted or ambiguous block returns
    /// [`LtmRead::Unknown`]. The REST driver verifies collection pagination.
    pub fn pool_members(&self, path: &ObjectPath) -> Result<LtmRead<Vec<PoolMember>>, ReadError> {
        self.property(Kind::Pool, path, "member_endpoints", pool_members)
    }

    /// Read the pool's members and monitor policy together.
    ///
    /// The REST driver verifies the policy and pool generation around the
    /// paged members read. Returns [`LtmRead::Unknown`] if the driver cannot
    /// establish both fields. The result is a read-only observation.
    ///
    /// # Errors
    /// Reports driver failures and invalid projections.
    pub fn pool_configuration(
        &self,
        path: &ObjectPath,
    ) -> Result<LtmRead<PoolConfiguration>, ReadError> {
        self.read(
            Kind::Pool,
            path,
            &json!({"member_endpoints":null, "monitor_policy":null}),
            |value| {
                let wire: PoolProjection = decode(value)?;
                Ok(PoolConfiguration {
                    members: pool_members(wire.member_endpoints)?,
                    monitor_policy: wire.monitor_policy.into_policy(path)?,
                })
            },
        )
    }

    /// Read the pool's structured monitor policy with qualified monitor paths.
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

    /// Read an iRule's Tcl source.
    pub fn rule_source(&self, path: &ObjectPath) -> Result<LtmRead<String>, ReadError> {
        self.property(Kind::Rule, path, "source", Ok)
    }

    /// Read the confirmed native monitor type, where the driver can establish it.
    pub fn monitor_kind(&self, path: &ObjectPath) -> Result<LtmRead<String>, ReadError> {
        self.property(Kind::Monitor, path, "type", Ok)
    }

    /// Read the monitor's configured interval and timeout in one observation.
    ///
    /// The REST and tmsh drivers support TCP monitors. The archive driver
    /// uses the fields recorded in the supplied configuration.
    ///
    /// # Errors
    /// Reports driver failures and invalid projections.
    pub fn monitor_timing(&self, path: &ObjectPath) -> Result<LtmRead<MonitorTiming>, ReadError> {
        self.read(
            Kind::Monitor,
            path,
            &json!({"interval":null, "timeout":null}),
            decode,
        )
    }

    /// Read the monitor's configured interval in seconds.
    pub fn monitor_interval(&self, path: &ObjectPath) -> Result<LtmRead<u64>, ReadError> {
        self.property(Kind::Monitor, path, "interval", Ok)
    }

    /// Read the monitor's configured timeout in seconds.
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
                .ok_or_else(|| ReadError::Driver(format!("read of {path} omitted {field}")))?;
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
        ObjectPath::parse_qualified(&name).map_err(|error| ReadError::Driver(error.to_string()))?;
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
    serde_json::from_value(value)
        .map_err(|error| ReadError::Driver(format!("invalid LTM projection: {error}")))
}

fn destination(text: &str) -> Result<Destination, ReadError> {
    Destination::parse(text).map_err(|error| ReadError::Driver(error.to_string()))
}

fn linked_path(owner: &ObjectPath, reference: &str) -> Result<ObjectPath, ReadError> {
    let path = if reference.starts_with('/') {
        ObjectPath::parse_qualified(reference)
    } else {
        ObjectPath::parse_qualified(&format!("{}/{reference}", owner.folder))
    };
    path.map_err(|error| ReadError::Driver(error.to_string()))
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
            _ => Err(ReadError::Driver("invalid LTM monitor policy".into())),
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Managed responses of the native iControl REST driver.

use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use std::collections::BTreeSet;

use bigip_conf_tree::value::{Address, Endpoint, ObjectPath, Port};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{
    api::{self, Collection, DeviceIdentity, ObjectRequest},
    appliance::Appliance,
    http::{HeaderMap, Method, Response},
    routes::{EndpointPath, PathError, RouteCatalogue, bind_catalogued},
    transport::Transport,
};

use super::{MonitorPolicy, ReadError};

/// The form that the response from an endpoint must have.
#[derive(Clone, Copy, Debug)]
pub enum ReadShape<'a> {
    /// One object, with this native kind and full path.
    Object {
        kind: &'a str,
        full_path: &'a str,
        projected: bool,
    },
    /// All pages of a collection, with correct counts and links to the same
    /// origin.
    Collection { kind: &'a str },
    /// One page of a collection. The result can be incomplete.
    CollectionPage { kind: &'a str },
    /// Statistics of this native kind, with entries.
    Statistics { kind: &'a str },
    /// Any other JSON document of this native kind.
    Document { kind: &'a str },
}

#[derive(Debug)]
pub struct EndpointRead {
    pub device: DeviceIdentity,
    pub value: ReadValue,
}

#[derive(Debug)]
pub enum ReadValue {
    Document(Response<Value>),
    Collection(Collection),
}

impl<T: Transport> Appliance<T> {
    /// Reads the monitor policy of a pool. Returns `None` if it is not known.
    ///
    /// A response can leave out the monitor field. The catalogue says for which
    /// builds that means a disabled policy. For other builds the policy is not
    /// known.
    ///
    /// # Errors
    /// Returns an error if the route, the response or the monitor expression is
    /// not valid.
    pub fn pool_monitor_policy(&self, name: &str) -> Result<Option<MonitorPolicy>, ReadError> {
        let (_, policy) = self.read_pool_monitor(name)?;
        Ok(policy)
    }

    pub(super) fn observe_pool(
        &self,
        writer: &str,
        id: &ObjectId,
        fields: &Value,
    ) -> Result<Observation, ReadError> {
        self.check_target(writer, id)?;
        let Some(fields) = fields.as_object().filter(|fields| {
            !fields.is_empty()
                && fields.keys().all(|field| {
                    matches!(
                        field.as_str(),
                        "members" | "member_endpoints" | "monitor_policy"
                    )
                })
        }) else {
            return Ok(Observation::Unknown);
        };
        let monitor = if fields.contains_key("monitor_policy") {
            let (Some(revision), Some(policy)) = self.read_pool_monitor(&id.name)? else {
                return Ok(Observation::Unknown);
            };
            Some((revision, policy))
        } else {
            None
        };
        let (revision, value) =
            if fields.contains_key("members") || fields.contains_key("member_endpoints") {
                let Some(PoolMemberRead {
                    mut revision,
                    mut value,
                }) = self.read_pool_members(&id.name, fields)?
                else {
                    return Ok(Observation::Unknown);
                };
                if let Some((initial_revision, initial_policy)) = monitor {
                    let (revision_after, policy_after) = self.read_pool_monitor(&id.name)?;
                    if revision_after.as_ref() != Some(&initial_revision)
                        || policy_after.as_ref() != Some(&initial_policy)
                    {
                        return Ok(Observation::Unknown);
                    }
                    revision = format!("{initial_revision}/{revision}");
                    value.insert("monitor_policy".into(), initial_policy.projection());
                }
                (revision, Value::Object(value))
            } else if let Some((revision, policy)) = monitor {
                (revision, json!({"monitor_policy":policy.projection()}))
            } else {
                return Ok(Observation::Unknown);
            };
        Ok(Observation::Present {
            revision,
            owner: None,
            value,
            restorable: false,
        })
    }

    fn read_pool_members(
        &self,
        name: &str,
        fields: &Map<String, Value>,
    ) -> Result<Option<PoolMemberRead>, ReadError> {
        let endpoint = bind_catalogued("/mgmt/tm/ltm/pool/{resource-id}/members", &[name])?;
        let result = self.read_endpoint(
            &endpoint,
            ReadShape::Collection {
                kind: "tm:ltm:pool:members:memberscollectionstate",
            },
        )?;
        let ReadValue::Collection(collection) = result.value else {
            return Ok(None);
        };
        let Some(members) = collection
            .items
            .iter()
            .map(member_projection)
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(None);
        };
        let names = members
            .iter()
            .map(|member| &member.name)
            .collect::<BTreeSet<_>>();
        if names.len() != members.len() {
            return Ok(None);
        }
        let mut projection = Map::new();
        if fields.contains_key("members") {
            let Some(paths) = members
                .iter()
                .map(|member| Endpoint::parse(&member.name).ok())
                .collect::<Option<Vec<_>>>()
            else {
                return Ok(None);
            };
            projection.insert("members".into(), json!(paths));
        }
        let digest = hex::encode(Sha256::digest(
            serde_json::to_vec(&members)
                .map_err(|error| ReadError::invalid("pool members", error))?,
        ));
        if fields.contains_key("member_endpoints") {
            projection.insert("member_endpoints".into(), json!(members));
        }
        Ok(Some(PoolMemberRead {
            revision: result.device.revision(digest),
            value: projection,
        }))
    }

    fn read_pool_monitor(
        &self,
        name: &str,
    ) -> Result<(Option<String>, Option<MonitorPolicy>), ReadError> {
        let route = RouteCatalogue::v21()
            .endpoint("/mgmt/tm/ltm/pool/{resource-id}")
            .ok_or(PathError::UnknownRoute)?;
        let endpoint = route.bind(&[name])?;
        let result = self.read_endpoint(
            &endpoint,
            ReadShape::Object {
                kind: "tm:ltm:pool:poolstate",
                full_path: name,
                projected: false,
            },
        )?;
        let ReadValue::Document(response) = result.value else {
            return Err(api::Error::response("expected a pool object").into());
        };
        let revision = response.body()["generation"]
            .as_u64()
            .map(|generation| result.device.revision(generation));
        let policy = match response.body().get("monitor") {
            Some(Value::String(expression)) => expression
                .parse()
                .map(Some)
                .map_err(|error| ReadError::invalid("pool monitor", error)),
            None if route.read_semantics.iter().any(|rule| {
                rule.field == "monitor"
                    && rule.missing == "disabled"
                    && rule.release == result.device.version
                    && rule.build == result.device.build
            }) =>
            {
                Ok(Some(MonitorPolicy::Disabled))
            }
            None => Ok(None),
            Some(_) => Err(ReadError::invalid("pool monitor", "expected a string")),
        }?;
        Ok((revision, policy))
    }

    pub(super) fn observe_ltm_fields(
        &self,
        writer: &str,
        id: &ObjectId,
        fields: &Value,
    ) -> Result<Observation, ReadError> {
        self.check_target(writer, id)?;
        let (template, kind, supported): (_, _, &[_]) = match id.kind {
            Kind::Monitor => (
                "/mgmt/tm/ltm/monitor/tcp/{resource-id}",
                "tm:ltm:monitor:tcp:tcpstate",
                &["interval", "timeout"],
            ),
            Kind::Virtual => (
                "/mgmt/tm/ltm/virtual/{resource-id}",
                "tm:ltm:virtual:virtualstate",
                &["destination", "pool", "rules"],
            ),
            _ => return Ok(Observation::Unknown),
        };
        let Some(fields) = fields.as_object() else {
            return Ok(Observation::Unknown);
        };
        if !fields.keys().all(|key| supported.contains(&key.as_str())) {
            return Ok(Observation::Unknown);
        }
        let select = ["fullPath", "generation"]
            .into_iter()
            .chain(fields.keys().map(String::as_str))
            .collect::<Vec<_>>()
            .join(",");
        let endpoint = bind_catalogued(template, &[&id.name])?.with_query(&[("$select", &select)]);
        let result = self.read_endpoint(
            &endpoint,
            ReadShape::Object {
                kind,
                full_path: &id.name,
                projected: true,
            },
        )?;
        let ReadValue::Document(response) = result.value else {
            return Ok(Observation::Unknown);
        };
        let no_rules = json!([]);
        let value: Option<Map<_, _>> = fields
            .keys()
            .map(|field| {
                let raw = response.body().get(field);
                // REST omits the pool and the iRules of a virtual server that
                // has none.
                let raw = match field.as_str() {
                    "pool" => raw.unwrap_or(&Value::Null),
                    "rules" => raw.unwrap_or(&no_rules),
                    _ => raw?,
                };
                let value = match field.as_str() {
                    "destination" => json!(Endpoint::parse(raw.as_str()?).ok()?),
                    "pool" if raw.is_null() || matches!(raw.as_str(), Some("none" | "")) => {
                        Value::Null
                    }
                    "pool" => json!(ObjectPath::parse_qualified(raw.as_str()?).ok()?.to_string()),
                    "rules"
                        if raw.as_array()?.iter().all(|rule| {
                            rule.as_str()
                                .is_some_and(|path| ObjectPath::parse_qualified(path).is_ok())
                        }) =>
                    {
                        raw.clone()
                    }
                    "interval" | "timeout" => json!(raw.as_u64()?),
                    _ => return None,
                };
                Some((field.clone(), value))
            })
            .collect();
        let Some(generation) = response.body()["generation"].as_u64() else {
            return Ok(Observation::Unknown);
        };
        Ok(
            value.map_or(Observation::Unknown, |value| Observation::Present {
                revision: result.device.revision(generation),
                owner: None,
                value: Value::Object(value),
                restorable: false,
            }),
        )
    }

    /// Reads a catalogued endpoint and makes sure that the response has the
    /// given form.
    ///
    /// # Errors
    /// Returns a REST error, or an error if the appliance changed.
    pub fn read_endpoint(
        &self,
        endpoint: &EndpointPath,
        shape: ReadShape<'_>,
    ) -> Result<EndpointRead, ReadError> {
        let path = endpoint.as_str();
        let api = self.api();
        let (device, value) = self.on_same_device(path, || {
            match shape {
                ReadShape::Object {
                    kind,
                    full_path,
                    projected,
                } => api
                    .object(ObjectRequest {
                        method: Method::GET,
                        path,
                        payload: None,
                        kind,
                        full_path: Some(full_path),
                        projected,
                    })
                    .map(ReadValue::Document),
                ReadShape::Collection { kind } => {
                    api.collection(path, kind).map(ReadValue::Collection)
                }
                ReadShape::CollectionPage { kind }
                | ReadShape::Statistics { kind }
                | ReadShape::Document { kind } => api
                    .json(Method::GET, path, None, HeaderMap::new(), |value| {
                        let shape_matches = match shape {
                            ReadShape::CollectionPage { .. } => value["items"].is_array(),
                            ReadShape::Statistics { .. } => value["entries"].is_object(),
                            _ => true,
                        };
                        shape_matches && value["kind"] == kind
                    })
                    .map(ReadValue::Document),
            }
            .map_err(ReadError::from)
        })?;
        Ok(EndpointRead { device, value })
    }
}

struct PoolMemberRead {
    revision: String,
    value: Map<String, Value>,
}

#[derive(Serialize)]
struct MemberProjection {
    name: String,
    endpoint: Option<Endpoint>,
}

fn member_projection(row: &Value) -> Option<MemberProjection> {
    let name = row.get("fullPath")?.as_str()?;
    if name.trim() != name || !name.starts_with('/') {
        return None;
    }
    let named = Endpoint::parse(name).ok();
    // The name of a member can also be a node name and a service.
    let (folder, port, route_domain) = if let Some(host) = &named {
        (host.folder.clone()?, host.port, host.route_domain.clone())
    } else {
        let (node, service) = name.rsplit_once(':')?;
        let path = ObjectPath::parse_qualified(node).ok()?;
        (path.folder, Some(Port::try_parse(service)?.port), None)
    };
    let resolved = row
        .get("address")
        .and_then(Value::as_str)
        .and_then(|address| Endpoint::parse(address).ok())
        .filter(|host| {
            host.folder.is_none() && host.port.is_none() && matches!(host.address, Address::Ip(_))
        });
    let endpoint = if let Some(mut host) = resolved {
        host.folder = Some(folder);
        host.port = port;
        host.route_domain = host.route_domain.or(route_domain);
        Some(host)
    } else {
        named.filter(|host| matches!(host.address, Address::Ip(_)))
    };
    Some(MemberProjection {
        name: name.into(),
        endpoint,
    })
}

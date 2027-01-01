// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Consul v1 service health for a pinned, default-partition scope.

use std::{collections::BTreeSet, net::IpAddr};

use serde::Deserialize;
use serde_json::Value;

use super::{
    Entity, Health, Lifecycle, Page, Profile, Query, Reader, Row, Socket, SourceError, Visibility,
};
use crate::{contracts::ReadQuestion, definitions::Digest, inventory::Time};

/// The exact authorised Consul deployment, datacentre and service.
#[derive(Debug)]
pub struct Request<'a> {
    pub instance: &'a str,
    pub datacentre: &'a str,
    pub service: &'a str,
}

/// Native service health results and the scoped consistency and ACL evidence.
#[derive(Debug)]
pub struct Observation {
    pub members: Value,
    pub index: u64,
    pub visibility: Visibility,
    pub valid_until: Time,
}

/// One bounded read of the Consul `/v1/health/service` operation.
pub trait Client {
    /// Read all registered service instances through one authorised route.
    ///
    /// # Errors
    /// Scope or permissions are missing, or coverage is unavailable.
    fn observe(&mut self, request: &Request<'_>) -> Result<Observation, SourceError>;
}

/// Consul v1 service health using its default namespace and partition.
#[derive(Debug)]
pub struct ConsulHealth<C> {
    client: C,
}

impl<C> ConsulHealth<C> {
    /// Use the client qualified for the selected source.
    #[must_use]
    pub const fn new(client: C) -> Self {
        Self { client }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    space: String,
    #[serde(default)]
    tags: BTreeSet<String>,
    #[serde(default)]
    allow_node_address: bool,
}

impl<C: Client> Reader for ConsulHealth<C> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let scope = &question.binding().scope;
        let required = |key| {
            scope
                .get(key)
                .map(String::as_str)
                .filter(|value| !value.is_empty())
                .ok_or(SourceError::Denied)
        };
        let request = Request {
            instance: required("instance")?,
            datacentre: required("datacentre")?,
            service: required("service")?,
        };
        let selector: Selector =
            serde_json::from_value(query.selector.clone()).map_err(|_| SourceError::Unsupported)?;
        if query.profile != Profile::Consul
            || query.scope != *scope
            || next.is_some()
            || !query.spaces.contains_key(&selector.space)
            || ["partition", "namespace"]
                .iter()
                .any(|part| scope.get(*part).is_some_and(|value| value != "default"))
        {
            return Err(SourceError::Denied);
        }
        let observation = self.client.observe(&request)?;
        if observation.index == 0 {
            return Err(SourceError::Unsupported);
        }
        let entries = observation
            .members
            .as_array()
            .filter(|entries| entries.len() <= max_rows)
            .ok_or(SourceError::Unsupported)?;
        let mut rows = Vec::new();
        for entry in entries {
            let entry: Entry =
                serde_json::from_value(entry.clone()).map_err(|_| SourceError::Unsupported)?;
            check_entry(&request, &entry)?;
            if selector.tags.is_empty()
                || entry
                    .service
                    .tags
                    .as_ref()
                    .is_some_and(|tags| selector.tags.is_subset(tags))
            {
                rows.push(project(entry, query, &selector, observation.index)?);
            }
        }
        Ok(Page {
            source: question.binding().source.clone(),
            pin: question.binding().pin.clone(),
            scope: scope.clone(),
            query: identity,
            generation: observation.index.to_string(),
            visibility: observation.visibility,
            valid_until: observation.valid_until,
            next: None,
            rows,
        })
    }
}

fn check_entry(request: &Request<'_>, entry: &Entry) -> Result<(), SourceError> {
    let service = &entry.service;
    if entry.node.datacenter != request.datacentre
        || service.name != request.service
        || !default_scope(&service.namespace)
        || !default_scope(&service.partition)
        || !default_scope(&entry.node.partition)
        || !service.peer_name.is_empty()
    {
        return Err(SourceError::Denied);
    }
    if entry.node.id.is_empty()
        || service.id.is_empty()
        || service.create_index == 0
        || !service.kind.is_empty()
        || !service.socket_path.is_empty()
        || !service.ports.is_empty()
    {
        return Err(SourceError::Unsupported);
    }
    Ok(())
}
fn project(
    entry: Entry,
    query: &Query,
    selector: &Selector,
    index: u64,
) -> Result<Row, SourceError> {
    let service = entry.service;
    let address: IpAddr = if service.address.is_empty() && selector.allow_node_address {
        &entry.node.address
    } else {
        &service.address
    }
    .parse()
    .map_err(|_| SourceError::Unsupported)?;
    let health = if entry
        .checks
        .iter()
        .any(|check| matches!(check.status.as_str(), "warning" | "critical"))
    {
        Health::Unhealthy
    } else if entry.checks.iter().all(|check| check.status == "passing")
        && entry
            .checks
            .iter()
            .any(|check| check.service_id == service.id)
    {
        Health::Ready
    } else {
        Health::Unknown
    };
    let id = Digest::of("estate.consul-service", &(&entry.node.id, &service.id))
        .map_err(|_| SourceError::Unsupported)?
        .to_string();
    Ok(Row {
        entity: Entity {
            id: id.clone(),
            incarnation: service.create_index.to_string(),
            attachment: entry.node.id,
        },
        socket: Socket {
            space: selector.space.clone(),
            route_domain: query.spaces[&selector.space].route_domain,
            address,
            port: service.port,
            transport: query.transport,
        },
        health,
        lifecycle: Lifecycle::Serving,
        site: query.scope.get("site").cloned(),
        zone: None,
        priority: None,
        weight: None,
        evidence: format!("{id}@{index}"),
    })
}

fn default_scope(value: &str) -> bool {
    value.is_empty() || value == "default"
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Entry {
    node: Node,
    service: Service,
    checks: Vec<Check>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Node {
    #[serde(rename = "ID")]
    id: String,
    datacenter: String,
    address: String,
    #[serde(default)]
    partition: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Service {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "Service")]
    name: String,
    address: String,
    port: u16,
    create_index: u64,
    #[serde(default)]
    tags: Option<BTreeSet<String>>,
    #[serde(default)]
    namespace: String,
    #[serde(default)]
    partition: String,
    #[serde(default)]
    peer_name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    socket_path: String,
    #[serde(default)]
    ports: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Check {
    #[serde(rename = "ServiceID")]
    service_id: String,
    status: String,
}

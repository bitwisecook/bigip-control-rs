// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Kubernetes discovery/v1 `EndpointSlices` with explicit scope and list coverage.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use serde::Deserialize;
use serde_json::Value;

use super::{
    Entity, Family, Health, Lifecycle, Page, Profile, Query, Reader, Row, Socket, SourceError,
    Transport, Visibility,
};
use crate::{contracts::ReadQuestion, definitions::Digest, inventory::Time};

/// One pinned Service name, named port and set of permitted slice managers.
/// The query scope supplies the cluster, namespace and exact Service UID.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub service: String,
    pub port_name: String,
    pub managers: BTreeSet<String>,
    pub space: String,
}

/// One qualified query to the selected cluster and namespace.
#[derive(Debug)]
pub struct Request<'a> {
    pub cluster: &'a str,
    pub namespace: &'a str,
    pub service: &'a str,
    pub service_uid: &'a str,
    pub next: Option<&'a str>,
}

/// A client retrieves the Service and slices through one accredited route. It
/// may use a namespace-scoped API identity. It must list by service-name without
/// an additional filter that hides slices unless it reports filtered coverage.
/// A 410 response is a coverage gap and may not start a new list for this read.
pub trait Client {
    /// Get the pinned Service by name and read one matching `EndpointSliceList`.
    ///
    /// # Errors
    /// Inaccessible or expired snapshot, transport error, or unsupported query.
    fn page(&mut self, request: &Request<'_>) -> Result<Observation, SourceError>;
}

/// Native JSON from core/v1 and discovery.k8s.io/v1 with visibility evidence
/// from the bound API client. Tokens stay within this client and selection.
#[derive(Debug)]
pub struct Observation {
    pub service: Value,
    pub slices: Value,
    pub visibility: Visibility,
    pub valid_until: Time,
}

#[derive(Debug)]
pub struct EndpointSlices<C> {
    cluster: String,
    client: C,
}

impl<C> EndpointSlices<C> {
    /// Use the client qualified for the immutable identity of one cluster.
    #[must_use]
    pub const fn new(cluster: String, client: C) -> Self {
        Self { cluster, client }
    }
}

impl<C: Client> Reader for EndpointSlices<C> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let selector: Selection = decode(query.selector.clone())?;
        let scope = &question.binding().scope;
        let request = Request {
            cluster: required(scope, "cluster")?,
            namespace: required(scope, "namespace")?,
            service: &selector.service,
            service_uid: required(scope, "service-uid")?,
            next,
        };
        if query.profile != Profile::EndpointSlice
            || query.scope != *scope
            || request.cluster != self.cluster
            || !label(request.service)
            || !label(request.namespace)
            || !label(&selector.port_name)
            || selector.managers.is_empty()
            || !query.spaces.contains_key(&selector.space)
        {
            return Err(SourceError::Denied);
        }
        let observation = self.client.page(&request)?;
        let service: Service = decode(observation.service)?;
        if service.api_version != "v1"
            || service.kind != "Service"
            || service.metadata.name != request.service
            || service.metadata.namespace != request.namespace
            || service.metadata.uid != request.service_uid
            || service.metadata.resource_version.is_empty()
        {
            return Err(SourceError::Denied);
        }
        let list: List = decode(observation.slices)?;
        if list.api_version != "discovery.k8s.io/v1"
            || list.kind != "EndpointSliceList"
            || list.metadata.resource_version.is_empty()
        {
            return Err(SourceError::Unsupported);
        }
        let generation = fingerprint(
            "estate.kubernetes-endpoints",
            &(
                request.service_uid,
                &service.metadata.resource_version,
                &list.metadata.resource_version,
            ),
        )?;
        let mut rows = Vec::new();
        for slice in list.items {
            if selected_slice(&slice, &request, &selector, query.family)? {
                project(
                    &mut rows,
                    slice,
                    &selector,
                    query,
                    service.spec.publish_not_ready_addresses,
                    max_rows,
                )?;
            }
        }
        Ok(Page {
            source: question.binding().source.clone(),
            pin: question.binding().pin.clone(),
            scope: scope.clone(),
            query: identity,
            generation,
            visibility: observation.visibility,
            valid_until: observation.valid_until,
            next: list.metadata.continuation.filter(|token| !token.is_empty()),
            rows,
        })
    }
}

fn selected_slice(
    slice: &Slice,
    request: &Request<'_>,
    selector: &Selection,
    family: Family,
) -> Result<bool, SourceError> {
    let metadata = &slice.metadata;
    if metadata.uid.is_empty()
        || metadata.resource_version.is_empty()
        || metadata.namespace != request.namespace
        || required(&metadata.labels, "kubernetes.io/service-name")? != request.service
        || !selector.managers.contains(required(
            &metadata.labels,
            "endpointslice.kubernetes.io/managed-by",
        )?)
        || metadata
            .owners
            .iter()
            .filter(|owner| owner.kind == "Service")
            .count()
            != 1
        || !metadata.owners.iter().any(|owner| {
            owner.api_version == "v1"
                && owner.kind == "Service"
                && owner.name == request.service
                && owner.uid == request.service_uid
        })
    {
        return Err(SourceError::Denied);
    }
    match slice.address_type.as_str() {
        "IPv4" => Ok(family == Family::V4),
        "IPv6" => Ok(family == Family::V6),
        _ => Err(SourceError::Unsupported),
    }
}

fn project(
    rows: &mut Vec<Row>,
    slice: Slice,
    selector: &Selection,
    query: &Query,
    publish_not_ready: bool,
    max_rows: usize,
) -> Result<(), SourceError> {
    if slice.endpoints.is_empty() {
        return Ok(());
    }
    let protocol = match query.transport {
        Transport::Tcp => "TCP",
        Transport::Udp => "UDP",
    };
    let mut ports = slice.ports.iter().filter(|port| {
        port.name.as_deref() == Some(selector.port_name.as_str())
            && port.protocol.as_deref().unwrap_or("TCP") == protocol
    });
    let port = ports
        .next()
        .and_then(|port| port.port)
        .filter(|&port| port > 0)
        .ok_or(SourceError::Unsupported)?;
    if ports.next().is_some() {
        return Err(SourceError::Unsupported);
    }
    for endpoint in slice.endpoints {
        if endpoint.addresses.is_empty() {
            return Err(SourceError::Unsupported);
        }
        let capability = if publish_not_ready {
            endpoint.conditions.serving
        } else {
            endpoint.conditions.serving.or(endpoint.conditions.ready)
        };
        for address in endpoint.addresses {
            let uid = endpoint.target.as_ref().map(|target| target.uid.as_str());
            if uid.is_some_and(str::is_empty) || rows.len() >= max_rows {
                return Err(SourceError::Unsupported);
            }
            rows.push(Row {
                entity: Entity {
                    id: uid.map_or_else(|| address.to_string(), str::to_owned),
                    incarnation: uid.unwrap_or(&slice.metadata.uid).to_owned(),
                    attachment: address.to_string(),
                },
                socket: Socket {
                    space: selector.space.clone(),
                    route_domain: query.spaces[&selector.space].route_domain,
                    address,
                    port,
                    transport: query.transport,
                },
                health: match (
                    capability,
                    endpoint.conditions.terminating,
                    endpoint.conditions.ready,
                ) {
                    (Some(false), _, _) => Health::Unhealthy,
                    (Some(true), Some(false), Some(false)) if !publish_not_ready => Health::Unknown,
                    (Some(true), Some(_), _) => Health::Ready,
                    (Some(true), None, Some(true)) if !publish_not_ready => Health::Ready,
                    _ => Health::Unknown,
                },
                lifecycle: if endpoint.conditions.terminating == Some(true) {
                    Lifecycle::Terminating
                } else {
                    Lifecycle::Serving
                },
                site: query.scope.get("site").cloned(),
                zone: endpoint.zone.clone(),
                priority: None,
                weight: None,
                evidence: format!("{}@{}", slice.metadata.uid, slice.metadata.resource_version),
            });
        }
    }
    Ok(())
}

fn required<'a>(fields: &'a BTreeMap<String, String>, name: &str) -> Result<&'a str, SourceError> {
    fields
        .get(name)
        .map(String::as_str)
        .filter(|value| !value.is_empty())
        .ok_or(SourceError::Denied)
}

fn label(value: &str) -> bool {
    let bytes = value.as_bytes();
    let alphanumeric = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    value.len() <= 63
        && bytes.first().is_some_and(alphanumeric)
        && bytes.last().is_some_and(alphanumeric)
        && bytes.iter().all(|b| alphanumeric(b) || *b == b'-')
}

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, SourceError> {
    serde_json::from_value(value).map_err(|_| SourceError::Unsupported)
}

fn fingerprint(domain: &str, value: &impl serde::Serialize) -> Result<String, SourceError> {
    Digest::of(domain, value)
        .map(|digest| digest.to_string())
        .map_err(|_| SourceError::Unsupported)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Service {
    api_version: String,
    kind: String,
    metadata: Metadata,
    spec: ServiceSpec,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServiceSpec {
    #[serde(default)]
    publish_not_ready_addresses: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    uid: String,
    namespace: String,
    name: String,
    resource_version: String,
    #[serde(default)]
    labels: BTreeMap<String, String>,
    #[serde(default, rename = "ownerReferences")]
    owners: Vec<Owner>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Owner {
    api_version: String,
    kind: String,
    name: String,
    uid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct List {
    api_version: String,
    kind: String,
    metadata: ListMetadata,
    items: Vec<Slice>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListMetadata {
    resource_version: String,
    #[serde(rename = "continue")]
    continuation: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Slice {
    address_type: String,
    metadata: Metadata,
    endpoints: Vec<Endpoint>,
    #[serde(default)]
    ports: Vec<SlicePort>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Endpoint {
    addresses: Vec<IpAddr>,
    #[serde(default)]
    conditions: Conditions,
    #[serde(rename = "targetRef")]
    target: Option<Target>,
    zone: Option<String>,
}

#[derive(Default, Deserialize)]
struct Conditions {
    ready: Option<bool>,
    serving: Option<bool>,
    terminating: Option<bool>,
}

#[derive(Deserialize)]
struct Target {
    uid: String,
}

#[derive(Deserialize)]
struct SlicePort {
    name: Option<String>,
    protocol: Option<String>,
    port: Option<u16>,
}

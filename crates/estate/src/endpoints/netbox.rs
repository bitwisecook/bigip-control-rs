// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Explicit address bindings on a device-owned `NetBox` 4.7 service.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
    num::NonZeroU64,
};

use serde::{Deserialize, Serialize};

use super::{
    Entity, Family, Health, Lifecycle, Page, Port, Profile, Query, Reader, Row, Socket,
    SourceError, Transport, Visibility,
};
use crate::{contracts::ReadQuestion, definitions::Digest, inventory::Time};

type Id = NonZeroU64;

/// One exact service, device, tenancy and address space on an approved instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Selection {
    pub instance: String,
    pub tenant: Id,
    pub site: Id,
    pub vrf: Option<Id>,
    pub device: Id,
    pub service: Id,
}

/// A read of one native object by its numeric ID. No server links are followed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Object {
    Device(Id),
    Service(Id),
    Address(Id),
    Interface(Id),
}

/// An authenticated `NetBox` route. The grant establishes visibility in the
/// selected scope, including visibility of the service's address relation.
pub trait Client {
    /// Check the exact selection before the first source request.
    /// # Errors
    /// The selection is outside the authorised grant.
    fn authorize(&self, selection: &Selection) -> Result<(Visibility, Time), SourceError>;

    /// Obtain one native details document without following links.
    /// # Errors
    /// The record is unavailable or inaccessible on the authenticated route.
    fn get(&mut self, object: Object) -> Result<Vec<u8>, SourceError>;
}

/// Resolve an explicitly selected physical-device service and its bound IPs.
/// The provider has no implicit primary-IP or interface fallback.
#[derive(Debug)]
pub struct ExplicitService<C> {
    client: C,
}

impl<C> ExplicitService<C> {
    #[must_use]
    pub const fn new(client: C) -> Self {
        Self { client }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    device: String,
    service: String,
    space: String,
}

impl<C: Client> Reader for ExplicitService<C> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let binding = question.binding();
        if query.profile != Profile::NetBox || binding.scope != query.scope || next.is_some() {
            return Err(SourceError::Denied);
        }
        let selector: Selector =
            serde_json::from_value(query.selector.clone()).map_err(|_| SourceError::Unsupported)?;
        let space = query
            .spaces
            .get(&selector.space)
            .ok_or(SourceError::Denied)?;
        let scoped = |key| binding.scope.get(key).ok_or(SourceError::Denied);
        let vrf = scoped("vrf")?;
        let selection = Selection {
            instance: scoped("instance")?.clone(),
            tenant: native_id(scoped("tenant")?)?,
            site: native_id(scoped("site")?)?,
            vrf: if vrf == "global" {
                None
            } else {
                Some(native_id(vrf)?)
            },
            device: native_id(&selector.device)?,
            service: native_id(&selector.service)?,
        };
        let (visibility, valid_until) = self.client.authorize(&selection)?;
        let maximum = max_rows.min(query.maximum);
        let first = capture(&mut self.client, &selection, maximum)?;
        let ports = selected_ports(&first.service.port_mappings, query)?;
        let rows = first
            .addresses
            .values()
            .filter(|item| item.address.is_ipv6() == (query.family == Family::V6));
        if ports
            .len()
            .checked_mul(rows.clone().count())
            .is_none_or(|count| count > maximum)
        {
            return Err(SourceError::Unsupported);
        }
        let mut endpoints = Vec::new();
        for binding in rows {
            let evidence = digest("estate.netbox.address-binding", binding)?;
            for port in &ports {
                endpoints.push(Row {
                    entity: Entity {
                        id: selection.service.to_string(),
                        incarnation: first.service.created.clone(),
                        attachment: format!(
                            "{}:{}:{}:{}",
                            binding.id, binding.created, binding.interface, port
                        ),
                    },
                    socket: Socket {
                        space: selector.space.clone(),
                        route_domain: space.route_domain,
                        address: binding.address,
                        port: *port,
                        transport: query.transport,
                    },
                    health: Health::Unknown,
                    lifecycle: Lifecycle::Serving,
                    site: Some(selection.site.to_string()),
                    zone: None,
                    priority: None,
                    weight: None,
                    evidence: evidence.clone(),
                });
            }
        }
        // NetBox detail reads do not share a snapshot. Require a second exact
        // observation of each consumed record before returning the selected set.
        if first != capture(&mut self.client, &selection, maximum)? {
            return Err(SourceError::Unavailable);
        }
        Ok(Page {
            source: binding.source.clone(),
            pin: binding.pin.clone(),
            scope: binding.scope.clone(),
            query: identity,
            generation: digest("estate.netbox.bound-service", &first)?,
            visibility,
            valid_until,
            next: None,
            rows: endpoints,
        })
    }
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct Key {
    id: Id,
}

#[derive(Deserialize)]
struct Device {
    id: Id,
    site: Key,
    tenant: Key,
    last_updated: String,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct Service {
    id: Id,
    parent_object_id: Id,
    parent_object_type: String,
    created: String,
    last_updated: String,
    port_mappings: Vec<String>,
    ipaddresses: Vec<BriefAddress>,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct BriefAddress {
    id: Id,
    address: String,
}

#[derive(Deserialize)]
struct Address {
    id: Id,
    #[serde(rename = "address")]
    cidr: String,
    #[serde(deserialize_with = "required_vrf")]
    vrf: Option<Key>,
    tenant: Key,
    status: Status,
    assigned_object_type: String,
    assigned_object_id: Id,
    created: String,
    last_updated: String,
}

#[derive(Deserialize)]
struct Status {
    value: String,
}

fn required_vrf<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Key>, D::Error> {
    Option::deserialize(input)
}

#[derive(Deserialize)]
struct Interface {
    id: Id,
    device: Key,
    last_updated: String,
}

#[derive(Eq, PartialEq, Serialize)]
struct BoundAddress {
    id: Id,
    address: IpAddr,
    interface: Id,
    created: String,
    address_revision: String,
    interface_revision: String,
}

#[derive(Eq, PartialEq, Serialize)]
struct Snapshot {
    device_revision: String,
    service: Service,
    addresses: BTreeMap<Id, BoundAddress>,
}

fn capture(
    client: &mut impl Client,
    selected: &Selection,
    limit: usize,
) -> Result<Snapshot, SourceError> {
    let device: Device = decode(&client.get(Object::Device(selected.device))?)?;
    if device.id != selected.device
        || device.site.id != selected.site
        || device.tenant.id != selected.tenant
    {
        return Err(SourceError::Denied);
    }
    let mut service: Service = decode(&client.get(Object::Service(selected.service))?)?;
    if service.id != selected.service
        || service.parent_object_id != selected.device
        || service.parent_object_type != "dcim.device"
    {
        return Err(SourceError::Denied);
    }
    if service.ipaddresses.is_empty()
        || service.ipaddresses.len() > limit
        || service.created.is_empty()
        || service.last_updated.is_empty()
        || device.last_updated.is_empty()
    {
        return Err(SourceError::Unsupported);
    }
    service.port_mappings.sort_unstable();
    service
        .ipaddresses
        .sort_unstable_by_key(|address| address.id);
    if service
        .ipaddresses
        .windows(2)
        .any(|pair| pair[0].id == pair[1].id)
    {
        return Err(SourceError::Unsupported);
    }
    let mut addresses = BTreeMap::new();
    let mut hosts = BTreeSet::new();
    for brief in &service.ipaddresses {
        let address: Address = decode(&client.get(Object::Address(brief.id))?)?;
        if address.id != brief.id
            || address.tenant.id != selected.tenant
            || address.vrf.map(|key| key.id) != selected.vrf
            || address.assigned_object_type != "dcim.interface"
        {
            return Err(SourceError::Denied);
        }
        if address.cidr != brief.address
            || address.created.is_empty()
            || address.last_updated.is_empty()
        {
            return Err(SourceError::Unavailable);
        }
        if address.status.value != "active" {
            return Err(SourceError::Unsupported);
        }
        let interface: Interface =
            decode(&client.get(Object::Interface(address.assigned_object_id))?)?;
        if interface.id != address.assigned_object_id || interface.device.id != selected.device {
            return Err(SourceError::Denied);
        }
        if interface.last_updated.is_empty() {
            return Err(SourceError::Unsupported);
        }
        let host = address_only(&address.cidr)?;
        if !hosts.insert(host) {
            return Err(SourceError::Unsupported);
        }
        addresses.insert(
            brief.id,
            BoundAddress {
                id: brief.id,
                address: host,
                interface: interface.id,
                created: address.created,
                address_revision: address.last_updated,
                interface_revision: interface.last_updated,
            },
        );
    }
    Ok(Snapshot {
        device_revision: device.last_updated,
        service,
        addresses,
    })
}

fn address_only(value: &str) -> Result<IpAddr, SourceError> {
    let (host, length) = value.split_once('/').ok_or(SourceError::Unsupported)?;
    let host: IpAddr = host.parse().map_err(|_| SourceError::Unsupported)?;
    let length: u8 = length.parse().map_err(|_| SourceError::Unsupported)?;
    if length > if host.is_ipv4() { 32 } else { 128 } {
        return Err(SourceError::Unsupported);
    }
    Ok(host)
}

fn selected_ports(mappings: &[String], query: &Query) -> Result<Vec<u16>, SourceError> {
    let mut result = Vec::new();
    for mapping in mappings {
        let (transport, port) = mapping.split_once('/').ok_or(SourceError::Unsupported)?;
        let transport = match transport {
            "tcp" => Transport::Tcp,
            "udp" => Transport::Udp,
            _ => return Err(SourceError::Unsupported),
        };
        let port = port
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or(SourceError::Unsupported)?;
        if transport == query.transport
            && (query.port == Port::Reported || query.port == Port::Fixed(port))
        {
            result.push(port);
        }
    }
    result.sort_unstable();
    if result.is_empty() || result.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(SourceError::Unsupported);
    }
    Ok(result)
}

fn native_id(value: &str) -> Result<Id, SourceError> {
    let id: Id = value.parse().map_err(|_| SourceError::Denied)?;
    if id.to_string() != value {
        return Err(SourceError::Denied);
    }
    Ok(id)
}

fn decode<T: serde::de::DeserializeOwned>(input: &[u8]) -> Result<T, SourceError> {
    serde_json::from_slice(input).map_err(|_| SourceError::Unsupported)
}

fn digest(domain: &str, value: &impl Serialize) -> Result<String, SourceError> {
    Digest::of(domain, value)
        .map(|id| id.to_string())
        .map_err(|_| SourceError::Unsupported)
}

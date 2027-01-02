// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Membership of an exact local Docker bridge network.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    net::IpAddr,
};

use serde::{Deserialize, Deserializer, de};

use super::{
    Entity, Family, Health, Lifecycle, Page, Port, Profile, Query, Reader, Row, Socket,
    SourceError, Visibility,
};
use crate::{contracts::ReadQuestion, definitions::Digest, inventory::Time};

/// The selected engine and immutable native network ID.
#[derive(Debug)]
pub struct Request<'a> {
    pub engine: &'a str,
    pub network: &'a str,
}

/// A bounded network inspection and the source's visibility grant.
pub struct Observation {
    pub inspection: Vec<u8>,
    pub visibility: Visibility,
    pub valid_until: Time,
}

impl fmt::Debug for Observation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Observation")
            .field("visibility", &self.visibility)
            .field("valid_until", &self.valid_until)
            .finish_non_exhaustive()
    }
}

/// Read a network inspection through the selected engine route.
pub trait Client {
    /// # Errors
    /// The route cannot read the exact authorised network.
    fn inspect(&mut self, request: &Request<'_>) -> Result<Observation, SourceError>;
}

/// Projects the endpoints on a dedicated local bridge. The selection supplies
/// a fixed service port separately from the network attachment. The network
/// inspection supplies identity and addressing; health stays unknown.
#[derive(Debug)]
pub struct LocalBridge<C> {
    client: C,
}

impl<C> LocalBridge<C> {
    /// Use the client qualified for the selected Docker engine.
    #[must_use]
    pub const fn new(client: C) -> Self {
        Self { client }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    space: String,
}

impl<C: Client> Reader for LocalBridge<C> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let binding = question.binding();
        if query.profile != Profile::Docker || binding.scope != query.scope || next.is_some() {
            return Err(SourceError::Denied);
        }
        let request = Request {
            engine: binding.scope.get("engine").ok_or(SourceError::Denied)?,
            network: binding.scope.get("network").ok_or(SourceError::Denied)?,
        };
        if request.engine.is_empty() || !full_id(request.network) {
            return Err(SourceError::Denied);
        }
        let selector: Selector =
            serde_json::from_value(query.selector.clone()).map_err(|_| SourceError::Unsupported)?;
        let space = query
            .spaces
            .get(&selector.space)
            .ok_or(SourceError::Denied)?;
        let Port::Fixed(port) = query.port else {
            return Err(SourceError::Unsupported);
        };
        let response = self.client.inspect(&request)?;
        let inspection: Network =
            serde_json::from_slice(&response.inspection).map_err(|_| SourceError::Unsupported)?;
        if inspection.id != request.network {
            return Err(SourceError::Denied);
        }
        if inspection.scope != "local"
            || inspection.driver != "bridge"
            || inspection.config_only
            || inspection.containers.len() > max_rows
        {
            return Err(SourceError::Unsupported);
        }
        let mut attachments = BTreeSet::new();
        let mut addresses = BTreeSet::new();
        let mut rows = Vec::new();
        for (container, endpoint) in inspection.containers {
            if !full_id(&container)
                || !full_id(&endpoint.id)
                || !attachments.insert(endpoint.id.clone())
            {
                return Err(SourceError::Unsupported);
            }
            let cidr = match query.family {
                Family::V4 => &endpoint.ipv4,
                Family::V6 => &endpoint.ipv6,
            };
            if cidr.is_empty() {
                continue;
            }
            let (address, length) = cidr.split_once('/').ok_or(SourceError::Unsupported)?;
            let address: IpAddr = address.parse().map_err(|_| SourceError::Unsupported)?;
            let length: u8 = length.parse().map_err(|_| SourceError::Unsupported)?;
            if address.is_ipv6() != (query.family == Family::V6)
                || length > if address.is_ipv6() { 128 } else { 32 }
                || !addresses.insert(address)
            {
                return Err(SourceError::Unsupported);
            }
            rows.push(Row {
                entity: Entity {
                    id: container.clone(),
                    incarnation: container,
                    attachment: endpoint.id,
                },
                socket: Socket {
                    space: selector.space.clone(),
                    route_domain: space.route_domain,
                    address,
                    port,
                    transport: query.transport,
                },
                health: Health::Unknown,
                lifecycle: Lifecycle::Serving,
                site: query.scope.get("site").cloned(),
                zone: None,
                priority: None,
                weight: None,
                evidence: inspection.id.clone(),
            });
        }
        let generation = Digest::of("estate.docker-local-bridge", &(&inspection.id, &rows))
            .map_err(|_| SourceError::Unsupported)?;
        Ok(Page {
            source: binding.source.clone(),
            pin: binding.pin.clone(),
            scope: binding.scope.clone(),
            query: identity,
            generation: generation.to_string(),
            visibility: response.visibility,
            valid_until: response.valid_until,
            next: None,
            rows,
        })
    }
}

/// Whether the string is a full native Docker object ID.
#[must_use]
pub fn full_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Network {
    id: String,
    scope: String,
    driver: String,
    config_only: bool,
    #[serde(deserialize_with = "containers")]
    containers: BTreeMap<String, Endpoint>,
}

#[derive(Deserialize)]
struct Endpoint {
    #[serde(rename = "EndpointID")]
    id: String,
    #[serde(rename = "IPv4Address")]
    ipv4: String,
    #[serde(rename = "IPv6Address")]
    ipv6: String,
}

fn containers<'de, D: Deserializer<'de>>(
    source: D,
) -> Result<BTreeMap<String, Endpoint>, D::Error> {
    struct Attachments;
    impl<'de> de::Visitor<'de> for Attachments {
        type Value = BTreeMap<String, Endpoint>;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("a map of distinct container IDs")
        }

        fn visit_map<A: de::MapAccess<'de>>(self, mut source: A) -> Result<Self::Value, A::Error> {
            let mut endpoints = BTreeMap::new();
            while let Some((id, endpoint)) = source.next_entry()? {
                if endpoints.insert(id, endpoint).is_some() {
                    return Err(de::Error::custom("a Docker container ID occurs twice"));
                }
            }
            Ok(endpoints)
        }
    }
    source.deserialize_map(Attachments)
}

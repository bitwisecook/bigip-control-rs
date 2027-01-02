// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded endpoint reads through a selected and typed provider binding.

pub mod consul;
pub mod docker;
pub mod kubernetes;
pub mod netbox;

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::{
    Prefix,
    contracts::{
        Contract, ContractError, Field, Method, Operation, ReadQuestion, Registry, Shape, ValueType,
    },
    definitions::Digest,
    inventory::{Coverage, Time},
};

/// The selected provider semantics. Readers register a specific version of one
/// profile and preserve its native entity or service identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Profile {
    Literal,
    Dns,
    Srv,
    Ec2,
    TargetGroup,
    CloudMap,
    Docker,
    NetBox,
    Consul,
    EndpointSlice,
    Directory,
}

const CONTRACT: &str = "std/endpoints@1";

impl Profile {
    #[must_use]
    pub const fn operation(self) -> &'static str {
        match self {
            Self::Literal => "literal",
            Self::Dns => "dns",
            Self::Srv => "srv",
            Self::Ec2 => "ec2",
            Self::TargetGroup => "aws-target-group",
            Self::CloudMap => "cloud-map",
            Self::Docker => "docker",
            Self::NetBox => "netbox",
            Self::Consul => "consul",
            Self::EndpointSlice => "endpoint-slice",
            Self::Directory => "directory",
        }
    }

    const fn scope_keys(self) -> &'static [&'static str] {
        match self {
            Self::Literal => &[],
            Self::Dns | Self::Srv => &["view", "vantage"],
            Self::Ec2 => &["account", "region", "vpc"],
            Self::TargetGroup => &["account", "region", "arn"],
            Self::CloudMap => &["account", "region", "namespace", "service"],
            Self::Docker => &["engine", "network"],
            Self::NetBox => &["instance", "tenant", "site", "vrf"],
            Self::Consul => &["instance", "datacentre", "service"],
            Self::EndpointSlice => &["cluster", "namespace", "service-uid"],
            Self::Directory => &["namespace", "service", "environment", "site"],
        }
    }
}

/// Register the source operations and their exact query and result envelopes.
/// The digest in the query binds the typed selector interpreted by the reader.
///
/// # Errors
/// An existing contract registers incompatible operations or types.
pub fn register(registry: &mut Registry) -> Result<(), ContractError> {
    let profiles = [
        Profile::Literal,
        Profile::Dns,
        Profile::Srv,
        Profile::Ec2,
        Profile::TargetGroup,
        Profile::CloudMap,
        Profile::Docker,
        Profile::NetBox,
        Profile::Consul,
        Profile::EndpointSlice,
        Profile::Directory,
    ];
    let fields = |fields: &[(&str, ValueType)]| {
        ValueType::Record(
            fields
                .iter()
                .map(|(name, kind)| {
                    (
                        (*name).into(),
                        Field {
                            kind: kind.clone(),
                            required: true,
                        },
                    )
                })
                .collect(),
        )
    };
    let operations = profiles
        .into_iter()
        .map(|profile| {
            (
                profile.operation().into(),
                Operation {
                    method: Method::Read,
                    request: fields(&[("query", ValueType::Text)]),
                    response: fields(&[
                        ("query", ValueType::Text),
                        ("generation", ValueType::Text),
                        ("complete", ValueType::Boolean),
                        (
                            "members",
                            ValueType::Unsigned {
                                min: 0,
                                max: u64::MAX,
                            },
                        ),
                    ]),
                },
            )
        })
        .collect();
    registry.register(
        CONTRACT,
        Contract {
            shape: Shape::Read,
            operations,
        },
    )
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Transport {
    Tcp,
    Udp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Family {
    V4,
    V6,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Port {
    Fixed(u16),
    Reported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Health {
    Ready,
    Unhealthy,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Lifecycle {
    Serving,
    Terminating,
    Inactive,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Entity {
    pub id: String,
    pub incarnation: String,
    pub attachment: String,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Socket {
    pub space: String,
    pub route_domain: Option<u32>,
    pub address: IpAddr,
    pub port: u16,
    pub transport: Transport,
}

/// One source-attributed row. Health and termination are evaluated separately
/// from membership and device availability.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Row {
    pub entity: Entity,
    pub socket: Socket,
    pub health: Health,
    pub lifecycle: Lifecycle,
    pub site: Option<String>,
    pub zone: Option<String>,
    pub priority: Option<u16>,
    pub weight: Option<u16>,
    pub evidence: String,
}

/// The exact authorised selector plus endpoint interpretation. `scope` carries
/// concrete source identifiers such as account, region, VPC and site.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Query {
    pub profile: Profile,
    pub scope: BTreeMap<String, String>,
    pub selector: Value,
    pub family: Family,
    pub port: Port,
    pub transport: Transport,
    pub spaces: BTreeMap<String, Space>,
    pub minimum: usize,
    pub maximum: usize,
    pub required_ready: usize,
    pub allow_restricted_addresses: bool,
}

impl Query {
    /// Registry input that binds this exact source-specific query.
    ///
    /// # Errors
    /// The query has no canonical representation.
    pub fn wire(&self) -> Result<Value, ReadError> {
        Ok(serde_json::json!({"query": self.material()?}))
    }

    fn material(&self) -> Result<Digest, ReadError> {
        Digest::of("estate.endpoint-policy", self).map_err(|_| ReadError::Scope)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Space {
    pub ranges: Vec<Prefix>,
    pub route_domain: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Visibility {
    Complete,
    Filtered,
    Partial,
}

/// One response page. The source documents how its native continuation is
/// obtained and how its observation generation and visibility are established.
#[derive(Clone, Debug)]
pub struct Page {
    pub source: String,
    pub pin: String,
    pub scope: BTreeMap<String, String>,
    pub query: Digest,
    pub generation: String,
    pub visibility: Visibility,
    pub valid_until: Time,
    pub next: Option<String>,
    pub rows: Vec<Row>,
}

/// Source outcomes keep authorization, absence of coverage and transport failure
/// distinct. The binding does not expose a credential or raw response body.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum SourceError {
    #[error("the endpoint source denied the scoped read")]
    Denied,
    #[error("the endpoint source is unavailable")]
    Unavailable,
    #[error("the endpoint source cannot establish the requested coverage")]
    Unsupported,
}

/// One bounded source read. Provider callbacks own access, native codecs and
/// continued-page semantics. No polling starts when a reader is registered.
pub trait Reader {
    /// Read one exact selected source page from the authorised typed query.
    ///
    /// # Errors
    /// The provider denied access, timed out or cannot establish coverage.
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError>;
}

/// Local reader for pinned lists of explicitly scoped sockets. Its selector is
/// the array of sockets in the workload revision. Reachability is established
/// by the separate path and service checks.
#[derive(Clone, Copy, Debug)]
pub struct LiteralReader {
    pub valid_until: Time,
}

impl Reader for LiteralReader {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let binding = question.binding();
        if query.profile != Profile::Literal || next.is_some() {
            return Err(SourceError::Unsupported);
        }
        let sockets = query
            .selector
            .as_array()
            .filter(|sockets| sockets.len() <= max_rows)
            .ok_or(SourceError::Unsupported)?;
        let rows = sockets
            .iter()
            .map(|value| literal_row(value, &query.scope))
            .collect::<Result<_, _>>()?;
        Ok(Page {
            source: binding.source.clone(),
            pin: binding.pin.clone(),
            scope: binding.scope.clone(),
            query: identity,
            generation: identity.to_string(),
            visibility: Visibility::Complete,
            valid_until: self.valid_until,
            next: None,
            rows,
        })
    }
}

fn literal_row(value: &Value, scope: &BTreeMap<String, String>) -> Result<Row, SourceError> {
    let socket: Socket =
        serde_json::from_value(value.clone()).map_err(|_| SourceError::Unsupported)?;
    let identity = Digest::of("estate.literal-endpoint", &socket)
        .map_err(|_| SourceError::Unsupported)?
        .to_string();
    Ok(Row {
        entity: Entity {
            id: identity.clone(),
            incarnation: "1".into(),
            attachment: socket.space.clone(),
        },
        socket,
        health: Health::Unknown,
        lifecycle: Lifecycle::Serving,
        site: scope.get("site").cloned(),
        zone: None,
        priority: None,
        weight: None,
        evidence: identity,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub pages: usize,
    pub rows: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Member {
    pub identities: BTreeSet<Entity>,
    pub evidence: BTreeSet<String>,
    pub health: Health,
    pub lifecycle: Lifecycle,
    pub priority: Option<u16>,
    pub weight: Option<u16>,
    pub site: Option<String>,
    pub zone: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EndpointSet {
    policy: Digest,
    pub query: Digest,
    pub source: String,
    pub generation: String,
    pub coverage: Coverage,
    pub valid_until: Time,
    pub members: BTreeMap<Socket, Member>,
}

#[derive(Debug, Error)]
pub enum ReadError {
    #[error("the endpoint read is outside the configured scope or invalid")]
    Scope,
    #[error("the endpoint read crossed an observation generation or repeated a continuation")]
    Generation,
    #[error("the endpoint response exceeds its bounded input or membership quota")]
    Limit,
    #[error("the endpoint source returned an ineligible or conflicting row")]
    Row,
    #[error(transparent)]
    Source(#[from] SourceError),
}

/// Read exactly one bounded set. A stopped, filtered or partial read can
/// report evidence but cannot qualify removal or new service activation.
///
/// # Errors
/// Invalid binding, scope, source continuity, conflicting rows or provider
/// failure. A source failure never becomes an empty list.
pub fn read(
    question: &ReadQuestion<'_>,
    query: &Query,
    limits: Limits,
    now: Time,
    source: &mut impl Reader,
) -> Result<EndpointSet, ReadError> {
    let binding = question.binding();
    if question.operation().contract != CONTRACT
        || question.operation().operation != query.profile.operation()
        || question.query() != &query.wire()?
        || query
            .profile
            .scope_keys()
            .iter()
            .any(|key| !query.scope.contains_key(*key))
        || query.scope != binding.scope
        || query.spaces.is_empty()
        || query.maximum < query.minimum
        || query.required_ready > query.maximum
        || query.maximum == 0
        || limits.pages == 0
        || limits.rows == 0
        || query.scope.values().any(String::is_empty)
        || matches!(query.port, Port::Fixed(0))
    {
        return Err(ReadError::Scope);
    }
    let identity = Digest::of("estate.endpoint-query", &(binding.pin.as_str(), query))
        .map_err(|_| ReadError::Scope)?;
    let mut result = EndpointSet {
        policy: query.material()?,
        query: identity,
        source: binding.source.clone(),
        generation: String::new(),
        coverage: Coverage::Partial,
        valid_until: Time(u64::MAX),
        members: BTreeMap::new(),
    };
    let mut next = None;
    let mut seen = BTreeSet::new();
    let mut entities = BTreeMap::new();
    let mut complete = true;
    let mut rows = 0usize;
    for _ in 0..limits.pages {
        let page = source.page(
            question,
            query,
            identity,
            next.as_deref(),
            limits.rows - rows,
        )?;
        if page.query != identity
            || page.scope != binding.scope
            || page.source != binding.source
            || page.pin != binding.pin
        {
            return Err(ReadError::Scope);
        }
        if page.generation.is_empty()
            || page.valid_until <= now
            || (!result.generation.is_empty() && page.generation != result.generation)
        {
            return Err(ReadError::Generation);
        }
        rows = rows
            .checked_add(page.rows.len())
            .filter(|&count| count <= limits.rows)
            .ok_or(ReadError::Limit)?;
        result.generation = page.generation;
        result.valid_until = result.valid_until.min(page.valid_until);
        complete &= page.visibility == Visibility::Complete;
        for row in page.rows {
            add_row(&mut result, &mut entities, query, row)?;
        }
        next = page.next;
        if let Some(token) = next.as_ref() {
            if token.is_empty() || !seen.insert(token.clone()) {
                return Err(ReadError::Generation);
            }
        } else {
            if complete {
                result.coverage = Coverage::Complete;
            }
            break;
        }
    }
    let summary = serde_json::json!({
        "query": result.query, "generation": result.generation,
        "complete": result.coverage == Coverage::Complete, "members": result.members.len(),
    });
    question
        .check_answer(&summary)
        .map_err(|_| ReadError::Scope)?;
    Ok(result)
}

impl EndpointSet {
    /// Whether this result can supply a new service membership. An empty set
    /// is handled by explicit retirement policy and never activates a service.
    #[must_use]
    pub fn ready(&self, query: &Query, now: Time) -> bool {
        query.material().is_ok_and(|policy| policy == self.policy)
            && self.coverage == Coverage::Complete
            && self.valid_until > now
            && self.members.len() <= query.maximum
            && self
                .members
                .values()
                .filter(|member| member.lifecycle == Lifecycle::Serving)
                .count()
                >= query.minimum.max(1)
            && self
                .members
                .values()
                .filter(|member| {
                    member.health == Health::Ready && member.lifecycle == Lifecycle::Serving
                })
                .count()
                >= query.required_ready
    }

    /// Keep the previous members on incomplete reads, expired proof, unexpected
    /// empty results or a source with no independent removal observation.
    #[must_use]
    pub fn permits_removal(
        &self,
        prior: &Self,
        independent: Option<&Self>,
        query: &Query,
        now: Time,
    ) -> bool {
        self.query == prior.query
            && self.source == prior.source
            && self.generation != prior.generation
            && (!matches!(query.profile, Profile::Consul | Profile::CloudMap)
                || later_index(&self.generation, &prior.generation))
            && self.ready(query, now)
            && (query.profile != Profile::Ec2
                || independent.is_some_and(|second| {
                    self.query == second.query
                        && self.source == second.source
                        && self.generation != second.generation
                        && second.ready(query, now)
                        && self.members.len() == second.members.len()
                        && self.members.iter().all(|(socket, member)| {
                            second
                                .members
                                .get(socket)
                                .is_some_and(|repeated| repeated.identities == member.identities)
                        })
                }))
    }
}

fn later_index(current: &str, previous: &str) -> bool {
    matches!((current.parse::<u64>(), previous.parse::<u64>()), (Ok(current), Ok(previous)) if current > previous)
}

fn add_row(
    result: &mut EndpointSet,
    entities: &mut BTreeMap<Entity, Socket>,
    query: &Query,
    row: Row,
) -> Result<(), ReadError> {
    let socket = &row.socket;
    let address = socket.address;
    let space = query.spaces.get(&socket.space).ok_or(ReadError::Row)?;
    let expected_port = match query.port {
        Port::Fixed(port) => port,
        Port::Reported => socket.port,
    };
    if socket.port == 0
        || socket.port != expected_port
        || socket.transport != query.transport
        || matches!(query.family, Family::V6) != address.is_ipv6()
        || socket.route_domain != space.route_domain
        || !space.ranges.iter().any(|prefix| prefix.0.contains(address))
        || (!query.allow_restricted_addresses && restricted(address))
        || address.is_unspecified()
        || address.is_multicast()
        || row.entity.id.is_empty()
        || row.entity.incarnation.is_empty()
        || row.evidence.is_empty()
        || query
            .scope
            .get("site")
            .is_some_and(|site| row.site.as_ref() != Some(site))
        || (query.profile == Profile::Srv && (row.priority.is_none() || row.weight.is_none()))
    {
        return Err(ReadError::Row);
    }
    if entities
        .insert(row.entity.clone(), socket.clone())
        .is_some_and(|prior| prior != *socket)
    {
        return Err(ReadError::Row);
    }
    let member = result.members.entry(row.socket).or_insert_with(|| Member {
        identities: BTreeSet::new(),
        evidence: BTreeSet::new(),
        health: row.health,
        lifecycle: row.lifecycle,
        priority: row.priority,
        weight: row.weight,
        site: row.site.clone(),
        zone: row.zone.clone(),
    });
    if member.health != row.health
        || member.lifecycle != row.lifecycle
        || member.priority != row.priority
        || member.weight != row.weight
        || member.site != row.site
        || member.zone != row.zone
    {
        return Err(ReadError::Row);
    }
    member.identities.insert(row.entity);
    member.evidence.insert(row.evidence);
    if result.members.len() > query.maximum {
        return Err(ReadError::Limit);
    }
    Ok(())
}

fn restricted(address: IpAddr) -> bool {
    address.is_loopback()
        || match address {
            IpAddr::V4(address) => address.is_link_local() || address.is_broadcast(),
            IpAddr::V6(address) => {
                address.is_unicast_link_local() || address.to_ipv4_mapped().is_some()
            }
        }
}

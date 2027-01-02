// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One bounded walk of an authorised EC2 scope.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

use bigip_orchestrator::estate::{
    contracts::ReadQuestion,
    definitions::Digest,
    endpoints::{
        Entity, Family, Health, Lifecycle, Page, Port, Profile, Query, Reader, Row, Socket,
        SourceError, Visibility,
    },
    inventory::Time,
};
use serde::Deserialize;

use super::{aws_query::Api, label};
use crate::{Call, transport::HttpExchange};

const VERSION: &str = "2016-11-15";

/// A same-owner commercial AWS VPC reached through its regional endpoint.
#[derive(Clone, Debug)]
pub struct Ec2Scope {
    pub account: String,
    pub region: String,
    pub vpc: String,
    pub visibility: Visibility,
    pub valid_until: Time,
}

/// A paged EC2 reader. The supplied exchange pins TLS to the regional EC2
/// service and signs the AWS Query requests. EC2 is eventually consistent.
/// Each registry read carries one distinct observation, and removal requires
/// a later corroborating read through the registry.
pub struct Ec2Http<'a> {
    api: Api<'a>,
    scope: Ec2Scope,
    pending: Option<Walk>,
}

struct Walk {
    query: Digest,
    request: String,
    next: String,
    instances: BTreeSet<String>,
}

impl fmt::Debug for Ec2Http<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Ec2Http")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<'a> Ec2Http<'a> {
    /// Bind one signed regional route to a uniquely selected VPC.
    ///
    /// # Errors
    /// The exchange is unprotected or the VPC scope is invalid.
    pub fn new(
        call: &'a Call,
        exchange: &'a dyn HttpExchange,
        scope: Ec2Scope,
    ) -> Result<Self, SourceError> {
        if !exchange.protects_secrets()
            || scope.account.len() != 12
            || !scope.account.bytes().all(|byte| byte.is_ascii_digit())
            || !label(&scope.region)
            || !native_id(&scope.vpc, "vpc-")
        {
            return Err(SourceError::Denied);
        }
        Ok(Self {
            api: Api::new(call, exchange, "ec2", &scope.region, VERSION),
            scope,
            pending: None,
        })
    }

    fn verify_vpc(&self) -> Result<(), SourceError> {
        let snapshot: Vpcs = self.api.read(
            "DescribeVpcs",
            vec![("VpcId.1".into(), self.scope.vpc.clone())],
        )?;
        match snapshot.vpc_set.item.as_slice() {
            [vpc]
                if vpc.id == self.scope.vpc
                    && vpc.owner_id == self.scope.account
                    && vpc.state == "available" =>
            {
                Ok(())
            }
            _ => Err(SourceError::Denied),
        }
    }

    pub(super) const fn scope(&self) -> &Ec2Scope {
        &self.scope
    }

    pub(super) fn target(
        &self,
        id: &str,
        query: &Query,
        space: &str,
        port: u16,
    ) -> Result<Row, SourceError> {
        if !native_id(id, "i-") || self.scope.visibility != Visibility::Complete {
            return Err(SourceError::Denied);
        }
        let selection = Selector {
            space: space.into(),
            instances: InstanceSelection::Id { id: id.into() },
            state: State::Running,
            interface: InterfaceSelection::Index { index: 0 },
            address: AddressSelection::PrimaryPrivate,
        };
        self.verify_vpc()?;
        let observed = self.instances(&selection, None, 1)?;
        if observed.next_token.is_some() {
            return Err(SourceError::Unsupported);
        }
        let mut query = query.clone();
        query.port = Port::Fixed(port);
        let mut walk = Walk {
            query: Digest::of("estate.ec2-target", &id).map_err(|_| SourceError::Unsupported)?,
            request: observed.request_id,
            next: String::new(),
            instances: BTreeSet::new(),
        };
        let row = one(self
            .rows(
                &query,
                &selection,
                observed.reservation_set.item,
                &mut walk,
                1,
            )?
            .into_iter())?;
        self.verify_vpc()?;
        Ok(row)
    }

    fn instances(
        &self,
        selection: &Selector,
        next: Option<&str>,
        rows: usize,
    ) -> Result<Instances, SourceError> {
        let mut filters = vec![
            ("vpc-id".into(), self.scope.vpc.clone()),
            (
                "instance-state-name".into(),
                selection.state.native().into(),
            ),
        ];
        match &selection.instances {
            InstanceSelection::Id { id } => filters.push(("instance-id".into(), id.clone())),
            InstanceSelection::Name { name } => filters.push(("tag:Name".into(), name.clone())),
            InstanceSelection::Tags { tags } => filters.extend(
                tags.iter()
                    .map(|(key, value)| (format!("tag:{key}"), value.clone())),
            ),
        }
        let mut parameters = vec![("MaxResults".into(), rows.clamp(5, 100).to_string())];
        for (index, (name, value)) in filters.into_iter().enumerate() {
            let index = index + 1;
            parameters.extend([
                (format!("Filter.{index}.Name"), name),
                (format!("Filter.{index}.Value.1"), value),
            ]);
        }
        if let Some(next) = next {
            parameters.push(("NextToken".into(), next.into()));
        }
        self.api.read("DescribeInstances", parameters)
    }

    fn rows(
        &self,
        query: &Query,
        selection: &Selector,
        reservations: Vec<Reservation>,
        walk: &mut Walk,
        limit: usize,
    ) -> Result<Vec<Row>, SourceError> {
        let Port::Fixed(port) = query.port else {
            return Err(SourceError::Unsupported);
        };
        let space = query
            .spaces
            .get(&selection.space)
            .ok_or(SourceError::Denied)?;
        let mut rows = Vec::new();
        for reservation in reservations {
            if reservation.owner_id != self.scope.account || !native_id(&reservation.id, "r-") {
                return Err(SourceError::Denied);
            }
            for instance in reservation.instances_set.item {
                if instance.vpc_id != self.scope.vpc
                    || !native_id(&instance.id, "i-")
                    || !selection.instances.matches(&instance)
                {
                    return Err(SourceError::Denied);
                }
                if instance.state.name != selection.state.native()
                    || rows.len() == limit
                    || !walk.instances.insert(instance.id.clone())
                {
                    return Err(SourceError::Unsupported);
                }
                let interface = selection
                    .interface
                    .get(&instance.network_interface_set.item)?;
                if interface.vpc_id != self.scope.vpc || interface.owner_id != self.scope.account {
                    return Err(SourceError::Denied);
                }
                if !native_id(&interface.network_interface_id, "eni-")
                    || !native_id(&interface.attachment.id, "eni-attach-")
                    || interface.status != "in-use"
                    || interface.attachment.status != "attached"
                {
                    return Err(SourceError::Unsupported);
                }
                let address = selection.address.get(interface, query.family)?;
                let entity = Entity {
                    id: instance.id,
                    incarnation: reservation.id.clone(),
                    attachment: format!(
                        "{}/{}",
                        interface.network_interface_id, interface.attachment.id
                    ),
                };
                let evidence = Digest::of("estate.ec2-interface", &(&entity, address, port))
                    .map_err(|_| SourceError::Unsupported)?;
                rows.push(Row {
                    entity,
                    socket: Socket {
                        address,
                        port,
                        transport: query.transport,
                        space: selection.space.clone(),
                        route_domain: space.route_domain,
                    },
                    health: Health::Unknown,
                    lifecycle: selection.state.lifecycle(),
                    site: query.scope.get("site").cloned(),
                    zone: Some(instance.placement.availability_zone),
                    evidence: evidence.to_string(),
                    priority: None,
                    weight: None,
                });
            }
        }
        Ok(rows)
    }
}

impl Reader for Ec2Http<'_> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let binding = question.binding();
        if query.profile != Profile::Ec2
            || binding.scope != query.scope
            || [
                ("account", &self.scope.account),
                ("region", &self.scope.region),
                ("vpc", &self.scope.vpc),
            ]
            .iter()
            .any(|(key, value)| query.scope.get(*key) != Some(*value))
        {
            return Err(SourceError::Denied);
        }
        let selection: Selector =
            serde_json::from_value(query.selector.clone()).map_err(|_| SourceError::Unsupported)?;
        if max_rows == 0 || !selection.valid(query) {
            return Err(SourceError::Unsupported);
        }
        let pending = self.pending.take();
        if let Some(next) = next {
            if !pending
                .as_ref()
                .is_some_and(|walk| walk.query == identity && walk.next == next)
            {
                return Err(SourceError::Denied);
            }
        } else {
            self.verify_vpc()?;
        }
        let observed = self.instances(&selection, next, max_rows)?;
        if !exact_text(&observed.request_id, 128)
            || observed.next_token.as_ref().is_some_and(|token| {
                token.is_empty()
                    || token.len() > 4096
                    || token.chars().any(char::is_control)
                    || next == Some(token)
            })
        {
            return Err(SourceError::Unsupported);
        }
        let mut walk = match (next, pending) {
            (Some(_), Some(walk)) => walk,
            _ => Walk {
                query: identity,
                request: observed.request_id,
                next: String::new(),
                instances: BTreeSet::new(),
            },
        };
        let rows = self.rows(
            query,
            &selection,
            observed.reservation_set.item,
            &mut walk,
            max_rows,
        )?;
        let generation = walk.request.clone();
        if let Some(next) = &observed.next_token {
            walk.next.clone_from(next);
            self.pending = Some(walk);
        } else {
            self.verify_vpc()?;
        }
        Ok(Page {
            source: binding.source.clone(),
            pin: binding.pin.clone(),
            scope: binding.scope.clone(),
            query: identity,
            generation,
            visibility: self.scope.visibility,
            valid_until: self.scope.valid_until,
            next: observed.next_token,
            rows,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    space: String,
    instances: InstanceSelection,
    state: State,
    interface: InterfaceSelection,
    address: AddressSelection,
}

impl Selector {
    fn valid(&self, query: &Query) -> bool {
        query.spaces.contains_key(&self.space)
            && matches!(query.port, Port::Fixed(1..))
            && match &self.instances {
                InstanceSelection::Id { id } => query.maximum == 1 && native_id(id, "i-"),
                InstanceSelection::Name { name } => query.maximum == 1 && exact_text(name, 256),
                InstanceSelection::Tags { tags } => {
                    !tags.is_empty()
                        && tags.len() <= 16
                        && tags.iter().all(|(key, value)| {
                            exact_text(key, 128) && (value.is_empty() || exact_text(value, 256))
                        })
                }
            }
            && match &self.interface {
                InterfaceSelection::Index { index } => *index < 64,
                InterfaceSelection::Id { id } => native_id(id, "eni-"),
            }
            && match self.address {
                AddressSelection::PrimaryPrivate => true,
                AddressSelection::Private { address } => {
                    address.is_ipv6() == (query.family == Family::V6)
                }
                AddressSelection::Public { .. } => query.family == Family::V4,
            }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum InstanceSelection {
    Id { id: String },
    Name { name: String },
    Tags { tags: BTreeMap<String, String> },
}

impl InstanceSelection {
    fn matches(&self, instance: &Instance) -> bool {
        let tag = |key: &str, value: &str| {
            let mut matching = instance.tag_set.item.iter().filter(|tag| tag.key == key);
            matching.next().is_some_and(|tag| tag.value == value) && matching.next().is_none()
        };
        match self {
            Self::Id { id } => instance.id == *id,
            Self::Name { name } => tag("Name", name),
            Self::Tags { tags } => tags.iter().all(|(key, value)| tag(key, value)),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Pending,
    Running,
    Stopping,
    Stopped,
    ShuttingDown,
    Terminated,
}

impl State {
    const fn native(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
            Self::ShuttingDown => "shutting-down",
            Self::Terminated => "terminated",
        }
    }

    const fn lifecycle(&self) -> Lifecycle {
        match self {
            Self::Running => Lifecycle::Serving,
            Self::ShuttingDown | Self::Terminated => Lifecycle::Terminating,
            Self::Pending | Self::Stopping | Self::Stopped => Lifecycle::Inactive,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum InterfaceSelection {
    Index { index: u16 },
    Id { id: String },
}

impl InterfaceSelection {
    fn get<'a>(&self, interfaces: &'a [Interface]) -> Result<&'a Interface, SourceError> {
        one(interfaces.iter().filter(|interface| match self {
            Self::Index { index } => interface.attachment.device_index == *index,
            Self::Id { id } => interface.network_interface_id == *id,
        }))
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum AddressSelection {
    PrimaryPrivate,
    Private { address: IpAddr },
    Public { private: Option<Ipv4Addr> },
}

impl AddressSelection {
    fn get(&self, interface: &Interface, family: Family) -> Result<IpAddr, SourceError> {
        let v4 = &interface.private_ip_addresses_set.item;
        let v6 = &interface.ipv6_addresses_set.item;
        match (self, family) {
            (Self::PrimaryPrivate, Family::V4) => Ok(one(v4.iter().filter(|ip| ip.primary))?
                .private_ip_address
                .into()),
            (Self::PrimaryPrivate, Family::V6) => {
                Ok(one(v6.iter().filter(|ip| ip.is_primary_ipv6))?
                    .ipv6_address
                    .into())
            }
            (
                Self::Private {
                    address: IpAddr::V4(address),
                },
                Family::V4,
            ) => Ok(
                one(v4.iter().filter(|ip| ip.private_ip_address == *address))?
                    .private_ip_address
                    .into(),
            ),
            (
                Self::Private {
                    address: IpAddr::V6(address),
                },
                Family::V6,
            ) => Ok(one(v6.iter().filter(|ip| ip.ipv6_address == *address))?
                .ipv6_address
                .into()),
            (Self::Public { private }, Family::V4) => {
                let local = one(v4.iter().filter(|ip| {
                    private.map_or(ip.primary, |address| ip.private_ip_address == address)
                }))?;
                local
                    .association
                    .as_ref()
                    .map(|public| public.public_ip.into())
                    .ok_or(SourceError::Unsupported)
            }
            _ => Err(SourceError::Unsupported),
        }
    }
}

fn one<T>(mut values: impl Iterator<Item = T>) -> Result<T, SourceError> {
    let first = values.next().ok_or(SourceError::Unsupported)?;
    if values.next().is_some() {
        return Err(SourceError::Unsupported);
    }
    Ok(first)
}

fn native_id(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|suffix| {
        matches!(suffix.len(), 8 | 17)
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn exact_text(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && !value
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '*' | '?' | '\\'))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vpcs {
    vpc_set: Items<Vpc>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vpc {
    #[serde(rename = "vpcId")]
    id: String,
    owner_id: String,
    state: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Instances {
    request_id: String,
    reservation_set: Items<Reservation>,
    next_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reservation {
    #[serde(rename = "reservationId")]
    id: String,
    owner_id: String,
    instances_set: Items<Instance>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Instance {
    #[serde(rename = "instanceId")]
    id: String,
    vpc_id: String,
    #[serde(rename = "instanceState")]
    state: InstanceState,
    placement: Placement,
    #[serde(default)]
    tag_set: Items<Tag>,
    network_interface_set: Items<Interface>,
}

#[derive(Deserialize)]
struct InstanceState {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Placement {
    availability_zone: String,
}

#[derive(Deserialize)]
struct Tag {
    key: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Interface {
    network_interface_id: String,
    owner_id: String,
    vpc_id: String,
    status: String,
    attachment: Attachment,
    #[serde(default)]
    private_ip_addresses_set: Items<PrivateV4>,
    #[serde(default)]
    ipv6_addresses_set: Items<PrivateV6>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attachment {
    #[serde(rename = "attachmentId")]
    id: String,
    device_index: u16,
    status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrivateV4 {
    private_ip_address: Ipv4Addr,
    primary: bool,
    association: Option<Association>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Association {
    public_ip: Ipv4Addr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrivateV6 {
    ipv6_address: Ipv6Addr,
    #[serde(default)]
    is_primary_ipv6: bool,
}

#[derive(Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
struct Items<T> {
    #[serde(default)]
    item: Vec<T>,
}

impl<T> Default for Items<T> {
    fn default() -> Self {
        Self { item: Vec::new() }
    }
}

#[cfg(test)]
mod tests;

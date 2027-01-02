// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Elastic Load Balancing v2 target registrations and health.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    net::IpAddr,
};

use bigip_orchestrator::estate::{
    contracts::ReadQuestion,
    definitions::Digest,
    endpoints::{
        Entity, Family, Health, Lifecycle, Page, Port, Profile, Query, Reader, Row, Socket,
        SourceError, Transport, Visibility,
    },
    inventory::Time,
};
use serde::Deserialize;

use super::{Ec2Http, aws_query::Api, label};
use crate::{Call, transport::HttpExchange};

/// A commercial AWS target group and the freshness limit of its observation.
#[derive(Clone, Debug)]
pub struct TargetGroupScope {
    pub account: String,
    pub region: String,
    pub arn: String,
    pub visibility: Visibility,
    pub valid_until: Time,
}

/// Reads one full `DescribeTargetHealth` result from a pinned, signed regional
/// Elastic Load Balancing v2 exchange. Instance targets require a separate
/// scoped EC2 route for primary private addresses.
pub struct TargetGroupHttp<'a> {
    api: Api<'a>,
    scope: TargetGroupScope,
    instances: Option<&'a Ec2Http<'a>>,
}

impl fmt::Debug for TargetGroupHttp<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("TargetGroupHttp")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<'a> TargetGroupHttp<'a> {
    /// Bind one regional exchange and an optional independent EC2 scope.
    ///
    /// # Errors
    /// The exchange is unprotected or the group ARN differs from the grant.
    pub fn new(
        call: &'a Call,
        exchange: &'a dyn HttpExchange,
        scope: TargetGroupScope,
        instances: Option<&'a Ec2Http<'a>>,
    ) -> Result<Self, SourceError> {
        let prefix = format!(
            "arn:aws:elasticloadbalancing:{}:{}:targetgroup/",
            scope.region, scope.account
        );
        let valid_group = scope
            .arn
            .strip_prefix(&prefix)
            .and_then(|resource| resource.split_once('/'))
            .is_some_and(|(name, id)| {
                !name.is_empty()
                    && name.len() <= 32
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    && id.len() == 16
                    && id.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
        if !exchange.protects_secrets()
            || !label(&scope.region)
            || scope.account.len() != 12
            || !scope.account.bytes().all(|byte| byte.is_ascii_digit())
            || !valid_group
            || instances.is_some_and(|reader| {
                reader.scope().account != scope.account || reader.scope().region != scope.region
            })
        {
            return Err(SourceError::Denied);
        }
        Ok(Self {
            api: Api::new(
                call,
                exchange,
                "elasticloadbalancing",
                &scope.region,
                "2015-12-01",
            ),
            scope,
            instances,
        })
    }

    fn group(&self) -> Result<Group, SourceError> {
        let result: Groups = self.api.read(
            "DescribeTargetGroups",
            vec![("TargetGroupArns.member.1".into(), self.scope.arn.clone())],
        )?;
        let listed = result.describe_target_groups_result;
        let mut groups = listed.target_groups.member.into_iter();
        let group = groups.next().ok_or(SourceError::Denied)?;
        if groups.next().is_some()
            || listed.next_marker.is_some()
            || group.target_group_arn != self.scope.arn
        {
            return Err(SourceError::Denied);
        }
        Ok(group)
    }

    fn row(
        &self,
        group: &Group,
        selected: &Selector,
        query: &Query,
        target: Registration,
    ) -> Result<Row, SourceError> {
        let (health, lifecycle) = target.target_health.state.projection();
        let registration = target.target;
        if registration.port == 0
            || matches!(query.port, Port::Fixed(port) if port != registration.port)
            || (!selected.ports.is_empty() && !selected.ports.contains(&registration.port))
        {
            return Err(SourceError::Unsupported);
        }
        let (address, entity, zone) = match group.target_type {
            TargetType::Ip => {
                let address: IpAddr = registration
                    .id
                    .parse()
                    .map_err(|_| SourceError::Unsupported)?;
                let entity = Entity {
                    id: address.to_string(),
                    incarnation: group.target_group_arn.clone(),
                    attachment: registration.port.to_string(),
                };
                (address, entity, registration.availability_zone)
            }
            TargetType::Instance => {
                let lookup = self.instances.ok_or(SourceError::Unsupported)?;
                let mut found =
                    lookup.target(&registration.id, query, &selected.space, registration.port)?;
                found.entity.attachment =
                    format!("{}/{}", found.entity.attachment, registration.port);
                (
                    found.socket.address,
                    found.entity,
                    registration.availability_zone.or(found.zone),
                )
            }
        };
        if address.is_ipv6() != (query.family == Family::V6) {
            return Err(SourceError::Unsupported);
        }
        let evidence = Digest::of(
            "estate.aws-target-registration",
            &(
                &group.target_group_arn,
                &entity,
                address,
                registration.port,
                &zone,
                health,
                lifecycle,
            ),
        )
        .map_err(|_| SourceError::Unsupported)?;
        Ok(Row {
            entity,
            socket: Socket {
                address,
                port: registration.port,
                transport: query.transport,
                space: selected.space.clone(),
                route_domain: query.spaces[&selected.space].route_domain,
            },
            health,
            lifecycle,
            site: query.scope.get("site").cloned(),
            zone,
            priority: None,
            weight: None,
            evidence: evidence.to_string(),
        })
    }
}

impl Reader for TargetGroupHttp<'_> {
    fn page(
        &mut self,
        question: &ReadQuestion<'_>,
        query: &Query,
        identity: Digest,
        next: Option<&str>,
        max_rows: usize,
    ) -> Result<Page, SourceError> {
        let binding = question.binding();
        if query.profile != Profile::TargetGroup
            || binding.scope != query.scope
            || [
                ("account", &self.scope.account),
                ("region", &self.scope.region),
                ("arn", &self.scope.arn),
            ]
            .iter()
            .any(|(key, value)| query.scope.get(*key) != Some(*value))
        {
            return Err(SourceError::Denied);
        }
        let selected: Selector =
            serde_json::from_value(query.selector.clone()).map_err(|_| SourceError::Unsupported)?;
        if next.is_some()
            || max_rows == 0
            || !query.spaces.contains_key(&selected.space)
            || selected.zone.as_ref().is_some_and(|zone| !label(zone))
            || selected.ports.contains(&0)
            || (query.port == Port::Reported && selected.ports.is_empty())
        {
            return Err(SourceError::Unsupported);
        }
        let group = self.group()?;
        if group.target_type != selected.target_type
            || !group.compatible(query.transport, query.family)
        {
            return Err(SourceError::Unsupported);
        }
        let valid_until = if group.target_type == TargetType::Instance {
            let reader = self.instances.ok_or(SourceError::Unsupported)?;
            let scope = reader.scope();
            if group.vpc_id != scope.vpc || scope.visibility != Visibility::Complete {
                return Err(SourceError::Denied);
            }
            self.scope.valid_until.min(scope.valid_until)
        } else {
            self.scope.valid_until
        };
        let observation: HealthResponse = self.api.read(
            "DescribeTargetHealth",
            vec![("TargetGroupArn".into(), self.scope.arn.clone())],
        )?;
        let registrations = observation
            .describe_target_health_result
            .target_health_descriptions
            .member;
        let generation = observation.response_metadata.request_id;
        if registrations.len() > max_rows
            || generation.is_empty()
            || generation.len() > 128
            || generation.chars().any(char::is_control)
        {
            return Err(SourceError::Unsupported);
        }
        let mut distinct = BTreeMap::new();
        for registration in registrations {
            let key = (registration.target.id.clone(), registration.target.port);
            if let Some(previous) = distinct.insert(key, registration.clone())
                && previous != registration
            {
                return Err(SourceError::Unsupported);
            }
        }
        let mut rows = Vec::new();
        for target in distinct.into_values() {
            let row = self.row(&group, &selected, query, target)?;
            if selected
                .zone
                .as_ref()
                .is_none_or(|zone| row.zone.as_ref() == Some(zone))
            {
                rows.push(row);
            }
        }
        if self.group()? != group {
            return Err(SourceError::Unsupported);
        }
        let visibility = if selected.zone.is_some() && self.scope.visibility == Visibility::Complete
        {
            Visibility::Filtered
        } else {
            self.scope.visibility
        };
        Ok(Page {
            source: binding.source.clone(),
            pin: binding.pin.clone(),
            scope: binding.scope.clone(),
            query: identity,
            generation,
            visibility,
            valid_until,
            next: None,
            rows,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    space: String,
    target_type: TargetType,
    zone: Option<String>,
    #[serde(default)]
    ports: BTreeSet<u16>,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum TargetType {
    Instance,
    Ip,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Groups {
    describe_target_groups_result: GroupResult,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GroupResult {
    target_groups: GroupList,
    next_marker: Option<String>,
}

#[derive(Deserialize)]
struct GroupList {
    #[serde(default)]
    member: Vec<Group>,
}

#[derive(Deserialize, Eq, PartialEq)]
#[serde(rename_all = "PascalCase")]
struct Group {
    target_group_arn: String,
    target_type: TargetType,
    vpc_id: String,
    protocol: String,
    ip_address_type: Option<String>,
}

impl Group {
    fn compatible(&self, transport: Transport, family: Family) -> bool {
        let protocol = match self.protocol.as_str() {
            "HTTP" | "HTTPS" | "TCP" | "TLS" => transport == Transport::Tcp,
            "UDP" => transport == Transport::Udp,
            "TCP_UDP" => true,
            _ => false,
        };
        protocol
            && matches!(
                (self.ip_address_type.as_deref(), family),
                (Some("ipv4") | None, Family::V4) | (Some("ipv6"), Family::V6)
            )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct HealthResponse {
    describe_target_health_result: HealthResult,
    response_metadata: Metadata,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct HealthResult {
    target_health_descriptions: Registrations,
}

#[derive(Deserialize)]
struct Registrations {
    #[serde(default)]
    member: Vec<Registration>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Metadata {
    request_id: String,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "PascalCase")]
struct Registration {
    target: Target,
    target_health: TargetHealth,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "PascalCase")]
struct Target {
    id: String,
    port: u16,
    availability_zone: Option<String>,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "PascalCase")]
struct TargetHealth {
    state: State,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum State {
    Healthy,
    Unhealthy,
    #[serde(rename = "unhealthy.draining")]
    UnhealthyDraining,
    Draining,
    Initial,
    Unused,
    Unavailable,
}

impl State {
    const fn projection(&self) -> (Health, Lifecycle) {
        match self {
            Self::Healthy => (Health::Ready, Lifecycle::Serving),
            Self::Unhealthy => (Health::Unhealthy, Lifecycle::Serving),
            Self::UnhealthyDraining => (Health::Unhealthy, Lifecycle::Terminating),
            Self::Draining => (Health::Unknown, Lifecycle::Terminating),
            Self::Initial | Self::Unused | Self::Unavailable => {
                (Health::Unknown, Lifecycle::Inactive)
            }
        }
    }
}

#[cfg(test)]
mod tests;

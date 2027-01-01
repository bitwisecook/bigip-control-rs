// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Equal-port handoff joins with separate deployment and local socket sets.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, SocketAddr},
};

use bigip_estate::{
    Prefix,
    definitions::{Digest, Location},
    inventory::Time,
};
use serde::Serialize;
use thiserror::Error;

use super::topology::{ListenerKey, ListenerKind, Projection};

/// The exact address space and attachment for a front end. An address or port
/// alone neither selects a producer nor proves the service reached it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Attachment {
    pub space: String,
    pub generation: u64,
    pub cohort: Digest,
    pub selection_epoch: u64,
    pub ipv6: bool,
    pub prefix: Prefix,
    /// A fixed or previously bound value. A late value requires a successor
    /// candidate even after the producer deploys successfully.
    pub approved: Option<IpAddr>,
}

/// Current exact relation between participating sites and release groups.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Membership {
    pub revision: Digest,
    pub complete: bool,
    pub by_site: BTreeMap<String, String>,
}

/// A producer's independently verified deployment state. A reported socket can
/// coexist with pending or failed deployment, and then cannot be consumed.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Deployment {
    Pending,
    Failed,
    Succeeded(Digest),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Reading {
    pub producer: ListenerKey,
    pub deployment: Deployment,
    pub value: Option<Socket>,
    pub valid_until: Time,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Socket {
    pub endpoint: SocketAddr,
    pub space: String,
    pub attachment_generation: u64,
    pub cohort: Digest,
    pub selection_epoch: u64,
    pub transport: String,
    pub authority: String,
    pub attachment_evidence: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum JoinState {
    WaitingDeployment(BTreeSet<ListenerKey>),
    FailedDeployment(BTreeSet<ListenerKey>),
    WaitingSocket(BTreeSet<ListenerKey>),
    NeedsSuccessor {
        material: Digest,
        sockets: BTreeMap<ListenerKey, Socket>,
    },
    Ready(BTreeMap<ListenerKey, Socket>),
}

#[derive(Debug, Error)]
pub enum JoinError {
    #[error("the required ingress release group or attachment is unresolved for {0}")]
    Unresolved(String),
    #[error("the output is outside the expected producer scope at {0:?}")]
    Scope(Box<ListenerKey>),
    #[error("the producer provided contradictory receipts at {0:?}")]
    Conflict(Box<ListenerKey>),
    #[error("the physical socket was supplied by more than one producer at {0:?}")]
    Duplicate(Box<ListenerKey>),
    #[error("the joined output has no canonical encoding")]
    Encoding,
}

/// Dependencies contributed by one qualified ingress join.
#[derive(Debug)]
pub struct GraphEdges {
    pub deployments: super::graph::Join,
    pub local_outputs: Vec<(super::graph::Dependency, Location)>,
}

/// The group must finish before this ingress operation can consume its own
/// local front ends. Both expected sets are frozen from the selected topology.
#[derive(Debug)]
pub struct Join {
    pub consumer: ListenerKey,
    pub group: BTreeSet<ListenerKey>,
    pub local: BTreeSet<ListenerKey>,
    pub material: Digest,
    attachments: BTreeMap<ListenerKey, Attachment>,
    port: u16,
    transport: String,
}

impl Join {
    /// Resolve one group's deployment dependencies and same-site socket set.
    ///
    /// # Errors
    /// Missing site relationships, mismatched selected outputs or an ambiguous
    /// cohort. No historical success may fill a missing membership row.
    pub fn freeze(
        projection: &Projection,
        consumer: &ListenerKey,
        membership: &Membership,
        attachments: &BTreeMap<ListenerKey, Attachment>,
    ) -> Result<Self, JoinError> {
        let gap = || JoinError::Unresolved(format!("{}/{}", consumer.site, consumer.name));
        let edge = projection
            .listeners
            .get(consumer)
            .filter(|listener| listener.key.kind == ListenerKind::Edge)
            .ok_or_else(gap)?;
        if !membership.complete || membership.by_site.keys().ne(projection.public_sites.iter()) {
            return Err(gap());
        }
        let name = membership
            .by_site
            .get(&consumer.site)
            .filter(|name| !name.is_empty())
            .ok_or_else(gap)?;
        let sites = membership
            .by_site
            .iter()
            .filter(|(_, group)| *group == name)
            .map(|(site, _)| site)
            .collect::<BTreeSet<_>>();
        let mut group = BTreeSet::new();
        let mut scopes = BTreeMap::new();
        let mut covered = BTreeSet::new();
        for (key, producer) in &projection.listeners {
            if key.kind != ListenerKind::Handoff
                || key.name != consumer.name
                || !sites.contains(&key.site)
            {
                continue;
            }
            let attachment = attachments
                .get(key)
                .filter(|scope| {
                    !scope.space.is_empty()
                        && scope.generation > 0
                        && scope.selection_epoch > 0
                        && scope.prefix.0.address.is_ipv6() == scope.ipv6
                        && scope
                            .approved
                            .is_none_or(|address| scope.prefix.0.contains(address))
                })
                .ok_or_else(gap)?;
            if edge.port != producer.port || edge.transport != producer.transport {
                return Err(gap());
            }
            group.insert(key.clone());
            scopes.insert(key.clone(), attachment.clone());
            covered.insert(&key.site);
        }
        if covered != sites {
            return Err(gap());
        }
        let local = group
            .iter()
            .filter(|key| key.site == consumer.site)
            .cloned()
            .collect();
        let material = Digest::of(
            "estate.ingress-join",
            &(
                projection.material,
                membership,
                consumer,
                &group,
                scopes.iter().collect::<Vec<_>>(),
            ),
        )
        .map_err(|_| JoinError::Encoding)?;
        Ok(Self {
            consumer: consumer.clone(),
            group,
            local,
            material,
            attachments: scopes,
            port: edge.port,
            transport: edge.transport.clone(),
        })
    }

    /// Bind the independently resolved deployment group and local output edges
    /// into a graph. Every handoff deployment contributes success, and only
    /// this site's producers contribute values to its ingress pool.
    ///
    /// # Errors
    /// A named deployment is missing or multiple selected producers map to the
    /// same deployment name.
    pub fn graph_edges(
        &self,
        names: &BTreeMap<ListenerKey, String>,
        source: &Location,
    ) -> Result<GraphEdges, JoinError> {
        let name = |key: &ListenerKey| {
            names
                .get(key)
                .filter(|name| !name.is_empty())
                .cloned()
                .ok_or_else(|| JoinError::Scope(Box::new(key.clone())))
        };
        let consumer = name(&self.consumer)?;
        let group = self
            .group
            .iter()
            .map(name)
            .collect::<Result<BTreeSet<_>, _>>()?;
        if group.len() != self.group.len() || group.contains(&consumer) {
            return Err(JoinError::Conflict(Box::new(self.consumer.clone())));
        }
        let edges = self
            .local
            .iter()
            .map(|key| {
                Ok((
                    super::graph::Dependency::Consumes {
                        producer: name(key)?,
                        output: "deployedFrontend".into(),
                        field: format!("members/{}", name(key)?),
                    },
                    source.clone(),
                ))
            })
            .collect::<Result<Vec<_>, JoinError>>()?;
        Ok(GraphEdges {
            deployments: super::graph::Join {
                consumer,
                members: group,
                relationship: self.material,
                complete: true,
                allowed_empty: None,
                source: source.clone(),
            },
            local_outputs: edges,
        })
    }

    /// Evaluate only this join's approved producers. Extra, stale and
    /// contradictory evidence cannot open a consumer.
    ///
    /// # Errors
    /// An output has another target or physical scope, or distinct producers
    /// claim the same local socket.
    pub fn evaluate(&self, readings: &[Reading], now: Time) -> Result<JoinState, JoinError> {
        let indexed = self.index(readings, now)?;
        let failed = self
            .group
            .iter()
            .filter(|key| {
                indexed
                    .get(*key)
                    .is_some_and(|row| row.deployment == Deployment::Failed)
            })
            .cloned()
            .collect::<BTreeSet<_>>();
        if !failed.is_empty() {
            return Ok(JoinState::FailedDeployment(failed));
        }
        let incomplete = self
            .group
            .iter()
            .filter(|key| {
                !indexed
                    .get(*key)
                    .is_some_and(|row| matches!(row.deployment, Deployment::Succeeded(_)))
            })
            .cloned()
            .collect::<BTreeSet<_>>();
        if !incomplete.is_empty() {
            return Ok(JoinState::WaitingDeployment(incomplete));
        }
        let mut missing = BTreeSet::new();
        let mut sockets = BTreeMap::new();
        let mut occupied = BTreeSet::new();
        let mut new_value = false;
        for key in &self.local {
            let Some(socket) = indexed[key].value.as_ref() else {
                missing.insert(key.clone());
                continue;
            };
            let wanted = &self.attachments[key];
            if !occupied.insert((&socket.space, socket.endpoint)) {
                return Err(JoinError::Duplicate(Box::new(key.clone())));
            }
            new_value |= wanted.approved != Some(socket.endpoint.ip());
            sockets.insert(key.clone(), socket.clone());
        }
        if !missing.is_empty() {
            return Ok(JoinState::WaitingSocket(missing));
        }
        if new_value {
            let values = sockets
                .iter()
                .map(|(key, socket)| (key, socket.endpoint))
                .collect::<Vec<_>>();
            let material = Digest::of("estate.ingress-material", &(self.material, values))
                .map_err(|_| JoinError::Encoding)?;
            return Ok(JoinState::NeedsSuccessor { material, sockets });
        }
        Ok(JoinState::Ready(sockets))
    }

    fn index<'a>(
        &self,
        readings: &'a [Reading],
        now: Time,
    ) -> Result<BTreeMap<ListenerKey, &'a Reading>, JoinError> {
        let mut indexed = BTreeMap::new();
        for reading in readings {
            let key = &reading.producer;
            let scope = self
                .attachments
                .get(key)
                .ok_or_else(|| JoinError::Scope(Box::new(key.clone())))?;
            if reading.valid_until <= now {
                continue;
            }
            if let Some(socket) = &reading.value
                && (scope.space != socket.space
                    || scope.generation != socket.attachment_generation
                    || scope.cohort != socket.cohort
                    || scope.selection_epoch != socket.selection_epoch
                    || scope.ipv6 != socket.endpoint.is_ipv6()
                    || !scope.prefix.0.contains(socket.endpoint.ip())
                    || key.authority != socket.authority
                    || self.port != socket.endpoint.port()
                    || self.transport != socket.transport)
            {
                return Err(JoinError::Scope(Box::new(key.clone())));
            }
            if indexed
                .insert(key.clone(), reading)
                .is_some_and(|prior| prior != reading)
            {
                return Err(JoinError::Conflict(Box::new(key.clone())));
            }
        }
        Ok(indexed)
    }
}

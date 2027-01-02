// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read-only qualification of routed BIG-IP egress alternatives.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, SocketAddr},
};

use bigip_estate::{
    definitions::Digest, inventory::Time, placement::qualification::MemberIdentity,
};
use serde::Serialize;
use thiserror::Error;

use super::graph::Fact;

/// Where a flow's source address is changed.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum Translation {
    None,
    Automap,
    Address(IpAddr),
}

/// The selected external pair, its floating next-hop and owned source address.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Pair {
    pub site: String,
    pub authority: String,
    pub owner: String,
    pub generation: u64,
    pub epoch: u64,
    pub transit: String,
    pub members: BTreeSet<MemberIdentity>,
    pub gateway: IpAddr,
    pub origin_source: IpAddr,
    pub priority: u16,
}

/// Scoped intended origin flow. More than one private or public backend can
/// qualify independently through the same externally managed route.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Flow {
    pub site: String,
    pub authority: String,
    pub source: IpAddr,
    pub transit: String,
    pub destinations: BTreeSet<SocketAddr>,
    pub attachment_generation: u64,
}

/// Exact pair membership, persistence and healthy-through-path evidence from
/// current independently identified peers.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PairReading {
    pub pair: Pair,
    pub current_owner: MemberIdentity,
    pub fresh_until: Time,
    pub peer_states: BTreeMap<MemberIdentity, PeerState>,
    pub last_hop_effective: bool,
    pub source_allowed: IpAddr,
    pub permitted_destinations: BTreeSet<SocketAddr>,
    pub health: ThroughPath,
    pub evidence: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PeerState {
    pub active: bool,
    pub saved: bool,
    pub revision: Digest,
}

/// A failed observation can make a pair ineligible independent of its own
/// management availability. A missing observation cannot prove failure.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum ThroughPath {
    Passed(BTreeMap<SocketAddr, Trace>),
    Failed(Digest),
    Unknown,
}

/// A bidirectional observation on the original connection and exact transit.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Trace {
    pub ingress: String,
    pub return_transit: String,
    pub gateway: IpAddr,
    pub return_authority: String,
    pub upstream_source: IpAddr,
    pub translated_source: IpAddr,
    pub original_destination: SocketAddr,
    pub return_destination: IpAddr,
    pub correlated: bool,
}

/// Current managed T2 or private configuration for this path. This includes
/// its own source translation and the effective native gateway choices.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Routing {
    pub flow: Flow,
    pub candidates: BTreeMap<u16, IpAddr>,
    pub active_gateway: Option<IpAddr>,
    pub direct_fallback: bool,
    pub source_translation: Translation,
    pub auto_last_hop: bool,
    pub fresh_until: Time,
}

#[derive(Debug, Error)]
pub enum EgressError {
    #[error("the alternative external egress pairs do not match the selected transit")]
    Selection,
    #[error("the managed route or source translation differs from the approved path")]
    Route,
    #[error("complete attributable evidence is missing for egress pair {0}")]
    Evidence(String),
    #[error("the current return flow or translated source differs for egress pair {0}")]
    ReturnPath(String),
    #[error("there is no qualified egress alternative")]
    Unavailable,
    #[error("the routed evidence cannot be represented")]
    Encoding,
}

/// A required read-only dependency. No route qualification can produce a
/// mutation for an external pair.
#[derive(Debug)]
pub struct Contract {
    flow: Flow,
    alternatives: [Pair; 2],
    identity: Digest,
}

#[derive(Debug)]
pub struct Verified {
    pub selected: String,
    pub ready: BTreeSet<String>,
    pub cut: Digest,
    pub fact: Fact,
}

impl Contract {
    /// Freeze two distinct same-site external pairs with ordered priorities.
    ///
    /// # Errors
    /// The flow, pair scope or fallback relationship is ambiguous.
    pub fn freeze(flow: Flow, primary: Pair, fallback: Pair) -> Result<Self, EgressError> {
        let alternatives = [primary, fallback];
        if flow.site.is_empty()
            || flow.authority.is_empty()
            || flow.transit.is_empty()
            || flow.attachment_generation == 0
            || flow.destinations.is_empty()
            || alternatives[0].priority <= alternatives[1].priority
            || alternatives[1].priority == 0
            || alternatives[0].authority == alternatives[1].authority
            || alternatives[0].gateway == alternatives[1].gateway
            || alternatives[0].origin_source == alternatives[1].origin_source
            || alternatives[0].members.iter().any(|first| {
                alternatives[1]
                    .members
                    .iter()
                    .any(|second| first.physical_id == second.physical_id)
            })
            || alternatives.iter().any(|pair| !valid_pair(pair, &flow))
        {
            return Err(EgressError::Selection);
        }
        let identity = Digest::of("estate.routed-egress", &(&flow, &alternatives))
            .map_err(|_| EgressError::Encoding)?;
        Ok(Self {
            flow,
            alternatives,
            identity,
        })
    }

    /// Verify both alternatives and the currently selected route. A gateway
    /// health check without original and return observations is insufficient.
    ///
    /// # Errors
    /// Missing, stale, contradictory or incorrectly scoped proof, an invalid
    /// source/return path, unsafe fallback or no qualified alternative.
    pub fn verify(
        &self,
        routing: &Routing,
        observations: &[PairReading],
        now: Time,
    ) -> Result<Verified, EgressError> {
        let candidates = self
            .alternatives
            .iter()
            .map(|pair| (pair.priority, pair.gateway))
            .collect::<BTreeMap<_, _>>();
        if routing.flow != self.flow
            || routing.fresh_until <= now
            || routing.candidates != candidates
            || routing.direct_fallback
            || routing.source_translation != Translation::None
            || !routing.auto_last_hop
        {
            return Err(EgressError::Route);
        }
        let recent = index(observations, &self.alternatives)?;
        let mut ready = BTreeSet::new();
        let mut winner = None;
        let mut evidence = BTreeMap::new();
        for pair in &self.alternatives {
            let reading = recent
                .get(pair.authority.as_str())
                .filter(|reading| reading.pair == *pair)
                .ok_or_else(|| EgressError::Evidence(pair.authority.clone()))?;
            if check_pair(&self.flow, pair, reading, now)? {
                ready.insert(pair.authority.clone());
                winner.get_or_insert(pair);
            }
            evidence.insert(pair.authority.as_str(), reading.evidence);
        }
        let winner = winner.ok_or(EgressError::Unavailable)?;
        if routing.active_gateway != Some(winner.gateway) {
            return Err(EgressError::Route);
        }
        let cut = Digest::of(
            "estate.routed-egress-evidence",
            &(self.identity, &evidence, routing),
        )
        .map_err(|_| EgressError::Encoding)?;
        Ok(Verified {
            selected: winner.authority.clone(),
            ready,
            cut,
            fact: Fact {
                predicate: self.identity,
                object: None,
            },
        })
    }
}

fn valid_pair(pair: &Pair, flow: &Flow) -> bool {
    pair.site == flow.site
        && pair.transit == flow.transit
        && pair.authority != flow.authority
        && !pair.authority.is_empty()
        && !pair.owner.is_empty()
        && pair.members.len() == 2
        && pair.generation > 0
        && pair.epoch > 0
        && pair.gateway.is_ipv6() == flow.source.is_ipv6()
        && pair.origin_source.is_ipv6() == flow.source.is_ipv6()
        && pair.origin_source != flow.source
        && pair
            .members
            .iter()
            .map(|member| &member.physical_id)
            .collect::<BTreeSet<_>>()
            .len()
            == 2
}

fn index<'a>(
    readings: &'a [PairReading],
    expected: &[Pair; 2],
) -> Result<BTreeMap<&'a str, &'a PairReading>, EgressError> {
    let mut indexed = BTreeMap::new();
    for reading in readings {
        let authority = reading.pair.authority.as_str();
        if !expected.iter().any(|pair| pair.authority == authority)
            || indexed
                .insert(authority, reading)
                .is_some_and(|prior| prior != reading)
        {
            return Err(EgressError::Evidence(authority.into()));
        }
    }
    Ok(indexed)
}

fn check_pair(
    flow: &Flow,
    pair: &Pair,
    reading: &PairReading,
    now: Time,
) -> Result<bool, EgressError> {
    let unknown = || EgressError::Evidence(pair.authority.clone());
    let active = reading
        .peer_states
        .get(&reading.current_owner)
        .filter(|state| state.active)
        .ok_or_else(unknown)?;
    if reading.fresh_until <= now
        || !reading.last_hop_effective
        || reading.source_allowed != flow.source
        || !flow.destinations.is_subset(&reading.permitted_destinations)
        || reading.peer_states.keys().ne(pair.members.iter())
        || reading.peer_states.iter().any(|(member, state)| {
            !state.saved
                || state.revision != active.revision
                || state.active != (member == &reading.current_owner)
        })
    {
        return Err(unknown());
    }
    match &reading.health {
        ThroughPath::Unknown => Err(unknown()),
        ThroughPath::Failed(_) => Ok(false),
        ThroughPath::Passed(paths) => {
            if paths.keys().ne(flow.destinations.iter())
                || paths.iter().any(|(destination, trace)| {
                    trace.ingress != flow.transit
                        || trace.return_transit != flow.transit
                        || trace.gateway != pair.gateway
                        || trace.return_authority != pair.authority
                        || trace.upstream_source != flow.source
                        || trace.translated_source != pair.origin_source
                        || trace.original_destination != *destination
                        || trace.return_destination != flow.source
                        || !trace.correlated
                })
            {
                return Err(EgressError::ReturnPath(pair.authority.clone()));
            }
            Ok(true)
        }
    }
}

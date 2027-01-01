// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The same fenced backend writer on every qualified private listener.

use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
};

use bigip_estate::{Prefix, definitions::Digest, inventory::Time};
use serde::Serialize;
use thiserror::Error;

/// The exact private listener and authorised caller networks on its selected
/// configuration authority. The network owner approves the allowed path.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Consumer {
    pub site: String,
    pub generation: u64,
    pub writer_epoch: u64,
    pub source_space: String,
    pub translated_sources: Vec<Prefix>,
    pub network_owner: Digest,
    pub max_rtt_micros: u64,
}

/// Pins the directory to one workload revision and to the qualified sites.
/// The backend value is the exact portable backend definition's digest.
#[derive(Debug)]
pub struct Requirement {
    pub assignment: Digest,
    pub population: Digest,
    pub backend: Digest,
    pub directory: Digest,
    pub port: u16,
    pub consumers: BTreeMap<String, Consumer>,
    pub private_spaces: BTreeMap<String, BTreeMap<String, Vec<Prefix>>>,
}

/// Database state measured at the writer endpoint with the expected
/// authentication and fencing authority. A read replica is not a writer.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Writer {
    pub identity: String,
    pub site: String,
    pub address_space: String,
    pub endpoint: SocketAddr,
    pub fence_epoch: u64,
    pub writable: bool,
    pub fence_proof: Digest,
}

#[derive(Debug)]
pub struct Directory {
    pub binding: Digest,
    pub backend: Digest,
    pub complete: bool,
    pub expires: Time,
    pub writers: Vec<Writer>,
}

/// The approved private path paired with an independent, correlated
/// observation of both directions at the selected writer's fencing epoch.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Trace {
    pub assignment: Digest,
    pub population: Digest,
    pub consumer: Consumer,
    pub source: IpAddr,
    pub destination: SocketAddr,
    pub destination_space: String,
    pub return_destination: IpAddr,
    pub return_authority: String,
    pub private_forward: bool,
    pub private_return: bool,
    pub rtt_micros: u64,
    pub fence_epoch: u64,
    pub proof: Digest,
    pub expires: Time,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Backend {
    pub writer: Writer,
    pub egress_proof: Digest,
    pub expires: Time,
}

/// Verified material tied to one immutable assignment and sealed inventory.
#[derive(Debug)]
pub struct Verified {
    assignment: Digest,
    population: Digest,
    backend: Digest,
    consumers: BTreeMap<String, (Consumer, Backend)>,
}

#[derive(Debug, Error)]
pub enum PrivatePathError {
    #[error(
        "the directory did not prove exactly one current fenced writer in a permitted private space"
    )]
    Writer,
    #[error("the network owner did not prove the exact private path for {0}")]
    Path(String),
    #[error("one approved private path description is missing or ambiguous")]
    Scope,
}

impl Requirement {
    /// Check the same writer identity and port against the route and caller
    /// restrictions at all consumers, including the writer's own site.
    ///
    /// # Errors
    /// Unknown or non-writable primary, changed fencing epoch, missing or
    /// foreign route, incorrect return hop, or stale evidence.
    pub fn verify(
        &self,
        directory: &Directory,
        traces: &BTreeMap<String, Trace>,
        now: Time,
    ) -> Result<Verified, PrivatePathError> {
        let [writer] = directory.writers.as_slice() else {
            return Err(PrivatePathError::Writer);
        };
        if !directory.complete
            || directory.binding != self.directory
            || directory.backend != self.backend
            || directory.expires <= now
            || writer.identity.is_empty()
            || writer.fence_epoch == 0
            || !writer.writable
            || !self.valid_socket(writer)
        {
            return Err(PrivatePathError::Writer);
        }
        if self.consumers.is_empty() || self.consumers.keys().ne(traces.keys()) {
            return Err(PrivatePathError::Scope);
        }
        let consumers = self
            .consumers
            .iter()
            .map(|(authority, consumer)| {
                let trace = &traces[authority];
                if !self.valid_path(authority, consumer, trace, writer, now) {
                    return Err(PrivatePathError::Path(authority.clone()));
                }
                Ok((
                    authority.clone(),
                    (
                        consumer.clone(),
                        Backend {
                            writer: writer.clone(),
                            egress_proof: trace.proof,
                            expires: directory.expires.min(trace.expires),
                        },
                    ),
                ))
            })
            .collect::<Result<_, _>>()?;
        Ok(Verified {
            assignment: self.assignment,
            population: self.population,
            backend: self.backend,
            consumers,
        })
    }

    fn valid_socket(&self, writer: &Writer) -> bool {
        let address = writer.endpoint.ip();
        self.port != 0
            && writer.endpoint.port() == self.port
            && !address.is_unspecified()
            && !address.is_multicast()
            && !address.is_loopback()
            && self
                .private_spaces
                .get(&writer.site)
                .and_then(|spaces| spaces.get(&writer.address_space))
                .is_some_and(|networks| networks.iter().any(|network| network.0.contains(address)))
    }

    fn valid_path(
        &self,
        authority: &str,
        consumer: &Consumer,
        trace: &Trace,
        writer: &Writer,
        now: Time,
    ) -> bool {
        !authority.is_empty()
            && !consumer.site.is_empty()
            && consumer.generation > 0
            && consumer.writer_epoch > 0
            && !consumer.source_space.is_empty()
            && consumer.max_rtt_micros > 0
            && trace.assignment == self.assignment
            && trace.population == self.population
            && trace.consumer == *consumer
            && trace.destination == writer.endpoint
            && trace.destination_space == writer.address_space
            && trace.private_forward
            && trace.private_return
            && trace.fence_epoch == writer.fence_epoch
            && trace.rtt_micros <= consumer.max_rtt_micros
            && trace.expires > now
            && trace.return_destination == trace.source
            && trace.return_authority == authority
            && consumer
                .translated_sources
                .iter()
                .any(|prefix| prefix.0.contains(trace.source))
    }
}

impl Verified {
    pub(super) fn for_listener(
        &self,
        assignment: Digest,
        population: Digest,
        backend: Digest,
        site: &str,
        stamp: &bigip_estate::placement::qualification::AuthorityStamp,
        now: Time,
    ) -> Option<&Backend> {
        let (consumer, backend_projection) = self.consumers.get(&stamp.authority)?;
        (self.assignment == assignment
            && self.population == population
            && self.backend == backend
            && consumer.site == site
            && consumer.generation == stamp.target_generation
            && consumer.writer_epoch == stamp.writer_epoch
            && backend_projection.expires > now)
            .then_some(backend_projection)
    }
}

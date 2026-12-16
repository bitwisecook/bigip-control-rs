// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Host names, and the translations between clients and devices.

use std::{collections::VecDeque, net::IpAddr};

use ipnet::IpNet;

use super::{INTERNET, Snapshot, plane::Entry, space_name};
use crate::{DnsZone, Endpoint, Error, Flow, Nat, address::translate, field::Known};

/// A longer chain of translations is a cycle.
const MAX_TRANSLATIONS: usize = 8;

/// What a translation does with the destination of a flow.
pub(super) enum Inward {
    To(Endpoint),
    Ignored,
    /// The host must answer first.
    Unknown,
}

impl Snapshot {
    /// The addresses that clients use for a host name, from the function of its
    /// DNS zone.
    ///
    /// # Errors
    /// Returns an error if no zone has the name, or if its function fails or
    /// gives no address. Returns [`Error::Asks`] if the host must answer first.
    pub fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, Error> {
        match self.look_up(host)? {
            Some((_, addresses)) => Ok(addresses),
            None => Error::invalid(format!("no dns-zone has records for {host}")),
        }
    }

    /// The flow to a host name from the space of its clients.
    ///
    /// # Errors
    /// Returns the errors of [`Snapshot::resolve`].
    pub fn flow_to(&self, host: &str, port: u16) -> Result<Flow, Error> {
        let addresses = self.resolve(host)?;
        let space = self
            .zone_of(host, |_| true)
            .map(|zone| space_name(zone.space.text()));
        let destination = Endpoint::new(addresses[0], Some(port));
        Ok(Flow::new(space.unwrap_or(INTERNET), destination).host(host))
    }

    /// The addresses that clients in another space use for an inside address,
    /// through all translations.
    ///
    /// # Errors
    /// Returns an error if a function fails, or if the host must answer first.
    pub fn publish(
        &self,
        space: &str,
        inside: impl Into<Endpoint>,
        clients: &str,
    ) -> Result<Vec<Endpoint>, Error> {
        let mut open = VecDeque::from([(space, inside.into(), 0)]);
        let mut found = Vec::new();
        while let Some((here, at, depth)) = open.pop_front() {
            if here == clients {
                if !found.contains(&at) {
                    found.push(at);
                }
                continue;
            }
            let Some(plane) = self.planes.get(here) else {
                continue;
            };
            if depth == MAX_TRANSLATIONS {
                continue;
            }
            let known = plane.find(at.address).filter_map(|entry| match entry {
                Entry::Inside(nat) => Some(nat),
                _ => None,
            });
            for nat in known.chain(plane.unknown_inside.iter().copied()) {
                let nat = &self.nats[nat];
                // A question without a port is about each port of the address.
                if at.port.is_some()
                    && nat
                        .inside_port
                        .known()
                        .is_some_and(|port| Some(*port) != at.port)
                {
                    continue;
                }
                for outside in self.outward(nat, at)? {
                    open.push_back((space_name(nat.outside_space.text()), outside, depth + 1));
                }
            }
        }
        self.answers.settle()?;
        Ok(found)
    }

    fn outward(&self, nat: &Nat, at: Endpoint) -> Result<Vec<Endpoint>, Error> {
        if let Some(call) = &nat.publish {
            let found = self.answers.ask_all::<Endpoint>("nat publish", call, &at)?;
            let keep_port =
                |outside: Endpoint| Endpoint::new(outside.address, outside.port.or(at.port));
            return Ok(found.into_iter().map(keep_port).collect());
        }
        let address = match (nat.inside.known(), nat.outside.known()) {
            (Some(inside), Some(outside)) => translate(at.address, inside.0, outside.0),
            _ => at.address,
        };
        let port = nat.outside_port.known().copied().or(at.port);
        Ok(vec![Endpoint::new(address, port)])
    }

    pub(super) fn inward(&self, nat: &Nat, flow: &Flow) -> Result<Inward, Error> {
        let to = flow.destination;
        if nat
            .outside_port
            .known()
            .is_some_and(|port| Some(*port) != to.port)
        {
            return Ok(Inward::Ignored);
        }
        if let Some(call) = &nat.translate {
            let inside = self
                .answers
                .ask::<Option<Endpoint>>("nat translate", call, flow)?;
            let keep_port = |inside: Endpoint| Endpoint {
                port: inside.port.or(to.port),
                ..inside
            };
            return Ok(match inside {
                None => Inward::Unknown,
                Some(None) => Inward::Ignored,
                Some(Some(inside)) => Inward::To(keep_port(inside)),
            });
        }
        let address = match (nat.outside.known(), nat.inside.known()) {
            (Some(outside), Some(inside)) => translate(to.address, outside.0, inside.0),
            _ => to.address,
        };
        let port = nat.inside_port.known().copied().or(to.port);
        Ok(Inward::To(Endpoint::new(address, port)))
    }

    /// The address on the device for an address that clients use.
    pub(super) fn arrive(&self, space: &str, address: IpAddr, host: &str) -> Result<IpAddr, Error> {
        let mut flow = Flow::new(space, address).host(host);
        'translations: for _ in 0..MAX_TRANSLATIONS {
            let Some(plane) = self.planes.get(&flow.space) else {
                break;
            };
            let known = plane
                .find(flow.destination.address)
                .filter_map(|entry| match entry {
                    Entry::Outside(nat) => Some(nat),
                    _ => None,
                });
            for nat in known.chain(plane.unknown_outside.iter().copied()) {
                let nat = &self.nats[nat];
                let inside = self.inward(nat, &flow)?;
                self.answers.settle()?;
                if let Inward::To(inside) = inside {
                    space_name(nat.inside_space.text()).clone_into(&mut flow.space);
                    flow.destination = inside;
                    continue 'translations;
                }
            }
            break;
        }
        Ok(flow.destination.address)
    }

    /// The addresses of a host name, and the space in which clients use them.
    /// `None` means that no zone with a function has the name.
    pub(super) fn look_up(&self, host: &str) -> Result<Option<(&str, Vec<IpAddr>)>, Error> {
        let zone = self.zone_of(host, |zone| zone.records.is_some());
        let Some((zone, call)) = zone.and_then(|zone| Some((zone, zone.records.as_ref()?))) else {
            return Ok(None);
        };
        let found = self
            .answers
            .ask_all::<IpAddr>("dns-zone records", call, &host)?;
        self.answers.settle()?;
        if found.is_empty() {
            return Error::invalid(format!("{} gives no address for {host}", call.name()));
        }
        Ok(Some((space_name(zone.space.text()), found)))
    }

    /// The smallest zone that has a host name.
    fn zone_of(&self, host: &str, wanted: impl Fn(&DnsZone) -> bool) -> Option<&DnsZone> {
        let host = host.to_ascii_lowercase();
        let contains = |zone: &str| {
            let rest = host.strip_suffix(&zone.to_ascii_lowercase());
            rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        };
        self.zones
            .iter()
            .filter(|zone| contains(&zone.name) && wanted(zone))
            .max_by_key(|zone| zone.name.len())
    }

    /// The space of the clients of an application: the space of its DNS zone, or
    /// else the internet.
    pub(super) fn clients(&self, hosts: &[String]) -> &str {
        hosts
            .iter()
            .find_map(|host| {
                self.zone_of(host, |zone| zone.space.is_some())?
                    .space
                    .text()
            })
            .unwrap_or(INTERNET)
    }

    /// Returns true if a translation is between a space and its clients.
    pub(super) fn is_translated(&self, space: &str, clients: &str) -> bool {
        let mut nats = self.nats.iter();
        space != clients && nats.any(|nat| space_name(nat.inside_space.text()) == space)
    }

    /// The range that servers see for a range of sources.
    pub(super) fn source_range(&self, space: Option<&str>, sources: IpNet) -> IpNet {
        let range = |nat: &Nat| {
            let (inside, outside) = (nat.inside.known()?.0, nat.outside.known()?.0);
            let applies =
                Some(space_name(nat.inside_space.text())) == space && inside.contains(&sources);
            let network = applies.then(|| translate(sources.network(), inside, outside))?;
            let free = sources.max_prefix_len() - sources.prefix_len();
            let length = outside.max_prefix_len().checked_sub(free)?;
            IpNet::new(network, length).ok()
        };
        self.nats.iter().find_map(range).unwrap_or(sources)
    }

    /// The source of a flow after its device. The flow must have a device.
    pub(super) fn source_after(&self, flow: &Flow) -> Result<Option<IpAddr>, Error> {
        let device = flow.at.as_deref().and_then(|at| self.device(at));
        let (Some(source), Some(device)) = (flow.source, device) else {
            return Ok(flow.source);
        };
        for snat in self.snats.iter().filter(|snat| snat.applies_to(&[device])) {
            let snat = &snat.item;
            let sources = snat.sources.list();
            if !sources.is_empty() && !sources.iter().any(|range| range.contains(&source)) {
                continue;
            }
            if let Some(call) = &snat.choose {
                match self
                    .answers
                    .ask::<Option<IpAddr>>("snat choose", call, flow)?
                {
                    Some(Some(source)) => return Ok(Some(source)),
                    _ => continue,
                }
            }
            if let Some(to) = snat.to.list().first() {
                return Ok(Some(to.addr()));
            }
        }
        Ok(flow.source)
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::VecDeque, net::IpAddr};

use super::{Set, Snapshot, plane::Entry, plane::Plane, publish::Inward, space_name};
use crate::{Advertise, Error, Flow, Hop, Labels, Listener, Nat, Over, Route, Step, field::Known};

/// Traffic that goes through more devices is in a loop.
const MAX_HOPS: usize = 16;

impl Snapshot {
    /// Follows traffic through translations, listeners and routes.
    ///
    /// # Errors
    /// Returns an error if a function fails, or if the host must answer first.
    pub fn trace(&self, flow: &Flow) -> Result<Vec<Hop>, Error> {
        let mut tracer = Tracer {
            snapshot: self,
            hops: Vec::new(),
            open: VecDeque::from([(flow.clone(), None, 0)]),
        };
        while let Some((flow, after, depth)) = tracer.open.pop_front() {
            tracer.visit(&flow, after, depth)?;
        }
        self.answers.settle()?;
        Ok(tracer.hops)
    }

    /// The devices that traffic from one device can arrive at in a space. The
    /// set is empty if no link limits the traffic.
    fn near(&self, device: usize, space: &str) -> Set {
        let from: Set = [device].into_iter().collect();
        let mut found = Set::default();
        for link in &self.links {
            let here = link.into_space.text().is_none_or(|into| into == space);
            if here
                && self.names[&link.from].contains(device)
                && let Some(devices) = self.reach(&from, &link.from, &link.to)
            {
                found.extend(&devices);
            }
        }
        found
    }

    /// Returns false if the device has another value of one of the labels.
    fn is_within(&self, device: usize, within: &Labels) -> bool {
        let labels = self.device_labels(device);
        within.iter().all(|(name, value)| {
            let own = labels.and_then(|labels| labels.get(name));
            own.is_none_or(|own| own == value)
        })
    }
}

/// Compares host names as DNS does. A name can start with `*`.
fn accepts(listener: &Listener, host: Option<&str>) -> bool {
    let matches = |name: &String| {
        let (name, host) = (name.to_ascii_lowercase(), host.map(str::to_ascii_lowercase));
        host.is_some_and(|host| {
            let end = name.strip_prefix('*');
            name == host || end.is_some_and(|end| host.ends_with(end))
        })
    };
    listener.names.is_none() || listener.names.list().iter().any(matches)
}

struct Tracer<'a> {
    snapshot: &'a Snapshot,
    hops: Vec<Hop>,
    /// Each flow, the hop before it, and the number of hops so far.
    open: VecDeque<(Flow, Option<usize>, usize)>,
}

impl<'a> Tracer<'a> {
    fn hop(&mut self, flow: &Flow, after: Option<usize>, does: Step, item: String) -> usize {
        self.hops.push(Hop {
            space: flow.space.clone(),
            source: flow.source,
            destination: flow.destination,
            does,
            item,
            after,
        });
        self.hops.len() - 1
    }

    fn visit(&mut self, flow: &Flow, after: Option<usize>, depth: usize) -> Result<(), Error> {
        if depth == MAX_HOPS {
            let reason = format!("more than {MAX_HOPS} hops");
            self.hop(flow, after, Step::Stops, reason);
            return Ok(());
        }
        let Some(plane) = self.snapshot.planes.get(&flow.space) else {
            let reason = format!("nothing in the estate is in the space {}", flow.space);
            self.hop(flow, after, Step::Stops, reason);
            return Ok(());
        };
        let listeners = self.listeners(plane, flow);
        if !listeners.is_empty() {
            return self.listen(&listeners, flow, after, depth);
        }
        let unknown = plane.unknown_outside.iter().map(|nat| Entry::Outside(*nat));
        for entry in unknown.chain(plane.find(flow.destination.ip())) {
            let done = match entry {
                Entry::Outside(nat) => {
                    self.translate(&self.snapshot.nats[nat], flow, after, depth)?
                }
                Entry::Route(route) => {
                    self.route(&self.snapshot.routes[route], plane, flow, after, depth)?
                }
                Entry::Network(network) => {
                    let network = &self.snapshot.networks[network];
                    let name = network.name.text().map(str::to_owned);
                    let name = name.unwrap_or_else(|| network.prefix.to_string());
                    self.hop(flow, after, Step::Reaches, name);
                    true
                }
                Entry::Interface(interface) => {
                    let interface = &self.snapshot.interfaces[interface];
                    let name = format!("{} {}", interface.device, interface.name);
                    self.hop(flow, after, Step::Reaches, name);
                    true
                }
                Entry::Inside(_) => false,
            };
            if done {
                return Ok(());
            }
        }
        self.hop(flow, after, Step::Stops, "no route".to_owned());
        Ok(())
    }

    /// The listeners for the destination, on devices where the flow can arrive.
    fn listeners(&self, plane: &Plane, flow: &Flow) -> Vec<&'a Listener> {
        let snapshot = self.snapshot;
        let device = flow.at.as_deref().and_then(|at| snapshot.device(at));
        let near = device.map(|device| snapshot.near(device, &flow.space));
        let gets = |listener: &&Listener| {
            let Some(here) = snapshot.device(&listener.device) else {
                return false;
            };
            let linked = near
                .as_ref()
                .is_none_or(|near| near.is_empty() || near.contains(here));
            let advertised = device.is_some() || !listener.withdrawn;
            advertised && device != Some(here) && linked && snapshot.is_within(here, &flow.within)
        };
        let all = plane.listeners(flow.destination).iter();
        all.map(|index| &snapshot.listeners[*index])
            .filter(gets)
            .collect()
    }

    fn listen(
        &mut self,
        listeners: &[&'a Listener],
        flow: &Flow,
        after: Option<usize>,
        depth: usize,
    ) -> Result<(), Error> {
        let host = flow.host.as_deref();
        let mut accepting: Vec<_> = listeners
            .iter()
            .copied()
            .filter(|listener| accepts(listener, host))
            .collect();
        if accepting.iter().any(|listener| listener.names.is_some()) {
            accepting.retain(|listener| listener.names.is_some());
        }
        if accepting.is_empty() {
            let host = host.unwrap_or("name of the request");
            let reason = format!("no application at {} has the host {host}", flow.destination);
            self.hop(flow, after, Step::Stops, reason);
            return Ok(());
        }
        for listener in accepting {
            self.enter(listener, flow, after, depth)?;
        }
        Ok(())
    }

    /// Goes from a listener to its targets.
    fn enter(
        &mut self,
        listener: &'a Listener,
        flow: &Flow,
        after: Option<usize>,
        depth: usize,
    ) -> Result<(), Error> {
        let snapshot = self.snapshot;
        let Some(device) = snapshot.device(&listener.device) else {
            return Ok(());
        };
        let name = |listener: &Listener| format!("{} {}", listener.device, listener.object);
        let hop = self.hop(flow, after, Step::Listens, name(listener));
        let mut flow = flow.clone();
        flow.at = Some(listener.device.clone());
        flow.source = snapshot.source_after(&flow)?;

        let starts = |link: &&crate::Link| snapshot.names[&link.from].contains(device);
        let mut links = snapshot.links.iter().filter(starts);
        if links
            .clone()
            .any(|link| link.over.known() == Some(&Over::Virtual))
        {
            let inner = snapshot.listeners.iter().filter(|inner| {
                inner.device == listener.device
                    && inner.address.is_none()
                    && accepts(inner, flow.host.as_deref())
            });
            for inner in inner {
                let hop = self.hop(&flow, Some(hop), Step::Listens, name(inner));
                self.send(inner, &flow, hop, depth);
            }
        }
        if let Some(link) = links.find(|link| link.same_address) {
            let mut next = flow.clone();
            if let Some(space) = link.into_space.text() {
                space.clone_into(&mut next.space);
            }
            self.open.push_back((next, Some(hop), depth + 1));
        }
        self.send(listener, &flow, hop, depth);
        Ok(())
    }

    fn send(&mut self, listener: &Listener, flow: &Flow, hop: usize, depth: usize) {
        let device = flow.at.as_deref().and_then(|at| self.snapshot.device(at));
        for target in listener.targets.list() {
            let mut next = flow.clone();
            let space = device
                .and_then(|device| self.snapshot.space_of(device, target.address.route_domain));
            if let Some(space) = space {
                space.clone_into(&mut next.space);
            }
            next.destination = *target;
            self.open.push_back((next, Some(hop), depth + 1));
        }
    }

    /// Returns false if the translation does not apply.
    fn translate(
        &mut self,
        nat: &Nat,
        flow: &Flow,
        after: Option<usize>,
        depth: usize,
    ) -> Result<bool, Error> {
        let inside = match self.snapshot.inward(nat, flow)? {
            Inward::Unknown => return Ok(true),
            Inward::Ignored => return Ok(false),
            Inward::To(inside) => inside,
        };
        let hop = self.hop(flow, after, Step::Translates, nat.name.clone());
        let mut next = flow.clone();
        space_name(nat.inside_space.text()).clone_into(&mut next.space);
        next.destination = inside;
        next.at = None;
        self.open.push_back((next, Some(hop), depth + 1));
        Ok(true)
    }

    /// Returns false if the route does not apply to the flow.
    fn route(
        &mut self,
        route: &Route,
        plane: &Plane,
        flow: &Flow,
        after: Option<usize>,
        depth: usize,
    ) -> Result<bool, Error> {
        let snapshot = self.snapshot;
        let device = flow.at.as_deref().and_then(|at| snapshot.device(at));
        let has = |names: &[String], device: usize| {
            let mut sets = names.iter().filter_map(|name| snapshot.names.get(name));
            sets.any(|set| set.contains(device))
        };
        if route.on.is_some() && !device.is_some_and(|device| has(route.on.list(), device)) {
            return Ok(false);
        }
        let via = match &route.next {
            None => route.via.list().to_vec(),
            Some(call) => match snapshot
                .answers
                .ask::<Vec<String>>("route next", call, flow)?
            {
                Some(via) => via,
                None => return Ok(true),
            },
        };
        // The next hop does not use its own route.
        if route.into_space.is_none() && device.is_some_and(|device| has(&via, device)) {
            return Ok(false);
        }
        let next = self.next_device(&via, route, flow);
        if next.is_none() && route.within.is_some() {
            return Ok(false);
        }
        let to = flow.destination;
        let one_by_one = route.advertise.known() == Some(&Advertise::Address);
        if device.is_none() && one_by_one && plane.has_listener(to.ip()) {
            let reason = format!("no {} here advertises {}", via.join(", "), to.address);
            self.hop(flow, after, Step::Stops, reason);
            return Ok(true);
        }
        let unit = next.map(|next| &snapshot.ltm.all[snapshot.ltm.of[next]]);
        let item = match (unit.and_then(|unit| Some((unit, unit.floating?))), next) {
            (Some((unit, floating)), _) => format!("{} at {floating}", unit.name),
            (None, Some(next)) => snapshot.name(next).to_owned(),
            (None, None) => via.join(", "),
        };
        let hop = self.hop(flow, after, Step::Routes, item);
        if next.is_none() && route.into_space.is_none() {
            return Ok(true);
        }
        let mut onward = flow.clone();
        onward.at = next.map(|next| snapshot.name(next).to_owned());
        onward.source = snapshot.source_after(&onward)?;
        if let Some(space) = route.into_space.text() {
            let outside = |source: IpAddr| {
                let range = snapshot.source_range(Some(&flow.space), source.into());
                range.addr()
            };
            onward.source = onward.source.map(outside);
            space.clone_into(&mut onward.space);
        }
        self.open.push_back((onward, Some(hop), depth + 1));
        Ok(true)
    }

    /// The first next hop that the flow can arrive at.
    fn next_device(&self, via: &[String], route: &Route, flow: &Flow) -> Option<usize> {
        let snapshot = self.snapshot;
        let device = flow.at.as_deref().and_then(|at| snapshot.device(at));
        let near = device.map(|device| snapshot.near(device, &flow.space));
        let near = near.filter(|near| !near.is_empty());
        via.iter()
            .filter_map(|name| snapshot.names.get(name))
            .find_map(|devices| {
                let devices = near
                    .as_ref()
                    .map_or_else(|| devices.clone(), |near| devices.and(near));
                let devices = snapshot.with_labels(devices, route.within.known());
                devices
                    .iter()
                    .find(|next| snapshot.is_within(*next, &flow.within))
            })
    }
}

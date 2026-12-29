// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{HashMap, HashSet, VecDeque};

use super::{Members, Plane, Scoped, Set, Snapshot, Units, plane::Entry, space_name};
use crate::{
    Answer, Configures, Custom, Device, DnsZone, Error, Estate, Field, Folder, Group, Interface,
    Item, Labels, Limit, Link, Listener, Lookup, Nat, Network, Role, RoleBy, Route, Rule, Site,
    Snat, Space, SyncMode, Use, Violation, Zone, call::Answers, field::Known,
};

/// How deep the statements of the user can return other statements.
const MAX_DEPTH: usize = 16;

impl Estate {
    /// Makes the snapshot.
    ///
    /// # Errors
    /// Returns an error if the definition has faults, if a function fails, or if
    /// a `device` rule finds a fault. Returns [`Error::Asks`] if the host must
    /// answer questions first.
    pub fn snapshot(&self, answers: impl IntoIterator<Item = Answer>) -> Result<Snapshot, Error> {
        let answers = Answers::new(answers);
        let mut items = Items::default();
        items.collect(self, &answers)?;
        answers.settle()?;
        let mut builder = Builder {
            snapshot: Snapshot {
                answers,
                ..Snapshot::default()
            },
            ..Builder::default()
        };
        builder.build(items)?;
        builder.snapshot.examine_devices()?;
        Ok(builder.snapshot)
    }
}

#[derive(Default)]
struct Items {
    spaces: Vec<Space>,
    sites: Vec<Site>,
    zones: Vec<Zone>,
    networks: Vec<Network>,
    devices: Vec<Device>,
    groups: Vec<Group>,
    roles: Vec<Role>,
    links: Vec<Link>,
    routes: Vec<Route>,
    nats: Vec<Nat>,
    snats: Vec<Snat>,
    dns_zones: Vec<DnsZone>,
    providers: Vec<crate::Provider>,
    interfaces: Vec<Interface>,
    listeners: Vec<Listener>,
    folders: Vec<Folder>,
    customs: Vec<Custom>,
    limits: Vec<Limit>,
    rules: Vec<Rule>,
    lookups: Vec<Lookup>,
}

impl Items {
    fn collect(&mut self, estate: &Estate, answers: &Answers) -> Result<(), Error> {
        let mut open: VecDeque<_> = estate.items.iter().map(|item| (item.clone(), 0)).collect();
        while let Some((mut item, depth)) = open.pop_front() {
            item.settle(answers)?;
            match item {
                Item::Use(statement) => {
                    for item in expand(&statement, depth, answers)?.into_iter().rev() {
                        open.push_front((item, depth + 1));
                    }
                }
                Item::Space(item) => self.spaces.push(*item),
                Item::Site(item) => self.sites.push(*item),
                Item::Zone(item) => self.zones.push(*item),
                Item::Network(item) => self.networks.push(*item),
                Item::Device(item) => self.devices.push(*item),
                Item::Group(item) => self.groups.push(*item),
                Item::Role(item) => self.roles.push(*item),
                Item::Link(item) => self.links.push(*item),
                Item::Route(item) => self.routes.push(*item),
                Item::Nat(item) => self.nats.push(*item),
                Item::Snat(item) => self.snats.push(*item),
                Item::DnsZone(item) => self.dns_zones.push(*item),
                Item::Provider(item) => self.providers.push(*item),
                Item::Interface(item) => self.interfaces.push(*item),
                Item::Listener(item) => self.listeners.push(*item),
                Item::Folder(item) => self.folders.push(*item),
                Item::Custom(item) => self.customs.push(*item),
                Item::Limit(item) => self.limits.push(*item),
                Item::Rule(item) => self.rules.push(*item),
                Item::Lookup(item) => self.lookups.push(*item),
            }
        }
        Ok(())
    }
}

/// Gets the items of a statement of the user. They have the origin of the
/// statement if they have none.
fn expand(statement: &Use, depth: usize, answers: &Answers) -> Result<Vec<Item>, Error> {
    let name = statement.function.name();
    if depth == MAX_DEPTH {
        return Error::invalid(format!("{name} returns statements without end"));
    }
    let items = answers.ask::<Vec<Item>>("statement", &statement.function, &statement.options)?;
    Ok(items.unwrap_or_default())
}

#[derive(Default)]
struct Groups {
    all: Vec<Members>,
    /// The group of each device that has one.
    of: HashMap<usize, usize>,
}

impl Groups {
    /// Adds one unit for each device that has no group.
    fn units(self, devices: &[Device]) -> Units {
        let Self {
            mut all,
            of: groups,
        } = self;
        let mut of = Vec::with_capacity(devices.len());
        for (index, device) in devices.iter().enumerate() {
            of.push(groups.get(&index).copied().unwrap_or(all.len()));
            if !groups.contains_key(&index) {
                all.push(Members {
                    name: device.name.clone(),
                    devices: vec![index],
                    writer: None,
                    floating: None,
                });
            }
        }
        Units { all, of }
    }
}

#[derive(Default)]
struct Builder {
    snapshot: Snapshot,
    /// Where each device, group and role is in the definition.
    origins: HashMap<String, String>,
    zones: Vec<String>,
    wrong: Vec<String>,
}

fn at(origin: Option<&str>) -> &str {
    origin.unwrap_or("no origin")
}

impl Builder {
    fn build(&mut self, items: Items) -> Result<(), Error> {
        for space in items.spaces {
            let route_domain = space.route_domain.known().copied();
            if self
                .snapshot
                .spaces
                .insert(space.name.clone(), route_domain)
                .is_some()
            {
                self.wrong.push(format!(
                    "the space {} is there twice ({})",
                    space.name,
                    at(space.origin.as_deref())
                ));
            }
        }
        self.zones = items.zones.into_iter().map(|zone| zone.name).collect();
        self.devices(items.devices, &items.sites);
        self.groups(&items.groups);
        self.roles(items.roles)?;
        self.links(items.links)?;
        self.networks(items.networks, items.interfaces);
        self.routes(items.routes);
        self.nats(items.nats);
        self.listeners(items.listeners);
        self.scoped(items.snats, items.limits, items.folders);
        self.customs(items.customs);
        for zone in &items.dns_zones {
            let what = format!("dns-zone {}, {}", zone.name, at(zone.origin.as_deref()));
            self.find(zone.by.text(), &what);
            self.space(zone.space.text(), &what);
        }
        let mut providers = HashSet::new();
        for provider in &items.providers {
            let what = format!(
                "provider {}, {}",
                provider.name,
                at(provider.origin.as_deref())
            );
            if !providers.insert(&provider.name) {
                self.wrong
                    .push(format!("provider {} is there twice", provider.name));
            }
            if provider.kind.known().is_none() {
                self.wrong.push(format!("{what} needs -kind"));
            }
            if provider.site.is_none()
                && provider.on.list().is_empty()
                && provider.endpoint.is_none()
            {
                self.wrong
                    .push(format!("{what} needs -site, -on or -endpoint"));
            }
            if let Some(site) = provider.site.text()
                && !self.snapshot.sites.contains(site)
            {
                self.wrong
                    .push(format!("no site has the name {site} ({what})"));
            }
            self.find(provider.on.list(), &what);
            self.find(provider.used_by.list(), &what);
        }
        self.conflicts();
        let snapshot = &mut self.snapshot;
        snapshot.zones = items.dns_zones;
        snapshot.providers = items.providers;
        snapshot.rules = items.rules;
        snapshot.lookups = items.lookups;
        // A wrong name can make a question useless, so the faults are first.
        if !self.wrong.is_empty() {
            return Error::invalid(self.wrong.join("\n"));
        }
        self.snapshot.answers.settle()
    }

    fn claim(&mut self, name: &str, origin: Option<&str>) {
        let here = at(origin);
        if let Some(first) = self.origins.insert(name.to_owned(), here.to_owned()) {
            self.wrong
                .push(format!("{name} is there twice ({first} and {here})"));
        }
    }

    /// The devices of some devices, groups and roles.
    fn find<'a, N: AsRef<str> + 'a>(
        &mut self,
        names: impl IntoIterator<Item = N>,
        what: &str,
    ) -> Set {
        let mut found = Set::default();
        for name in names {
            let name = name.as_ref();
            match self.snapshot.names.get(name) {
                Some(devices) => found.extend(devices),
                None => self.wrong.push(format!(
                    "no device, group or role has the name {name} ({what})"
                )),
            }
        }
        found
    }

    /// A small estate can use spaces without a `space` item. If there is one,
    /// all must be there, so that a spelling fault does not make a new space.
    fn space(&mut self, name: Option<&str>, what: &str) {
        let Some(name) = name else { return };
        if !self.snapshot.spaces.is_empty() && !self.snapshot.spaces.contains_key(name) {
            self.wrong
                .push(format!("no space has the name {name} ({what})"));
        }
    }

    fn zone(&mut self, name: Option<&str>, what: &str) {
        if let Some(name) = name
            && !self.zones.is_empty()
            && !self.zones.iter().any(|zone| zone == name)
        {
            self.wrong
                .push(format!("no zone has the name {name} ({what})"));
        }
    }

    fn label(&mut self, name: Option<&str>, what: &str) {
        if let Some(name) = name
            && !self.snapshot.labels.contains_key(name)
        {
            self.wrong
                .push(format!("no device has the label {name} ({what})"));
        }
    }

    fn devices(&mut self, devices: Vec<Device>, sites: &[Site]) {
        let mut site_labels: HashMap<&str, Labels> = HashMap::new();
        for site in sites {
            let mut labels = site.labels.known().cloned().unwrap_or_default();
            labels.insert("site".to_owned(), site.name.clone());
            if site_labels.insert(&site.name, labels).is_some() {
                self.wrong.push(format!(
                    "the site {} is there twice ({})",
                    site.name,
                    at(site.origin.as_deref())
                ));
            }
        }
        for mut device in devices {
            let index = self.snapshot.devices.len();
            let what = format!("device {}, {}", device.name, at(device.origin.as_deref()));
            self.claim(&device.name, device.origin.as_deref());
            self.space(device.space.text(), &what);
            let mut labels = Labels::new();
            if let Some(site) = device.site.text() {
                match site_labels.get(site) {
                    Some(all) => labels.clone_from(all),
                    None => self
                        .wrong
                        .push(format!("no site has the name {site} ({what})")),
                }
            }
            labels.extend(device.labels.known().cloned().unwrap_or_default());
            for (name, value) in &labels {
                let values = self.snapshot.labels.entry(name.clone()).or_default();
                values.entry(value.clone()).or_default().insert(index);
            }
            device.labels = Some(Field::Value(labels));
            self.snapshot
                .names
                .insert(device.name.clone(), [index].into_iter().collect());
            self.snapshot.devices.push(device);
        }
        self.snapshot.sites = sites.iter().map(|site| site.name.clone()).collect();
    }

    fn groups(&mut self, groups: &[Group]) {
        let (mut ltm, mut gtm) = (Groups::default(), Groups::default());
        for group in groups {
            let what = format!("group {}, {}", group.name, at(group.origin.as_deref()));
            let names = group.members.list();
            let mut members = Vec::new();
            for name in names {
                match self
                    .snapshot
                    .device(name)
                    .filter(|device| self.snapshot.name(*device) == name)
                {
                    Some(device) => members.push(device),
                    None => self
                        .wrong
                        .push(format!("no device has the name {name} ({what})")),
                }
            }
            if names.is_empty() {
                self.wrong
                    .push(format!("the group has no members ({what})"));
            }
            if let Some(writer) = group.writer.text()
                && !names.iter().any(|name| name == writer)
            {
                self.wrong
                    .push(format!("the writer {writer} is not a member ({what})"));
            }
            self.claim(&group.name, group.origin.as_deref());
            self.snapshot
                .names
                .insert(group.name.clone(), members.iter().copied().collect());
            if members.is_empty() {
                continue;
            }
            let groups = match group.configures.known().copied().unwrap_or_default() {
                Configures::Ltm => &mut ltm,
                Configures::Gtm => &mut gtm,
            };
            for device in &members {
                if let Some(other) = groups.of.insert(*device, groups.all.len()) {
                    let device = self.snapshot.name(*device);
                    let other = &groups.all[other].name;
                    self.wrong.push(format!(
                        "{device} is in {other} and in {} ({what})",
                        group.name
                    ));
                }
            }
            let synchronised = !matches!(group.sync.known(), None | Some(SyncMode::None));
            groups.all.push(Members {
                name: group.name.clone(),
                devices: members,
                writer: synchronised.then(|| group.writer.text().unwrap_or(&names[0]).to_owned()),
                floating: group.floating.known().copied(),
            });
        }
        self.snapshot.ltm = ltm.units(&self.snapshot.devices);
        self.snapshot.gtm = gtm.units(&self.snapshot.devices);
    }

    fn roles(&mut self, roles: Vec<Role>) -> Result<(), Error> {
        let devices = 0..self.snapshot.devices.len();
        let bigips: Set = devices
            .filter(|device| self.snapshot.is_bigip(*device))
            .collect();
        for role in roles {
            let what = format!("role {}, {}", role.name, at(role.origin.as_deref()));
            let start = match role.devices.list() {
                [] => bigips.clone(),
                names => self.find(names, &what),
            };
            self.label(role.per.text(), &what);
            self.label(role.spread.text(), &what);
            self.space(role.space.text(), &what);
            if role.by.known() == Some(&RoleBy::Address) && role.address.is_some() {
                self.wrong.push(format!(
                    "a role with -address cannot select by address ({what})"
                ));
            }
            self.claim(&role.name, role.origin.as_deref());
            let labelled = self.snapshot.with_labels(start, role.labels.known());
            let mut members = Set::default();
            for index in labelled.iter() {
                let device = &self.snapshot.devices[index];
                let modules = device.modules.list();
                if !role
                    .modules
                    .list()
                    .iter()
                    .all(|module| modules.contains(module))
                {
                    continue;
                }
                let matches = match &role.matching {
                    Some(call) => self
                        .snapshot
                        .answers
                        .ask::<Option<bool>>("role where", call, &device.view()?)?
                        .flatten()
                        .unwrap_or(false),
                    None => true,
                };
                if matches {
                    members.insert(index);
                }
            }
            self.snapshot.names.insert(role.name.clone(), members);
            self.snapshot.roles.insert(role.name.clone(), role);
        }
        Ok(())
    }

    fn links(&mut self, links: Vec<Link>) -> Result<(), Error> {
        for (index, link) in links.iter().enumerate() {
            let what = format!(
                "link {} {}, {}",
                link.from,
                link.to,
                at(link.origin.as_deref())
            );
            let start = self.find([&link.from], &what);
            self.find([&link.to], &what);
            self.label(link.within.text(), &what);
            self.space(link.into_space.text(), &what);
            let Some(call) = &link.targets else { continue };
            for device in start.iter() {
                let view = self.snapshot.devices[device].view()?;
                let found = self
                    .snapshot
                    .answers
                    .ask_all::<String>("link targets", call, &view)?;
                let found = self.find(&found, &what);
                self.snapshot.targets.insert((index, device), found);
            }
        }
        self.snapshot.links = links;
        Ok(())
    }

    fn plane(&mut self, space: &str) -> &mut Plane {
        self.snapshot.planes.entry(space.to_owned()).or_default()
    }

    fn networks(&mut self, networks: Vec<Network>, interfaces: Vec<Interface>) {
        for (index, network) in networks.iter().enumerate() {
            let what = format!(
                "network {}, {}",
                network.prefix,
                at(network.origin.as_deref())
            );
            self.space(network.space.text(), &what);
            self.zone(network.zone.text(), &what);
            if let Some(site) = network.site.text()
                && !self.snapshot.sites.contains(site)
            {
                self.wrong
                    .push(format!("no site has the name {site} ({what})"));
            }
            self.plane(space_name(network.space.text()))
                .add(network.prefix, Entry::Network(index));
        }
        for (index, interface) in interfaces.iter().enumerate() {
            let Interface { device, name, .. } = interface;
            let what = format!(
                "interface {device} {name}, {}",
                at(interface.origin.as_deref())
            );
            self.space(interface.space.text(), &what);
            self.zone(interface.zone.text(), &what);
            let Some(device) = self.find([device], &what).first() else {
                continue;
            };
            let home = interface
                .space
                .text()
                .or_else(|| self.snapshot.home(device));
            let space = home.unwrap_or(super::DEFAULT_SPACE).to_owned();
            if let Some(address) = interface.address.known() {
                self.plane(&space)
                    .add(address.addr().into(), Entry::Interface(index));
            }
        }
        self.snapshot.networks = networks;
        self.snapshot.interfaces = interfaces;
    }

    fn routes(&mut self, routes: Vec<Route>) {
        for (index, route) in routes.iter().enumerate() {
            let what = format!("route {}, {}", route.to, at(route.origin.as_deref()));
            self.find(route.via.list(), &what);
            self.find(route.on.list(), &what);
            self.space(route.space.text(), &what);
            self.space(route.into_space.text(), &what);
            for label in route.within.known().into_iter().flat_map(Labels::keys) {
                self.label(Some(label), &what);
            }
            self.plane(space_name(route.space.text()))
                .add(route.to, Entry::Route(index));
        }
        self.snapshot.routes = routes;
    }

    fn nats(&mut self, nats: Vec<Nat>) {
        for (index, nat) in nats.iter().enumerate() {
            let what = format!("nat {}, {}", nat.name, at(nat.origin.as_deref()));
            self.find(nat.at.text(), &what);
            self.space(nat.outside_space.text(), &what);
            self.space(nat.inside_space.text(), &what);
            let (outside, inside) = (nat.outside.known(), nat.inside.known());
            if let (Some(outside), Some(inside)) = (outside, inside)
                && outside.0.host_bits() != inside.0.host_bits()
            {
                self.wrong.push(format!(
                    "{outside} and {inside} have different sizes ({what})"
                ));
            }
            let plane = self.plane(space_name(nat.outside_space.text()));
            match outside {
                Some(prefix) => plane.add(prefix.net(), Entry::Outside(index)),
                None if nat.translate.is_some() => plane.unknown_outside.push(index),
                None => {}
            }
            let plane = self.plane(space_name(nat.inside_space.text()));
            match inside {
                Some(prefix) => plane.add(prefix.net(), Entry::Inside(index)),
                None if nat.publish.is_some() => plane.unknown_inside.push(index),
                None => {}
            }
        }
        self.snapshot.nats = nats;
    }

    fn listeners(&mut self, listeners: Vec<Listener>) {
        for (index, listener) in listeners.iter().enumerate() {
            let Listener { device, object, .. } = listener;
            let what = format!(
                "listener {device} {object}, {}",
                at(listener.origin.as_deref())
            );
            self.space(listener.space.text(), &what);
            let Some(device) = self.find([device], &what).first() else {
                continue;
            };
            let Some(address) = listener.address.known() else {
                continue;
            };
            let space = listener
                .space
                .text()
                .or_else(|| self.snapshot.space_of(device, address.address.route_domain))
                .unwrap_or(super::DEFAULT_SPACE)
                .to_owned();
            self.plane(&space).listen(*address, index);
        }
        self.snapshot.listeners = listeners;
    }

    fn scoped(&mut self, snats: Vec<Snat>, limits: Vec<Limit>, folders: Vec<Folder>) {
        for item in snats {
            let on = self.find(
                item.at.text(),
                &format!("snat {}, {}", item.name, at(item.origin.as_deref())),
            );
            self.snapshot.snats.push(Scoped { on: Some(on), item });
        }
        for item in limits {
            let what = format!("limit {}, {}", item.name, at(item.origin.as_deref()));
            self.label(item.per.text(), &what);
            let on = item.on.is_some().then(|| self.find(item.on.list(), &what));
            self.snapshot.limits.push(Scoped { item, on });
        }
        for item in folders {
            let what = format!("folder {}, {}", item.path, at(item.origin.as_deref()));
            let on = item.on.is_some().then(|| self.find(item.on.list(), &what));
            self.snapshot.folders.push(Scoped { item, on });
        }
    }

    fn customs(&mut self, customs: Vec<Custom>) {
        let mut seen = HashSet::new();
        for mut item in customs {
            let what = format!(
                "custom {} {}, {}",
                item.kind,
                item.name,
                at(item.origin.as_deref())
            );
            // The namespace keeps the kinds of two teams apart.
            if !item
                .kind
                .split_once('/')
                .is_some_and(|(space, kind)| !space.is_empty() && !kind.is_empty())
            {
                self.wrong
                    .push(format!("a kind has the form <namespace>/<kind> ({what})"));
            }
            if !seen.insert((item.kind.clone(), item.name.clone())) {
                self.wrong.push(format!(
                    "{} {} is there twice ({what})",
                    item.kind, item.name
                ));
            }
            let on = self.find(item.on.list(), &what);
            // A placement does not change if the item moves in its file.
            item.origin = None;
            self.snapshot.customs.push(Scoped { on: Some(on), item });
        }
    }

    /// Finds addresses that the devices have on two units of one part, for each
    /// role that selects one unit for an address.
    fn conflicts(&mut self) {
        let snapshot = &self.snapshot;
        let mut conflicts = Vec::new();
        let by_address = |role: &&Role| role.by.known() == Some(&RoleBy::Address);
        for role in snapshot.roles.values().filter(by_address) {
            let units = snapshot.units(role.configures.known().copied().unwrap_or_default());
            let mut seen = HashMap::new();
            for listener in &snapshot.listeners {
                let device = snapshot.device(&listener.device);
                let (Some(at), Some(device)) = (listener.address.known(), device) else {
                    continue;
                };
                if !snapshot.names[&role.name].contains(device) {
                    continue;
                }
                let label = |name| snapshot.device_labels(device)?.get(name);
                let part = role.per.text().and_then(label);
                let unit = units.of[device];
                let first = *seen.entry((at.address, part)).or_insert(unit);
                if first == unit {
                    continue;
                }
                let (first, unit) = (&units.all[first].name, &units.all[unit].name);
                let place = part.map_or_default(|part| format!(" in {part}"));
                conflicts.push((
                    at.ip(),
                    Violation {
                        rule: role.name.clone(),
                        message: format!(
                            "{} is on {first} and on {unit}{place}, and the role {} permits one unit",
                            at.address, role.name
                        ),
                        unit: Some(unit.clone()),
                        object: Some(listener.object.clone()),
                        ..Violation::default()
                    },
                ));
            }
        }
        self.snapshot.conflicts = conflicts;
    }
}

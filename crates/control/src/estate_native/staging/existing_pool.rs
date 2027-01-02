// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An exact new pool whose members reference already configured named nodes.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};

use bigip_adaptor::port::Unit;
use bigip_object::{ObjectRef, Presence, Value};
use bigip_planner::Change;

use crate::{
    Call, Error, Problem, Read,
    baseline::ha::{DeltaEntry, ReviewedPoolBalancing},
    blocking::Device,
};

use super::scope;

#[derive(Debug)]
pub(super) struct ExistingPool {
    object: String,
    description: String,
    balancing: ReviewedPoolBalancing,
    monitor: String,
    members: BTreeSet<(String, u16)>,
}

pub(super) type NodeAddresses = BTreeMap<String, Ipv4Addr>;

impl ExistingPool {
    pub(super) fn from_unit(unit: &Unit) -> Result<Option<Self>, Problem> {
        if unit.key.kind.path() != "ltm/pool" || unit.operations.len() <= 1 {
            return Ok(None);
        }
        let [pool, members @ ..] = unit.operations.as_slice() else {
            return Err(scope());
        };
        let Change::Create(fields) = &pool.change else {
            return Err(scope());
        };
        if members.len() != 2
            || unit.route != "route:rest-part:1+route:rest-object:1"
            || pool.target != unit.key
            || pool.field.is_some()
        {
            return Err(scope());
        }
        let object = unit.key.name.as_deref().ok_or_else(scope)?;
        let folder = object
            .rsplit_once('/')
            .map(|(folder, _)| folder)
            .ok_or_else(scope)?;
        let Some(Value::Text(monitor)) = fields.get("monitor") else {
            return Err(scope());
        };
        let Some((monitor_folder, monitor_name)) = monitor.rsplit_once('/') else {
            return Err(scope());
        };
        if monitor_folder != folder || !valid_leaf(monitor_name) {
            return Err(scope());
        }
        let description = match fields.get("description") {
            Some(Value::Text(text)) if fields.len() == 3 => text.as_ref(),
            None if fields.len() == 2 => "",
            _ => return Err(scope()),
        };
        let balancing = match fields.get("load-balancing-mode") {
            Some(Value::Text(mode)) if mode.as_ref() == "round-robin" => {
                ReviewedPoolBalancing::RoundRobin
            }
            Some(Value::Text(mode)) if mode.as_ref() == "least-connections-member" => {
                ReviewedPoolBalancing::LeastConnectionsMember
            }
            _ => return Err(scope()),
        };
        let listed = members
            .iter()
            .map(|member| {
                if member.target.kind.path() != "ltm/pool/members"
                    || member.target.parent.as_deref() != Some(&unit.key)
                    || member.field.is_some()
                    || !matches!(&member.change, Change::Create(fields) if fields.is_empty())
                {
                    return Err(scope());
                }
                let name = member.target.name.as_deref().ok_or_else(scope)?;
                let (node, port) = name.rsplit_once(':').ok_or_else(scope)?;
                let port = port
                    .parse::<u16>()
                    .ok()
                    .filter(|port| *port != 0)
                    .ok_or_else(scope)?;
                let leaf = node
                    .strip_prefix(folder)
                    .and_then(|path| path.strip_prefix('/'))
                    .ok_or_else(scope)?;
                if !leaf.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                    || !valid_leaf(leaf)
                {
                    return Err(scope());
                }
                Ok((node.to_owned(), port))
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        if listed.len() != members.len() {
            return Err(scope());
        }
        Ok(Some(Self {
            object: object.into(),
            description: description.into(),
            balancing,
            monitor: monitor.to_string(),
            members: listed,
        }))
    }

    pub(super) fn node_names(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(|(node, _)| node.as_str())
    }

    pub(super) fn delta(&self, addresses: &NodeAddresses) -> Result<DeltaEntry, Problem> {
        let expected: BTreeSet<_> = self.node_names().collect();
        if expected
            .into_iter()
            .ne(addresses.keys().map(String::as_str))
        {
            return Err(scope());
        }
        Ok(DeltaEntry::existing_nodes_pool_created(
            &self.object,
            &self.description,
            self.balancing,
            &self.monitor,
            self.members
                .iter()
                .map(|(node, port)| (node.as_str(), *port, addresses[node])),
        ))
    }
}

fn valid_leaf(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

pub(super) fn node_addresses<'a>(
    call: &Call,
    device: &Device,
    names: impl IntoIterator<Item = &'a str>,
) -> Result<NodeAddresses, Error> {
    let keys: BTreeSet<_> = names
        .into_iter()
        .map(|name| ObjectRef::new("ltm/node", name))
        .collect();
    if keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let view = device.load_fresh(call, Read::keys(keys.clone()))?;
    keys.into_iter()
        .map(|key| {
            let node = view.observation(&key).ok_or_else(scope)?;
            if node.presence != Presence::Present {
                return Err(scope().into());
            }
            let Some(Value::Address(address)) = node.field("address").value().cloned() else {
                return Err(scope().into());
            };
            match (address.ip, address.route_domain) {
                (IpAddr::V4(ip), None) => Ok((key.name.unwrap_or_default().into(), ip)),
                _ => Err(scope().into()),
            }
        })
        .collect()
}

#[cfg(test)]
#[test]
fn a_reviewed_pool_binds_both_existing_nodes_and_refuses_implicit_creation() {
    use bigip_adaptor::port::Guarantee;
    use bigip_planner::Operation;

    let pool = ObjectRef::new("ltm/pool", "/Test/web");
    let create = |target, fields| Operation {
        target,
        field: None,
        change: Change::Create(fields),
        inverse: Change::Delete,
    };
    let mut unit = Unit {
        key: pool.clone(),
        route: "route:rest-part:1+route:rest-object:1".into(),
        driver: None,
        guarantee: Guarantee::AtomicFenced,
        baseline: None,
        baseline_digest: String::new(),
        additional_baseline: None,
        fence: String::new(),
        guard: Vec::new(),
        joined: Vec::new(),
        steps: Vec::new(),
        footprint: Vec::new(),
        expect: Vec::new(),
        needs: Vec::new(),
        operations: vec![
            create(
                pool.clone(),
                [
                    ("monitor".into(), Value::from("/Test/http")),
                    ("load-balancing-mode".into(), Value::from("round-robin")),
                ]
                .into(),
            ),
            create(
                pool.clone().part("ltm/pool/members", "/Test/origin-a:8080"),
                BTreeMap::new(),
            ),
            create(
                pool.part("ltm/pool/members", "/Test/origin-b:8080"),
                BTreeMap::new(),
            ),
        ],
    };
    let checked = ExistingPool::from_unit(&unit).unwrap().unwrap();
    let mut addresses = NodeAddresses::from([
        ("/Test/origin-a".into(), "192.0.2.21".parse().unwrap()),
        ("/Test/origin-b".into(), "192.0.2.22".parse().unwrap()),
    ]);
    let original = checked.delta(&addresses).unwrap();
    addresses.insert("/Test/origin-b".into(), "192.0.2.23".parse().unwrap());
    assert_ne!(original, checked.delta(&addresses).unwrap());
    addresses.remove("/Test/origin-a");
    assert!(checked.delta(&addresses).is_err());

    unit.operations[1].change = Change::Create(
        [(
            "address".into(),
            Value::Address("192.0.2.21".parse().unwrap()),
        )]
        .into(),
    );
    assert!(ExistingPool::from_unit(&unit).is_err());
    unit.operations[1].change = Change::Create(BTreeMap::new());
    unit.operations[1].target.name = Some("/Test/192.0.2.21:8080".into());
    assert!(ExistingPool::from_unit(&unit).is_err());
}

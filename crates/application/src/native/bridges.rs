// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! References that need an object between the two ends, such as the entry of a
//! DNS server for a virtual server on another authority.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;
use bigip_object::ObjectRef;
use bigip_planner::Edit;
use serde::Deserialize;

use super::{
    Workload,
    compile::{Inputs, full_path},
    dimensions::{Instance, render_name},
    invalid,
};

/// The object between a DNS pool and a virtual server.
const SERVER_ENTRY: &str = "gtm/server/virtual-servers";

/// A bridge as a document declares it.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Declared {
    /// The component at the other end.
    pub to: String,
    /// The kind of the object between the ends.
    through: String,
    /// The native path of the object that holds the entry.
    pub name: String,
    /// The name of the entry. The default is the native path of `to`.
    pub entry: Option<String>,
}

/// One resolved bridge. The plan reads the two objects on the authority of the
/// consumer, and does not write them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bridge {
    /// The component instance that needs the other end.
    pub consumer: String,
    /// The entry of the consumer that names the bridge, such as a pool member.
    pub member: ObjectRef,
    /// The object between the ends.
    pub through: ObjectRef,
    /// The component instance at the other end.
    pub provider: String,
    /// The authority of the other end.
    pub authority: String,
    /// The native object at the other end.
    pub target: ObjectRef,
}

impl Bridge {
    pub(super) fn required(&self) -> [Edit; 2] {
        [&self.through, &self.member].map(|key| Edit::RequirePresent { key: key.clone() })
    }
}

pub(super) fn resolve(
    consumer: &Instance<'_>,
    inputs: &Inputs<'_>,
    authority: &str,
) -> Result<Vec<Bridge>, Problem> {
    let id = &consumer.id;
    let key = &inputs.keys[id];
    let mut found: Vec<Bridge> = Vec::new();
    for declared in &consumer.component.bridges {
        let refuse = |message: String| invalid(format!("component {id} bridge: {message}"));
        let kind = key.kind.path();
        if !kind.starts_with("gtm/pool/") || declared.through != SERVER_ENTRY {
            return Err(refuse(format!(
                "no pack bridges {kind} through {}",
                declared.through
            )));
        }
        let targets: Vec<_> = inputs
            .instances
            .get(declared.to.as_str())
            .ok_or_else(|| refuse(format!("unknown component {}", declared.to)))?
            .iter()
            .filter(|target| target.aligned_with(consumer))
            .collect();
        if targets.is_empty() {
            return Err(refuse(format!("no aligned instance of {}", declared.to)));
        }
        for target in targets {
            let native = &inputs.keys[&target.id];
            if native.kind.path() != "ltm/virtual" {
                return Err(refuse(format!("{} is not a virtual server", target.id)));
            }
            let mut bindings = consumer.bindings.clone();
            bindings.extend(target.bindings.clone());
            let server = render_name(id, &declared.name, &bindings)?;
            let entry = declared.entry.as_deref().map_or_else(
                || Ok(native.name.as_deref().unwrap_or_default().to_owned()),
                |entry| render_name(id, entry, &bindings),
            )?;
            if !full_path(&server) || !full_path(&entry) {
                return Err(refuse("needs explicit native partition paths".into()));
            }
            let through = ObjectRef::new("gtm/server", &server).part(SERVER_ENTRY, &entry);
            if found.iter().any(|bridge| bridge.through == through) {
                return Err(refuse(format!("{through} is the bridge of two targets")));
            }
            found.push(Bridge {
                consumer: id.clone(),
                member: key.clone().part(
                    format!("{kind}/members").as_str(),
                    &format!("{server}:{entry}"),
                ),
                through,
                provider: target.id.clone(),
                // A borrowed target without a role is on the consumer.
                authority: inputs.locations[&target.id].unwrap_or(authority).to_owned(),
                target: native.clone(),
            });
        }
    }
    Ok(found)
}

/// The authorities of a compiled document, each one after those that its
/// bridges need.
///
/// # Errors
/// The bridges of two authorities need each other.
pub fn authority_order(plans: &BTreeMap<String, Workload>) -> Result<Vec<String>, Problem> {
    let mut order: Vec<String> = Vec::new();
    let mut waiting: BTreeSet<&str> = plans.keys().map(String::as_str).collect();
    while !waiting.is_empty() {
        let next = waiting
            .iter()
            .copied()
            .find(|authority| {
                plans[*authority].bridges.iter().all(|bridge| {
                    bridge.authority == *authority || !waiting.contains(bridge.authority.as_str())
                })
            })
            .ok_or_else(|| invalid("the bridges between the authorities contain a cycle"))?;
        waiting.remove(next);
        order.push(next.to_owned());
    }
    Ok(order)
}

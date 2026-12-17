// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The schema for the supported LTM kinds.

use bigip_object::{
    Endpoint, Object, Value,
    graph::{Graph, NodeId, Target},
    name,
};

pub use bigip_conf_tree::ltm::{MEMBER, NODE, POOL, RULE, VIRTUAL, schema};

/// Returns the address and port at which a pool member receives traffic.
///
/// The address is that of the member or of its node. The port comes from the
/// name of the member. Returns `None` for a host name, and for a port that is a
/// service name.
#[must_use]
pub fn destination(member: Object<'_>) -> Option<Endpoint> {
    destination_in(member.view(), member.id())
}

/// Returns the [`destination`] of a pool member in any graph, for example a
/// draft.
#[must_use]
pub fn destination_in(graph: &impl Graph, member: NodeId) -> Option<Endpoint> {
    let node = graph.node(member)?;
    if node.kind.as_str() != MEMBER {
        return None;
    }
    let address = node.values.get("address").or_else(|| {
        let link = node.links.iter().find(|link| &*link.field == "node")?;
        let Target::Object(target) = link.target else {
            return None;
        };
        graph.node(target)?.values.get("address")
    });
    let Value::Address(address) = *address? else {
        return None;
    };
    let name = graph.name_of(member)?;
    let (_, port) = name::split_port(&name)?;
    let port = port.parse().ok()?;
    Some(Endpoint { address, port })
}

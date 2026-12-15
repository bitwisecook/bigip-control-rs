// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The LTM kinds that are understood so far.

use bigip_object::{
    Endpoint, Field, Form, Kind, KindSchema, Object, Schema, Value,
    graph::{Graph, NodeId, Target},
    name,
};

/// A pool member.
pub const MEMBER: &str = "ltm pool members";
/// A node.
pub const NODE: &str = "ltm node";
/// A pool.
pub const POOL: &str = "ltm pool";
/// An iRule.
pub const RULE: &str = "ltm rule";
/// A virtual server.
pub const VIRTUAL: &str = "ltm virtual";

/// Virtuals, pools, members, nodes and iRules.
///
/// Fields that are not here are still searched for the names of other objects.
#[must_use]
pub fn schema() -> Schema {
    let mut schema = Schema::new([server(), pool(), member(), node(), rule()]);
    // BIG-IP keeps the ones it supplies in files outside a saved configuration.
    schema.supplied = ["ltm monitor *", RULE, "net tunnels tunnel"]
        .map(Kind::new)
        .into();
    schema
}

fn server() -> KindSchema {
    let vlans = ["net vlan", "net vlan-group", "net tunnels tunnel"].map(Kind::new);
    let criteria = Form::link("ltm traffic-matching-criteria");
    KindSchema::new(VIRTUAL)
        .field(description())
        .field(Field::new("destination", Form::Endpoint))
        .field(
            Field::new("ip-protocol", Form::Text)
                .named("ip-protocol", "ipProtocol")
                .omitted("any"),
        )
        .field(Field::new("source", Form::Network).omitted("0.0.0.0/0"))
        .field(
            Field::new("enabled", Form::Flag)
                .opposite("disabled", "disabled")
                .omitted("true"),
        )
        .field(Field::new("default-pool", Form::link(POOL)).named("pool", "pool"))
        .field(Field::new("rules", Form::Links(vec![Kind::new(RULE)])))
        .field(Field::new("vlans", Form::Links(vlans.into())))
        .field(
            Field::new("vlans-enabled", Form::Flag)
                .named("vlans-enabled", "vlansEnabled")
                .opposite("vlans-disabled", "vlansDisabled")
                .omitted("false"),
        )
        .field(
            Field::new("traffic-matching-criteria", criteria)
                .named("traffic-matching-criteria", "trafficMatchingCriteria"),
        )
        // Two virtuals that are equal in all of these conflict. Two that share
        // only some of their VLANs conflict as well, which is not noticed here.
        .unique(&[
            "destination",
            "ip-protocol",
            "source",
            "vlans",
            "vlans-enabled",
            "traffic-matching-criteria",
        ])
}

fn pool() -> KindSchema {
    KindSchema::new(POOL)
        .field(description())
        .field(
            Field::new("load-balancing-mode", Form::Text)
                .named("load-balancing-mode", "loadBalancingMode")
                .omitted("round-robin"),
        )
        .field(monitor())
        .field(Field::new("members", Form::Parts(Kind::new(MEMBER))))
}

fn member() -> KindSchema {
    let mut member = KindSchema::new(MEMBER)
        .field(Field::new("node", Form::link(NODE)))
        .field(Field::new("address", Form::Address).fixed())
        .field(description())
        .field(
            Field::new("priority-group", Form::Integer)
                .named("priority-group", "priorityGroup")
                .omitted("0"),
        )
        .field(Field::new("ratio", Form::Integer).omitted("1"))
        .field(monitor().omitted("default"));
    member.named_after = Some("node".into());
    member
}

fn node() -> KindSchema {
    KindSchema::new(NODE)
        .field(Field::new("address", Form::Address).fixed())
        .field(description())
        .field(monitor().omitted("default"))
        .field(Field::new("ratio", Form::Integer).omitted("1"))
        .unique(&["address"])
}

fn rule() -> KindSchema {
    let mut rule = KindSchema::new(RULE);
    rule.code = Some("apiAnonymous".into());
    rule
}

fn description() -> Field {
    Field::new("description", Form::Text)
}

fn monitor() -> Field {
    Field::new("monitor", Form::Monitors(vec![Kind::new("ltm monitor *")]))
}

/// Where a pool member receives traffic: its own address, and the port in its
/// name. `None` for a hostname, or a port written as a service name.
#[must_use]
pub fn destination(member: Object<'_>) -> Option<Endpoint> {
    destination_in(member.view(), member.id())
}

/// The same for a pool member in a draft.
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

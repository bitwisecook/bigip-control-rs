// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! VLANs, self IPs and static routes through one tmsh command.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use bigip_call::{Call, Class, Problem};
use bigip_conf_tree::tmsh::{self, Setting};
use bigip_object::ObjectRef;
use bigip_planner::baseline::network_objects::{
    AllowService, NetworkObject, Observed, Tagging, canonical_address, canonical_prefix,
    canonical_service,
};
use bigip_planner::baseline::step::incomplete;
use bigip_transport::{TmshCarrier, TmshRequest};

use super::TmshCodec;
use super::device_step::NativeStep;
use crate::port::Step;

fn one<'a>(rows: &'a [Setting], key: &str) -> Option<&'a str> {
    let mut found = rows.iter().filter(|row| row.key == key);
    let value = found.next()?.value.trim();
    found.next().is_none().then_some(value)
}

fn path(rows: &[Setting], key: &str) -> Option<String> {
    let value = one(rows, key).filter(|value| !value.is_empty() && *value != "none")?;
    Some(if value.starts_with('/') {
        value.into()
    } else {
        format!("/{value}")
    })
}

fn owned(rows: &[Setting]) -> Option<bool> {
    one(rows, "app-service").map(|owner| owner != "none")
}

fn braced(value: &str) -> Option<&str> {
    value.strip_prefix('{')?.strip_suffix('}')
}

/// The interfaces of a VLAN. `None` also for an interface with a tag mode, as
/// for Q-in-Q: a change writes the whole list, and it would lose the mode. No
/// lab device has a tag mode, so this is from the reference only.
fn interfaces(rows: &[Setting]) -> Option<BTreeMap<String, Tagging>> {
    let value = one(rows, "interfaces")?;
    if value == "none" {
        return Some(BTreeMap::new());
    }
    let mut out = BTreeMap::new();
    for row in tmsh::settings(braced(value)?) {
        let body = tmsh::settings(braced(row.value.trim())?);
        let flag = |name| body.iter().any(|row| row.key == name);
        if one(&body, "tag-mode").is_some_and(|mode| mode != "none") {
            return None;
        }
        let tagging = match (flag("tagged"), flag("untagged")) {
            (true, false) => Tagging::Tagged,
            (false, true) => Tagging::Untagged,
            _ => return None,
        };
        if out.insert(row.key, tagging).is_some() {
            return None;
        }
    }
    Some(out)
}

fn allow_service(rows: &[Setting]) -> Option<AllowService> {
    match one(rows, "allow-service")? {
        "none" => Some(AllowService::None),
        "all" => Some(AllowService::All),
        "default" => Some(AllowService::Default),
        value => {
            let words = tmsh::words(braced(value)?);
            match words.as_slice() {
                [] => None,
                [word] if word == "default" => Some(AllowService::Default),
                [word] if word == "all" => Some(AllowService::All),
                words => words
                    .iter()
                    .map(|word| canonical_service(word))
                    .collect::<Option<_>>()
                    .map(AllowService::Only),
            }
        }
    }
}

fn parse(component: &str, name: &str, text: &str) -> Result<Observed, Problem> {
    let (stanzas, complete) = tmsh::stanzas(text);
    let [stanza] = stanzas.as_slice() else {
        return Err(incomplete("the network object needs one native stanza"));
    };
    let header = tmsh::words(&stanza.header);
    if !complete
        || !matches!(header.as_slice(), [module, kind, found]
            if module == "net" && kind == component && found.trim_start_matches('/') == &name[1..])
    {
        return Err(incomplete(
            "the network object has an incomplete or unexpected stanza",
        ));
    }
    let rows = tmsh::settings(&stanza.body);
    let number = |key| one(&rows, key).and_then(|value| value.parse().ok());
    Ok(match component {
        "vlan" => Observed::Vlan {
            tag: number("tag"),
            interfaces: interfaces(&rows),
            mtu: number("mtu"),
            owned: owned(&rows),
        },
        "self" => Observed::SelfIp {
            address: one(&rows, "address").and_then(canonical_prefix),
            vlan: path(&rows, "vlan"),
            allow_service: allow_service(&rows),
            traffic_group: path(&rows, "traffic-group"),
            owned: owned(&rows),
        },
        _ => Observed::Route {
            network: one(&rows, "network").and_then(canonical_prefix),
            gateway: one(&rows, "gw").and_then(canonical_address),
            owned: owned(&rows),
        },
    })
}

/// Writes one managed option. The planner validated every word.
fn option(out: &mut String, object: &NetworkObject, field: &str, create: bool) {
    let written = match (object, field) {
        (
            NetworkObject::Vlan {
                interfaces: Some(all),
                ..
            },
            "interfaces",
        ) => {
            if all.is_empty() {
                if create {
                    return;
                }
                write!(out, " interfaces none")
            } else {
                let verb = if create { "add" } else { "replace-all-with" };
                let list: Vec<_> = all
                    .iter()
                    .map(|(name, tagging)| format!("{name} {{ {} }}", tagging.as_str()))
                    .collect();
                write!(out, " interfaces {verb} {{ {} }}", list.join(" "))
            }
        }
        (NetworkObject::Vlan { tag: Some(tag), .. }, "tag") => write!(out, " tag {tag}"),
        (NetworkObject::Vlan { mtu: Some(mtu), .. }, "mtu") => write!(out, " mtu {mtu}"),
        (NetworkObject::SelfIp { address, .. }, "address") => write!(out, " address {address}"),
        (NetworkObject::SelfIp { vlan, .. }, "vlan") => write!(out, " vlan {vlan}"),
        (
            NetworkObject::SelfIp {
                allow_service: Some(allow),
                ..
            },
            "allow-service",
        ) => match allow {
            AllowService::None => write!(out, " allow-service none"),
            AllowService::All => write!(out, " allow-service all"),
            AllowService::Default => write!(out, " allow-service default"),
            AllowService::Only(services) => {
                let list: Vec<_> = services.iter().map(String::as_str).collect();
                write!(
                    out,
                    " allow-service replace-all-with {{ {} }}",
                    list.join(" ")
                )
            }
        },
        (
            NetworkObject::SelfIp {
                traffic_group: Some(group),
                ..
            },
            "traffic-group",
        ) => write!(out, " traffic-group {group}"),
        (NetworkObject::Route { network, .. }, "network") => write!(out, " network {network}"),
        (NetworkObject::Route { gateway, .. }, "gw") => write!(out, " gw {gateway}"),
        _ => Ok(()),
    };
    written.expect("String writes cannot fail");
}

const VLAN: &[&str] = &["interfaces", "tag", "mtu"];
const SELF: &[&str] = &["address", "vlan", "allow-service", "traffic-group"];
const ROUTE: &[&str] = &["network", "gw"];

impl NativeStep for NetworkObject {
    const NAME: &'static str = "network-object";

    fn operation(&self) -> String {
        format!("ensure-{}", self.component())
    }

    fn footprint(&self) -> String {
        format!("device.network.{}.{}", self.component(), self.name())
    }

    fn native(&self, before: &Observed) -> Result<Step, Problem> {
        let create = *before == Observed::Absent;
        let fields = if create {
            match self {
                Self::Vlan { .. } => VLAN.to_vec(),
                Self::SelfIp { .. } => SELF.to_vec(),
                Self::Route { .. } => ROUTE.to_vec(),
            }
        } else {
            self.differences(before)?
        };
        let mut out = format!(
            "{} /net {} {}",
            if create { "create" } else { "modify" },
            self.component(),
            self.name()
        );
        for field in fields {
            option(&mut out, self, field, create);
        }
        Ok(Step::Tmsh { command: out })
    }

    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Observed, Problem> {
        let (component, name) = key
            .name
            .as_deref()
            .and_then(|name| name.strip_prefix('/'))
            .and_then(|name| name.find('/').map(|at| name.split_at(at)))
            .filter(|(component, _)| matches!(*component, "vlan" | "self" | "route"))
            .ok_or_else(|| incomplete("unknown network object"))?;
        let request = TmshRequest {
            command: Some(format!(
                "cd / ; list /net {component} {} all-properties",
                bigip_conf_tree::objects::quote(name)
            )),
            input: None,
            secret: false,
        };
        match codec
            .driver
            .run(call, &request, crate::steps::TMSH_READ.class)
        {
            Ok(reply) => parse(component, name, &reply.stdout),
            Err(problem) if problem.class == Class::NotFound => {
                codec.covers_folder_of(call, name)?;
                Ok(Observed::Absent)
            }
            Err(problem) => Err(problem),
        }
    }
}

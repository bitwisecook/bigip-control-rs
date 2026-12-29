// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Traffic groups through one tmsh command.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use bigip_call::{Call, Problem};
use bigip_conf_tree::tmsh::{self, Setting};
use bigip_object::ObjectRef;
use bigip_planner::baseline::device_groups::GroupKind;
use bigip_planner::baseline::step::incomplete;
use bigip_planner::baseline::traffic_groups::{
    self as model, EnsureTrafficGroup, Method, Observed, TrafficGroup, TrafficGroupStep,
};
use bigip_transport::TmshCarrier;

use super::TmshCodec;
use super::device_groups;
use super::device_step::NativeStep;
use super::trust::{self, full, one};
use crate::port::Step;

const GROUPS: &str = "cd / ; list /cm traffic-group recursive all-properties";

fn order(rows: &[Setting]) -> Option<Vec<String>> {
    match one(rows, "ha-order")? {
        "none" => Some(vec![]),
        value => Some(
            tmsh::words(value.strip_prefix('{')?.strip_suffix('}')?)
                .iter()
                .map(|name| full(name))
                .collect(),
        ),
    }
}

/// Each floating traffic group, or `None` when the list is not complete. The
/// group that stays on its device is on every device, so a list without it is
/// not complete.
fn groups(text: &str) -> Option<BTreeMap<String, TrafficGroup>> {
    let mut out = BTreeMap::new();
    let mut is_complete = false;
    for (name, rows) in trust::stanzas(text, "traffic-group")? {
        match one(&rows, "is-floating")? {
            "true" => {}
            "false" => {
                is_complete |= name == "/Common/traffic-group-local-only";
                continue;
            }
            _ => return None,
        }
        let group = TrafficGroup {
            ha_order: order(&rows),
            method: match one(&rows, "failover-method") {
                Some("ha-order") => Some(Method::HaOrder),
                Some("ha-score") => Some(Method::HaScore),
                _ => None,
            },
            auto_failback: match one(&rows, "auto-failback-enabled") {
                Some("true" | "enabled") => Some(true),
                Some("false" | "disabled") => Some(false),
                _ => None,
            },
            auto_failback_time: one(&rows, "auto-failback-time").and_then(|n| n.parse().ok()),
            ha_load_factor: one(&rows, "ha-load-factor").and_then(|n| n.parse().ok()),
            owned: one(&rows, "app-service").map(|owner| owner != "none"),
        };
        if out.insert(name, group).is_some() {
            return None;
        }
    }
    is_complete.then_some(out)
}

/// Writes one managed setting. The planner validated every word.
fn option(out: &mut String, group: &EnsureTrafficGroup, field: &str, create: bool) {
    let value = match field {
        "ha-order" => match group.ha_order.as_deref() {
            Some([]) => (!create).then(|| "none".to_owned()),
            order => order.map(|order| format!("{{ {} }}", order.join(" "))),
        },
        "auto-failback-enabled" => group
            .auto_failback
            .map(|on| if on { "true" } else { "false" }.to_owned()),
        "auto-failback-time" => group.auto_failback_time.map(|n| n.to_string()),
        _ => group.ha_load_factor.map(|n| n.to_string()),
    };
    if let Some(value) = value {
        write!(out, " {field} {value}").expect("String writes cannot fail");
    }
}

impl NativeStep for TrafficGroupStep {
    const NAME: &'static str = "traffic-group";

    fn operation(&self) -> String {
        match self {
            Self::Ensure(_) => "ensure-traffic-group".into(),
            Self::Remove { .. } => "remove-traffic-group".into(),
        }
    }

    fn footprint(&self) -> String {
        let (Self::Ensure(EnsureTrafficGroup { name, .. }) | Self::Remove { name }) = self;
        format!("device.traffic-group.{name}")
    }

    fn native(&self, before: &Observed) -> Result<Step, Problem> {
        let group = match self {
            Self::Ensure(group) => group,
            Self::Remove { name } => {
                return Ok(Step::Tmsh {
                    command: format!("delete /cm traffic-group {name}"),
                });
            }
        };
        let now = before.groups.get(&group.name);
        let verb = if now.is_some() { "modify" } else { "create" };
        let mut command = format!("{verb} /cm traffic-group {}", group.name);
        let fields = match now {
            Some(now) => group.differences(now)?,
            None => vec![
                "ha-order",
                "auto-failback-enabled",
                "auto-failback-time",
                "ha-load-factor",
            ],
        };
        for field in fields {
            option(&mut command, group, field, now.is_none());
        }
        Ok(Step::Tmsh { command })
    }

    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Observed, Problem> {
        if *key != model::key() {
            return Err(incomplete("a device has one set of traffic groups"));
        }
        let devices = codec.software_read(call, trust::DEVICES)?;
        let pairs = codec.software_read(call, device_groups::GROUPS)?;
        let list = codec.software_read(call, GROUPS)?;
        let read = || {
            let (local, _) = trust::devices(&devices.stdout)?;
            let mut members = BTreeSet::new();
            for group in device_groups::groups(&pairs.stdout)?.into_values() {
                if group.system || !group.members.contains(&local) {
                    continue;
                }
                if group.kind? == GroupKind::SyncFailover {
                    members = group.members;
                }
            }
            Some(Observed {
                local,
                members,
                groups: groups(&list.stdout)?,
            })
        };
        read().ok_or_else(|| {
            incomplete("the device did not report its complete traffic groups and device groups")
        })
    }
}

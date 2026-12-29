// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Device groups through one tmsh command.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use bigip_call::{Call, Problem};
use bigip_conf_tree::tmsh::{self, Setting};
use bigip_object::ObjectRef;
use bigip_planner::baseline::device_groups::{
    self as model, EnsureGroup, Group, GroupKind, GroupStep, Observed, reserved,
};
use bigip_planner::baseline::step::incomplete;
use bigip_transport::TmshCarrier;

use super::TmshCodec;
use super::device_step::NativeStep;
use super::trust::{self, full, one};
use crate::port::Step;

pub(super) const GROUPS: &str = "cd / ; list /cm device-group recursive all-properties";

fn members(rows: &[Setting]) -> Option<BTreeSet<String>> {
    let value = match one(rows, "devices")? {
        "none" => return Some(BTreeSet::new()),
        value => value.strip_prefix('{')?.strip_suffix('}')?,
    };
    let (stanzas, complete) = tmsh::stanzas(value);
    let mut out = BTreeSet::new();
    for stanza in stanzas {
        let words = tmsh::words(&stanza.header);
        let [name] = words.as_slice() else {
            return None;
        };
        if !out.insert(full(name)) {
            return None;
        }
    }
    complete.then_some(out)
}

/// Each device group, or `None` when the list is not complete. The trust
/// group is on every device, so a list without it is not complete.
pub(super) fn groups(text: &str) -> Option<BTreeMap<String, Group>> {
    let mut out = BTreeMap::new();
    for (name, rows) in trust::stanzas(text, "device-group")? {
        let flag = |key, on, off| match one(&rows, key) {
            Some(word) if word == on => Some(true),
            Some(word) if word == off => Some(false),
            _ => None,
        };
        let group = Group {
            kind: match one(&rows, "type") {
                Some("sync-only") => Some(GroupKind::SyncOnly),
                Some("sync-failover") => Some(GroupKind::SyncFailover),
                _ => None,
            },
            members: members(&rows)?,
            auto_sync: flag("auto-sync", "enabled", "disabled"),
            full_load_on_sync: flag("full-load-on-sync", "true", "false"),
            network_failover: flag("network-failover", "enabled", "disabled"),
            system: reserved(&name) || one(&rows, "hidden") == Some("true"),
            owned: one(&rows, "app-service").map(|owner| owner != "none"),
        };
        if out.insert(name, group).is_some() {
            return None;
        }
    }
    out.contains_key("/Common/device_trust_group")
        .then_some(out)
}

/// The groups that synchronise WAF policies.
pub(super) fn waf_sync(text: &str) -> Result<BTreeSet<String>, Problem> {
    let groups = trust::stanzas(text, "device-group").unwrap_or_default();
    crate::copy::waf_sync_groups(
        groups
            .iter()
            .map(|(name, rows)| (name.clone(), one(rows, "asm-sync"))),
    )
}

/// Writes one managed setting. The planner validated every word.
fn option(out: &mut String, group: &EnsureGroup, field: &str, create: bool) {
    let word = |value: Option<bool>, on, off| value.map(|value| if value { on } else { off });
    let value = match field {
        "devices" if group.members.is_empty() => (!create).then(|| "none".to_owned()),
        "devices" => {
            let verb = if create { "add" } else { "replace-all-with" };
            let names: Vec<_> = group.members.iter().map(String::as_str).collect();
            Some(format!("{verb} {{ {} }}", names.join(" ")))
        }
        "full-load-on-sync" => word(group.full_load_on_sync, "true", "false").map(str::to_owned),
        "auto-sync" => word(group.auto_sync, "enabled", "disabled").map(str::to_owned),
        _ => word(group.network_failover, "enabled", "disabled").map(str::to_owned),
    };
    if let Some(value) = value {
        write!(out, " {field} {value}").expect("String writes cannot fail");
    }
}

impl NativeStep for GroupStep {
    const NAME: &'static str = "device-group";

    fn operation(&self) -> String {
        match self {
            Self::Ensure(_) => "ensure-group".into(),
            Self::Remove { .. } => "remove-group".into(),
        }
    }

    fn footprint(&self) -> String {
        let (Self::Ensure(EnsureGroup { name, .. }) | Self::Remove { name }) = self;
        format!("device.group.{name}")
    }

    fn native(&self, before: &Observed) -> Result<Step, Problem> {
        let group = match self {
            Self::Ensure(group) => group,
            Self::Remove { name } => {
                return Ok(Step::Tmsh {
                    command: format!("delete /cm device-group {name}"),
                });
            }
        };
        let now = before.groups.get(&group.name);
        let mut out = match now {
            Some(_) => format!("modify /cm device-group {}", group.name),
            None => format!(
                "create /cm device-group {} type {}",
                group.name,
                group.kind.as_str()
            ),
        };
        let fields = match now {
            Some(now) => group.differences(now)?,
            None => vec![
                "devices",
                "auto-sync",
                "full-load-on-sync",
                "network-failover",
            ],
        };
        for field in fields {
            option(&mut out, group, field, now.is_none());
        }
        Ok(Step::Tmsh { command: out })
    }

    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Observed, Problem> {
        if *key != model::key() {
            return Err(incomplete("a device has one set of device groups"));
        }
        let devices = codec.software_read(call, trust::DEVICES)?;
        let domain = codec.software_read(call, trust::DOMAIN)?;
        let list = codec.software_read(call, GROUPS)?;
        let read = || {
            let (local, _) = trust::devices(&devices.stdout)?;
            let (mut trusted, subordinate) = trust::domain(&domain.stdout)?;
            trusted.extend(subordinate);
            Some(Observed {
                local,
                trusted,
                groups: groups(&list.stdout)?,
            })
        };
        read().ok_or_else(|| {
            incomplete("the device did not report its complete device groups and trust domain")
        })
    }
}

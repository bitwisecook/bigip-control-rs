// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The trust domain of a device through tmsh.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_conf_tree::objects::quote;
use bigip_conf_tree::tmsh::{self, Setting};
use bigip_object::ObjectRef;
use bigip_planner::baseline::step::incomplete;
use bigip_planner::baseline::trust::{self, AddPeer, Authority, Observed, RemovePeer, TrustStep};
use bigip_secrets::zeroize::Zeroizing;
use bigip_transport::TmshCarrier;

use super::TmshCodec;
use super::device_groups;
use super::device_step::NativeStep;
use crate::port::Step;

pub(super) const DEVICES: &str = "cd / ; list /cm device recursive self-device management-ip";
pub(super) const DOMAIN: &str =
    "cd / ; list /cm trust-domain Common/Root ca-devices non-ca-devices";

pub(super) fn full(name: &str) -> String {
    match name.find('/') {
        Some(0) => name.into(),
        Some(_) => format!("/{name}"),
        None => format!("/Common/{name}"),
    }
}

pub(super) fn one<'a>(rows: &'a [Setting], key: &str) -> Option<&'a str> {
    let mut found = rows.iter().filter(|row| row.key == key);
    let value = found.next()?.value.trim();
    found.next().is_none().then_some(value)
}

/// The names of `cm` stanzas of one component, with their settings.
pub(super) fn stanzas(text: &str, component: &str) -> Option<Vec<(String, Vec<Setting>)>> {
    let (stanzas, complete) = tmsh::stanzas(text);
    if !complete || stanzas.is_empty() {
        return None;
    }
    stanzas
        .iter()
        .map(|stanza| match tmsh::words(&stanza.header).as_slice() {
            [module, kind, name] if module == "cm" && kind == component => {
                Some((full(name), tmsh::settings(&stanza.body)))
            }
            _ => None,
        })
        .collect()
}

pub(super) type Records = (String, BTreeMap<String, Option<String>>);

pub(super) fn devices(text: &str) -> Option<Records> {
    let mut local = None;
    let mut found = BTreeMap::new();
    for (name, rows) in stanzas(text, "device")? {
        match one(&rows, "self-device")? {
            "true" if local.is_none() => local = Some(name.clone()),
            "false" => {}
            _ => return None,
        }
        let address = one(&rows, "management-ip")
            .and_then(|text| text.parse::<std::net::IpAddr>().ok())
            .map(|ip| ip.to_string());
        if found.insert(name, address).is_some() {
            return None;
        }
    }
    Some((local?, found))
}

fn members(rows: &[Setting], key: &str) -> Option<BTreeSet<String>> {
    match one(rows, key)? {
        "none" => Some(BTreeSet::new()),
        value => Some(
            tmsh::words(value.strip_prefix('{')?.strip_suffix('}')?)
                .iter()
                .map(|name| full(name))
                .collect(),
        ),
    }
}

/// The members of the trust domain that can sign certificates, and the others.
pub(super) fn domain(text: &str) -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    let domains = stanzas(text, "trust-domain")?;
    let [(name, rows)] = domains.as_slice() else {
        return None;
    };
    (name == "/Common/Root").then_some(())?;
    Some((
        members(rows, "ca-devices")?,
        members(rows, "non-ca-devices")?,
    ))
}

fn observed(device_text: &str, domain_text: &str, group_text: &str) -> Option<Observed> {
    let (local, devices) = devices(device_text)?;
    let (certificate, subordinate) = domain(domain_text)?;
    let groups = device_groups::groups(group_text).map(|groups| {
        groups
            .into_iter()
            .filter(|(_, group)| !group.system)
            .map(|(name, group)| (name, group.members))
            .collect()
    });
    Some(Observed {
        local,
        devices,
        certificate,
        subordinate,
        groups,
    })
}

const fn role(authority: Authority) -> &'static str {
    match authority {
        Authority::Certificate => "ca-device",
        Authority::Subordinate => "non-ca-device",
    }
}

fn removal(peer: &RemovePeer) -> String {
    format!(
        "run /cm remove-from-trust {} device-name {}",
        role(peer.authority),
        peer.name.trim_start_matches("/Common/"),
    )
}

fn command(peer: &AddPeer, password: &str) -> String {
    format!(
        "run /cm add-to-trust {} device {} device-name {} sha1-fingerprint {} username {} password {password}",
        role(peer.authority),
        peer.address,
        peer.name.trim_start_matches("/Common/"),
        peer.sha1_fingerprint,
        peer.username,
    )
}

impl NativeStep for TrustStep {
    const NAME: &'static str = "device-trust";

    fn operation(&self) -> String {
        match self {
            Self::Add(_) => "add-peer".into(),
            Self::Remove(_) => "remove-peer".into(),
        }
    }

    fn footprint(&self) -> String {
        let (Self::Add(AddPeer { name, .. }) | Self::Remove(RemovePeer { name, .. })) = self;
        format!("device.trust.{name}")
    }

    fn native(&self, _: &Observed) -> Result<Step, Problem> {
        Ok(Step::Tmsh {
            command: match self {
                Self::Add(peer) => command(peer, &format!("<secret {}>", peer.password)),
                Self::Remove(peer) => removal(peer),
            },
        })
    }

    fn secret<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
    ) -> Result<Option<Zeroizing<String>>, Problem> {
        let Self::Add(peer) = self else {
            return Ok(None);
        };
        codec.driver.protects_input()?;
        let value = codec.step_secret(&peer.password)?;
        // tmsh reads `none` as no value, and ends a command at a line break.
        if *value == "none" || value.chars().any(char::is_control) {
            return Err(bigip_call::secret::problem(
                "invalid_value",
                format!(
                    "tmsh cannot take the value for {} on one line",
                    peer.password
                ),
            )
            .delivered(Delivery::NotSent));
        }
        Ok(Some(value))
    }

    fn send<C: TmshCarrier>(
        &self,
        codec: &TmshCodec<C>,
        call: &Call,
        _: &Observed,
        secret: Option<&str>,
    ) -> Result<(), Problem> {
        let peer = match self {
            Self::Add(peer) => peer,
            Self::Remove(peer) => return codec.send_step(call, removal(peer)),
        };
        let secret = secret.ok_or_else(|| incomplete("the trust step has no resolved password"))?;
        let password = Zeroizing::new(quote(secret).into_owned());
        codec.send_step_secret(call, &Zeroizing::new(command(peer, &password)))
    }

    fn read<C: TmshCarrier>(
        codec: &TmshCodec<C>,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Observed, Problem> {
        if *key != trust::key() {
            return Err(incomplete("a device has one trust domain"));
        }
        let devices = codec.software_read(call, DEVICES)?;
        let domain = codec.software_read(call, DOMAIN)?;
        let groups = codec.software_read(call, device_groups::GROUPS)?;
        observed(&devices.stdout, &domain.stdout, &groups.stdout).ok_or_else(|| {
            Problem::new(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                "the device did not report a complete trust domain",
            )
        })
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_conf_tree::value::{self, Address, ObjectPath, PoolMember};
use bigip_estate::{Action, AuthorityKind, Change, Endpoint, Placement, Snapshot};
use bigip_model::{
    lifecycle::{Kind, ObjectId, Observation},
    secret::is_secret_field,
};
use serde_json::Value;

use super::{Manifest, Object, Plan, PlanError};

/// Why a plan is not possible on a placement.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PlacementError {
    #[error(transparent)]
    Plan(#[from] PlanError),
    /// The rules of the estate found faults, or a function of the user must
    /// answer first.
    #[error(transparent)]
    Estate(#[from] bigip_estate::Error),
}

impl Plan {
    /// Makes a plan on the units of a placement, and compares each object that
    /// it manages with the rules of the estate.
    ///
    /// The placement supplies the LTM and DNS authorities, so a manifest cannot
    /// select other devices. `observed` says which objects exist. For a rule, an
    /// object that is not in `observed` exists.
    ///
    /// # Errors
    /// Returns an error if the manifest is not valid, if a rule finds a fault or
    /// if a function of the estate fails.
    pub fn for_placement(
        mut manifest: Manifest,
        snapshot: &Snapshot,
        placement: &Placement,
        observed: &BTreeMap<ObjectId, Observation>,
    ) -> Result<Self, PlacementError> {
        if manifest.application != placement.application {
            let Manifest { application, .. } = &manifest;
            let message = format!(
                "the placement of {} is not for {application}",
                placement.application
            );
            return Err(PlanError::Invalid(message).into());
        }
        manifest.authorities.retain(|_, authority| {
            matches!(authority.kind, AuthorityKind::Waf | AuthorityKind::Firewall)
        });
        manifest.authorities.extend(placement.authorities.clone());
        let plan = Self::build(manifest)?;
        let managed = plan.steps.iter().filter(|step| !step.object.borrowed);
        let changes: Vec<_> = managed
            .map(|step| plan.change(&step.object, placement, observed.get(&step.object.id)))
            .collect::<Result<_, _>>()?;
        snapshot.check(placement, &changes)?;
        Ok(plan)
    }

    /// The object as the rules of an estate see it.
    fn change(
        &self,
        object: &Object,
        placement: &Placement,
        observed: Option<&Observation>,
    ) -> Result<Change, PlanError> {
        let Object {
            id,
            desired,
            requires,
            ..
        } = object;
        let action = match observed {
            Some(Observation::Absent | Observation::VersionedAbsent { .. }) => Action::Create,
            _ => Action::Modify,
        };
        // An authority can have a name that is not the name of a unit.
        let mut units = placement.roles.values().flatten();
        let is_unit =
            units.any(|unit| unit.name == id.authority || unit.devices.contains(&id.authority));
        let authority = self.manifest.authorities.get(&id.authority);
        let unit = match authority {
            Some(authority) if !is_unit => &authority.writer,
            _ => &id.authority,
        };
        let mut uses: BTreeSet<_> = requires
            .iter()
            .filter(|other| other.authority == id.authority)
            .map(|other| other.name.clone())
            .collect();
        add_paths(id.kind, desired, &mut uses);
        let mut change = Change::new(action, unit, tmsh_type(id.kind), &id.name).uses(uses);
        if id.kind == Kind::Virtual
            && let Some(destination) = desired.get("destination")
        {
            change = change.address(endpoint(id, destination)?);
        }
        if id.kind == Kind::Pool
            && let Some(Value::Array(members)) = desired.get("members")
        {
            let members = members.iter().map(|member| endpoint(id, member));
            change = change.members(members.collect::<Result<Vec<_>, _>>()?);
        }
        Ok(change)
    }
}

const fn tmsh_type(kind: Kind) -> &'static str {
    match kind {
        Kind::Monitor => "ltm monitor",
        Kind::Pool => "ltm pool",
        Kind::Rule => "ltm rule",
        Kind::Virtual => "ltm virtual",
        Kind::Profile => "ltm profile",
        Kind::FirewallPolicy => "security firewall policy",
        Kind::WafPolicy => "asm policy",
        Kind::DnsServerVirtual => "gtm server virtual-servers",
        Kind::DnsPool => "gtm pool",
        Kind::WideIp => "gtm wideip",
    }
}

/// Reads an address that a virtual server or a pool member has.
fn endpoint(id: &ObjectId, value: &Value) -> Result<Endpoint, PlanError> {
    let invalid = |reason: &str| PlanError::Invalid(format!("{}: {value} {reason}", id.name));
    let member =
        serde_json::from_value(value.clone()).map_err(|_| invalid("is not an endpoint"))?;
    let endpoint = match member {
        PoolMember::Named(member) => member.address,
        PoolMember::Endpoint(endpoint) => endpoint,
    };
    let value::Endpoint {
        address,
        route_domain,
        port,
        ..
    } = endpoint;
    let Address::Ip(address) = address else {
        // A rule on addresses must not pass because nobody looked one up.
        return Err(invalid(
            "is a host name, and the rules of the estate need its address",
        ));
    };
    Ok(Endpoint {
        address: bigip_estate::Address {
            ip: address.addr,
            route_domain: route_domain
                .map(|domain| domain.id)
                .or(address.route_domain),
        },
        port,
    })
}

/// Adds the paths that the fields of an object refer to.
///
/// The text of an iRule, a description, the requests of a monitor and the
/// location of a secret can contain other text that looks like a path.
fn add_paths(kind: Kind, value: &Value, paths: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            let words = text.split_whitespace();
            let is_path = |word: &&str| ObjectPath::parse_qualified(word).is_ok();
            paths.extend(words.filter(is_path).map(str::to_owned));
        }
        Value::Array(values) => values
            .iter()
            .for_each(|value| add_paths(kind, value, paths)),
        Value::Object(fields) => {
            for (name, value) in fields {
                let is_reference = match kind {
                    _ if is_secret_field(name) => false,
                    Kind::Rule => false,
                    Kind::Monitor => name == "defaultsFrom",
                    _ => !matches!(name.as_str(), "destination" | "members" | "description"),
                };
                if is_reference {
                    add_paths(kind, value, paths);
                }
            }
        }
        _ => {}
    }
}

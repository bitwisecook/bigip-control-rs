// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_application::native::{
    Document, NameFacts, Names, NamingPolicy, SitePlacement, SiteTarget, Workload,
};

use crate::{Class, Problem, estate::Placement};

/// Reviewed authority names by role and selected unit name.
pub type PlacementAuthorities = BTreeMap<String, BTreeMap<String, String>>;

/// Compiles a native document against the selected units of an estate placement.
///
/// A derived dimension uses the selected units' inventory labels. Each role
/// selects a named writable authority for its unit, and the authority must
/// match the unit's membership.
/// A role that no plan can change, such as a static egress, selects one device
/// of its unit. Only a borrowed component can use it.
///
/// # Errors
/// Returns an error for mismatched applications, missing or ambiguous placement,
/// or invalid workload fields and dependencies.
pub fn compile_for_placement(
    document: &Document,
    placement: &Placement,
    bindings: &PlacementAuthorities,
) -> Result<BTreeMap<String, Workload>, Problem> {
    let resolved = targets(document, placement, bindings)?;
    document.compile_sites(bigip_adaptor::schema(), &resolved)
}

/// Names the components of a document on the selected units of an estate
/// placement. Give the result to [`Document::with_names`] before
/// [`compile_for_placement`], and keep it as `bound` for the next release.
///
/// # Errors
/// As [`Document::names`], or as [`compile_for_placement`] for the placement.
pub fn names_for_placement(
    document: &Document,
    placement: &Placement,
    bindings: &PlacementAuthorities,
    policy: &dyn NamingPolicy,
    facts: &NameFacts,
    bound: &Names,
) -> Result<Names, Problem> {
    let resolved = targets(document, placement, bindings)?;
    document.names(bigip_adaptor::schema(), &resolved, policy, facts, bound)
}

fn targets(
    document: &Document,
    placement: &Placement,
    bindings: &PlacementAuthorities,
) -> Result<SitePlacement, Problem> {
    if document.application() != placement.application {
        return Err(invalid(
            "the workload and estate placement name different applications",
        ));
    }
    let roles = document.roles().collect::<BTreeSet<_>>();
    let mut resolved = BTreeMap::new();
    for role in roles {
        let mut selected_units = BTreeSet::new();
        let targets = placement
            .units(role)
            .iter()
            .map(|unit| {
                if !selected_units.insert(unit.name.as_str()) {
                    return Err(invalid(format!(
                        "role {role} has multiple selected units named {}",
                        unit.name
                    )));
                }
                let name = bindings
                    .get(role)
                    .and_then(|units| units.get(&unit.name))
                    .ok_or_else(|| {
                        invalid(format!(
                            "selected unit {} for role {role} has no reviewed authority binding",
                            unit.name
                        ))
                    })?;
                if !unit.management.is_writable() {
                    // The placement gives no writer, so the name is a device to read.
                    if !unit.devices.contains(name) {
                        return Err(invalid(format!(
                            "{name} is not a device of unit {} for role {role}",
                            unit.name
                        )));
                    }
                    return Ok(SiteTarget {
                        authority: name.clone(),
                        labels: unit.labels.clone(),
                        folder: unit.folder.clone(),
                        read_only: Some(unit.management.to_string()),
                    });
                }
                let authority = placement.authorities.get(name).ok_or_else(|| {
                    invalid(format!(
                        "selected authority {name} for role {role} is absent from the placement"
                    ))
                })?;
                let members = unit.devices.iter().cloned().collect::<BTreeSet<_>>();
                if members.len() != unit.devices.len()
                    || authority.members != members
                    || !members.contains(&authority.writer)
                {
                    return Err(invalid(format!(
                        "selected authority {name} does not match unit {} for role {role}",
                        unit.name
                    )));
                }
                Ok(SiteTarget {
                    authority: name.clone(),
                    labels: unit.labels.clone(),
                    folder: unit.folder.clone(),
                    read_only: None,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        resolved.insert(role.to_owned(), targets);
    }
    Ok(resolved)
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.preview.path", message)
}

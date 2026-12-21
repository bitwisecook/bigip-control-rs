// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_application::native::{Document, SiteTarget, Workload};

use crate::{Class, Problem, estate::Placement};

/// Reviewed authority names by role and selected unit name.
pub type PlacementAuthorities = BTreeMap<String, BTreeMap<String, String>>;

/// Compiles a native document against the selected units of an estate placement.
///
/// A derived site dimension uses the selected units' site labels. Each role
/// selects a named writable authority for its unit, and the authority must
/// match the unit's membership.
///
/// # Errors
/// Returns an error for mismatched applications, missing or ambiguous placement,
/// or invalid workload fields and dependencies.
pub fn compile_for_placement(
    document: &Document,
    placement: &Placement,
    bindings: &PlacementAuthorities,
) -> Result<BTreeMap<String, Workload>, Problem> {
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
                    site: unit.labels.get("site").cloned(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        resolved.insert(role.to_owned(), targets);
    }
    document.compile_sites(bigip_adaptor::schema(), &resolved)
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.preview.path", message)
}

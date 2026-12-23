// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;

use super::{Component, Dimension, DimensionSource, Document, SitePlacement, invalid};

/// Bound the amount of work one document can add to a single-authority plan.
pub(super) const MAX_INSTANCES: usize = 10_000;

pub(super) type Bindings = BTreeMap<String, String>;

pub(super) struct Instance<'a> {
    pub id: String,
    pub component: &'a Component,
    pub bindings: Bindings,
    /// Empty if the document gives no name.
    pub native_name: String,
}

pub(super) type Instances<'a> = BTreeMap<&'a str, Vec<Instance<'a>>>;

fn validate(document: &Document, placed: bool) -> Result<(), Problem> {
    for (name, dimension) in &document.dimensions {
        match dimension {
            Dimension::Literal { values } => {
                validate_values(name, values.iter().map(String::as_str))?;
            }
            Dimension::Derived {
                from: DimensionSource::Placement,
                label,
            } if name != "site" || label.is_some() => {
                return Err(invalid(format!(
                    "dimension {name} takes only the site from placement: read another label from inventory"
                )));
            }
            Dimension::Derived { .. } => {
                if !placed {
                    return Err(invalid(format!(
                        "dimension {name} requires the selected units of an estate placement"
                    )));
                }
                if !identifier(name) {
                    return Err(invalid(format!("dimension {name} needs a valid name")));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn expand<'a>(
    document: &'a Document,
    placement: Option<&SitePlacement>,
) -> Result<Instances<'a>, Problem> {
    validate(document, placement.is_some())?;
    let mut expanded = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for (name, component) in &document.components {
        let dimensions: BTreeSet<_> = component.for_each.iter().map(String::as_str).collect();
        if dimensions.len() != component.for_each.len() {
            return Err(invalid(format!("component {name} repeats a dimension")));
        }
        // One unit binds all its labels together, so the derived dimensions
        // of a component are one axis of its expansion.
        let derived: Vec<_> = dimensions
            .iter()
            .filter_map(|dimension| {
                let label = document.dimensions.get(*dimension)?.label(dimension)?;
                Some((*dimension, label))
            })
            .collect();
        let mut assignments = vec![Bindings::new()];
        for dimension in dimensions {
            let values = match document.dimensions.get(dimension) {
                Some(Dimension::Literal { values }) => values
                    .iter()
                    .map(|value| vec![(dimension, value.as_str())])
                    .collect::<Vec<_>>(),
                Some(Dimension::Derived { .. }) if derived[0].0 != dimension => continue,
                Some(Dimension::Derived { .. }) => unit_values(
                    name,
                    component,
                    &derived,
                    placement.expect("validated estate placement"),
                )?,
                None => {
                    return Err(invalid(format!(
                        "component {name} uses unknown dimension {dimension}"
                    )));
                }
            };
            if assignments.len().saturating_mul(values.len()) > MAX_INSTANCES - ids.len() {
                return Err(too_many());
            }
            assignments = assignments
                .into_iter()
                .flat_map(|bound| {
                    values.iter().map(move |value| {
                        let mut bound = bound.clone();
                        bound.extend(
                            value
                                .iter()
                                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
                        );
                        bound
                    })
                })
                .collect();
        }

        if assignments.len() > MAX_INSTANCES - ids.len() {
            return Err(too_many());
        }
        let instances = assignments
            .into_iter()
            .map(|bindings| {
                let id = instance_id(name, &bindings);
                if !ids.insert(id.clone()) {
                    return Err(invalid(format!("duplicate component instance {id}")));
                }
                Ok(Instance {
                    native_name: render_name(
                        &id,
                        component.name.as_deref().unwrap_or_default(),
                        &bindings,
                    )?,
                    id,
                    component,
                    bindings,
                })
            })
            .collect::<Result<_, Problem>>()?;
        expanded.insert(name.as_str(), instances);
    }
    Ok(expanded)
}

impl Dimension {
    /// The inventory label with the values of a derived dimension.
    pub(super) fn label<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        match self {
            Self::Literal { .. } => None,
            Self::Derived { label, .. } => Some(label.as_deref().unwrap_or(name)),
        }
    }
}

/// The labels of each selected unit of a component's role, in placement
/// order. Two units with the same labels cannot be told apart.
fn unit_values<'a>(
    name: &str,
    component: &Component,
    derived: &[(&'a str, &'a str)],
    placement: &'a SitePlacement,
) -> Result<Vec<Vec<(&'a str, &'a str)>>, Problem> {
    let axes = derived
        .iter()
        .map(|(dimension, _)| *dimension)
        .collect::<Vec<_>>()
        .join(", ");
    let targets = component
        .role
        .as_ref()
        .and_then(|role| placement.get(role))
        .ok_or_else(|| {
            invalid(format!(
                "component {name} needs a placed role for the {axes} dimension"
            ))
        })?;
    let units = targets
        .iter()
        .map(|target| {
            derived
                .iter()
                .map(|(dimension, label)| {
                    let value = target.labels.get(*label).ok_or_else(|| {
                        invalid(format!(
                            "component {name} has a selected unit without a {label} label"
                        ))
                    })?;
                    Ok((*dimension, value.as_str()))
                })
                .collect()
        })
        .collect::<Result<Vec<Vec<_>>, Problem>>()?;
    let distinct: BTreeSet<_> = units.iter().collect();
    if units.is_empty()
        || distinct.len() != units.len()
        || units.iter().flatten().any(|(_, value)| !identifier(value))
    {
        return Err(invalid(format!(
            "dimension {axes} needs unique nonempty identifier values for the selected units of component {name}"
        )));
    }
    Ok(units)
}

fn validate_values<'a>(
    name: &str,
    values: impl Iterator<Item = &'a str> + Clone,
) -> Result<(), Problem> {
    let count = values.clone().count();
    let distinct: BTreeSet<_> = values.collect();
    if !identifier(name)
        || distinct.is_empty()
        || distinct.len() != count
        || distinct.iter().any(|value| !identifier(value))
    {
        return Err(invalid(format!(
            "dimension {name} needs a valid name and unique nonempty identifier values"
        )));
    }
    Ok(())
}

impl Instance<'_> {
    pub fn aligned_with(&self, consumer: &Self) -> bool {
        self.bindings.iter().all(|(dimension, value)| {
            consumer
                .bindings
                .get(dimension)
                .is_none_or(|selected| selected == value)
        })
    }
}

fn too_many() -> Problem {
    invalid(format!(
        "a workload can expand to at most {MAX_INSTANCES} instances"
    ))
}

pub(super) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

fn instance_id(name: &str, bindings: &Bindings) -> String {
    if bindings.is_empty() {
        return name.into();
    }
    let bound = bindings
        .iter()
        .map(|(dimension, value)| format!("{dimension}={value}"))
        .collect::<Vec<_>>()
        .join(",");
    format!("{name}{{{bound}}}")
}

pub(super) fn render_name(
    id: &str,
    template: &str,
    bindings: &Bindings,
) -> Result<String, Problem> {
    let mut name = String::new();
    let mut rest = template;
    while let Some((literal, placeholder)) = rest.split_once('{') {
        name.push_str(literal);
        let (dimension, tail) = placeholder
            .split_once('}')
            .ok_or_else(|| invalid(format!("component {id} has an unclosed name placeholder")))?;
        let value = bindings.get(dimension).ok_or_else(|| {
            invalid(format!(
                "component {id} has unbound name dimension {dimension}"
            ))
        })?;
        name.push_str(value);
        rest = tail;
    }
    name.push_str(rest);
    Ok(name)
}

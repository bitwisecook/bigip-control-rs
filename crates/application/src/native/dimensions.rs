// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;

use super::{Component, Document, invalid};

/// Bound the amount of work one document can add to a single-authority plan.
const MAX_INSTANCES: usize = 10_000;

pub(super) type Bindings = BTreeMap<String, String>;

pub(super) struct Instance<'a> {
    pub id: String,
    pub component: &'a Component,
    pub bindings: Bindings,
    pub native_name: String,
}

pub(super) type Instances<'a> = BTreeMap<&'a str, Vec<Instance<'a>>>;

pub(super) fn expand(document: &Document) -> Result<Instances<'_>, Problem> {
    for (name, dimension) in &document.dimensions {
        let distinct: BTreeSet<_> = dimension.values.iter().collect();
        if !identifier(name)
            || distinct.is_empty()
            || distinct.len() != dimension.values.len()
            || distinct.iter().any(|value| !identifier(value))
        {
            return Err(invalid(format!(
                "dimension {name} needs a valid name and unique nonempty identifier values"
            )));
        }
    }

    let mut expanded = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for (name, component) in &document.components {
        let dimensions: BTreeSet<_> = component.for_each.iter().map(String::as_str).collect();
        if dimensions.len() != component.for_each.len() {
            return Err(invalid(format!("component {name} repeats a dimension")));
        }
        let mut assignments = vec![Bindings::new()];
        for dimension in dimensions {
            let values = &document
                .dimensions
                .get(dimension)
                .ok_or_else(|| {
                    invalid(format!(
                        "component {name} uses unknown dimension {dimension}"
                    ))
                })?
                .values;
            if assignments.len().saturating_mul(values.len()) > MAX_INSTANCES - ids.len() {
                return Err(too_many());
            }
            assignments = assignments
                .into_iter()
                .flat_map(|bound| {
                    values.iter().map(move |value| {
                        let mut bound = bound.clone();
                        bound.insert(dimension.into(), value.clone());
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
                    native_name: render_name(&id, &component.name, &bindings)?,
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

fn identifier(value: &str) -> bool {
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

fn render_name(id: &str, template: &str, bindings: &Bindings) -> Result<String, Problem> {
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

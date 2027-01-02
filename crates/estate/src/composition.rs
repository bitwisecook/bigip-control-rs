// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Pure, attributed construction and ordered overlays.

pub mod tls;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use serde_json::Value;
use thiserror::Error;

use crate::{
    contracts::{TypeError, ValueType, child},
    definitions::{Location, Position},
};

/// An input value and its authenticated field origin.
#[derive(Clone, Eq, PartialEq)]
pub struct Input {
    pub value: Value,
    pub source: Location,
    pub writer: String,
}

impl fmt::Debug for Input {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Input")
            .field("source", &self.source)
            .field("writer", &self.writer)
            .finish_non_exhaustive()
    }
}

/// A named slot in a portable constructor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Slot {
    pub kind: ValueType,
    pub required: bool,
    pub default: Option<Input>,
    /// Principals allowed to edit the field after construction.
    pub editors: BTreeSet<String>,
}

/// A versioned schema for values with named constructor slots.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Schema {
    pub pin: String,
    pub slots: BTreeMap<String, Slot>,
}

/// One authored edit. An explicit clear removes a field. In the keyed
/// operations, keys are local to the selected field's collection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Edit {
    Set(Value),
    Clear,
    Insert { key: String, value: Value },
    Replace { key: String, value: Value },
    Remove { key: String },
}

/// Optional precondition for an ordered edit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PriorValue {
    Unspecified,
    Absent,
    Value(Value),
}

/// A change to a field. After editing a field, a further writer must name its
/// exact predecessor explicitly. The source of a conflict is retained.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Patch {
    pub slot: String,
    pub writer: String,
    pub source: Location,
    pub edit: Edit,
    pub expected: PriorValue,
    pub after: Option<Location>,
}

/// The current value of the constructor and the source of each applied edit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Composed {
    schema: Schema,
    values: BTreeMap<String, Input>,
    edits: BTreeMap<String, Vec<Location>>,
}

#[derive(Debug, Eq, Error, PartialEq)]
pub enum CompositionError {
    #[error("constructor input {0} has no declared slot")]
    UnknownSlot(String),
    #[error("constructor input {0} is required")]
    MissingSlot(String),
    #[error("{at}: edit to {slot} exceeds the explicit field delegation")]
    Denied { slot: String, at: Box<Location> },
    #[error("{at}: edit to {slot} conflicts with the expected predecessor")]
    Conflict {
        slot: String,
        at: Box<Location>,
        prior: Option<Box<Location>>,
    },
    #[error("{at}: {error}")]
    Type { at: Box<Location>, error: TypeError },
}

/// Bind the declared slots. Defaults fill only absent inputs.
///
/// # Errors
///
/// Fails on unknown or missing slots or values outside the declared type.
pub fn bind(
    schema: &Schema,
    mut inputs: BTreeMap<String, Input>,
) -> Result<Composed, CompositionError> {
    let mut values = BTreeMap::new();
    for (name, slot) in &schema.slots {
        match inputs.remove(name).or_else(|| slot.default.clone()) {
            Some(input) => {
                check(slot, name, &input.value, &input.source)?;
                values.insert(name.clone(), input);
            }
            None if slot.required => return Err(CompositionError::MissingSlot(name.clone())),
            None => {}
        }
    }
    if let Some((name, _)) = inputs.into_iter().next() {
        return Err(CompositionError::UnknownSlot(name));
    }
    Ok(Composed {
        schema: schema.clone(),
        values,
        edits: BTreeMap::new(),
    })
}

/// Apply a sequence of delegated edits to a copy of the input. Failure leaves
/// the caller's original values and provenance intact.
///
/// # Errors
///
/// Rejects undelegated edits, incompatible types and conflicts with a prior edit
/// or expected value.
pub fn overlay(base: &Composed, patches: &[Patch]) -> Result<Composed, CompositionError> {
    let mut candidate = base.clone();
    for patch in patches {
        candidate.apply(&base.schema, patch)?;
    }
    Ok(candidate)
}

impl Composed {
    #[must_use]
    pub fn field(&self, slot: &str) -> Option<&Input> {
        self.values.get(slot)
    }

    /// The ordered list of applied edit sources for this field.
    #[must_use]
    pub fn edits(&self, slot: &str) -> &[Location] {
        self.edits.get(slot).map_or(&[], Vec::as_slice)
    }

    fn apply(&mut self, schema: &Schema, patch: &Patch) -> Result<(), CompositionError> {
        let slot = schema
            .slots
            .get(&patch.slot)
            .ok_or_else(|| CompositionError::UnknownSlot(patch.slot.clone()))?;
        if !slot.editors.contains(&patch.writer) {
            return Err(CompositionError::Denied {
                slot: patch.slot.clone(),
                at: Box::new(patch.source.clone()),
            });
        }
        let current = self.values.get(&patch.slot);
        let history = self.edits.entry(patch.slot.clone()).or_default();
        let latest = history.last();
        let conflict = || CompositionError::Conflict {
            slot: patch.slot.clone(),
            at: Box::new(patch.source.clone()),
            prior: latest
                .or_else(|| current.map(|value| &value.source))
                .cloned()
                .map(Box::new),
        };
        if latest != patch.after.as_ref() {
            return Err(conflict());
        }
        let prior = current.map(|input| &input.value);
        let expected = match &patch.expected {
            PriorValue::Unspecified => true,
            PriorValue::Absent => prior.is_none(),
            PriorValue::Value(expected) => prior == Some(expected),
        };
        if !expected {
            return Err(conflict());
        }
        if let Edited::Value(value) = edited(prior, &patch.edit).ok_or_else(conflict)? {
            check(slot, &patch.slot, &value, &patch.source)?;
            self.values.insert(
                patch.slot.clone(),
                Input {
                    value,
                    source: patch.source.clone(),
                    writer: patch.writer.clone(),
                },
            );
        } else if slot.required {
            return Err(CompositionError::MissingSlot(patch.slot.clone()));
        } else {
            self.values.remove(&patch.slot);
        }
        history.push(patch.source.clone());
        Ok(())
    }
}

enum Edited {
    Value(Value),
    Removed,
}

fn edited(current: Option<&Value>, edit: &Edit) -> Option<Edited> {
    match edit {
        Edit::Set(value) => Some(Edited::Value(value.clone())),
        Edit::Clear => current.map(|_| Edited::Removed),
        Edit::Insert { key, value } => {
            let mut fields = current?.as_object()?.clone();
            if key.is_empty() || fields.contains_key(key) {
                return None;
            }
            fields.insert(key.clone(), value.clone());
            Some(Edited::Value(Value::Object(fields)))
        }
        Edit::Replace { key, value } => {
            let mut fields = current?.as_object()?.clone();
            *fields.get_mut(key)? = value.clone();
            Some(Edited::Value(Value::Object(fields)))
        }
        Edit::Remove { key } => {
            let mut fields = current?.as_object()?.clone();
            fields.remove(key)?;
            Some(Edited::Value(Value::Object(fields)))
        }
    }
}

fn check(
    slot: &Slot,
    name: &str,
    value: &Value,
    source: &Location,
) -> Result<(), CompositionError> {
    slot.kind
        .check(value)
        .map_err(|error| CompositionError::Type {
            error: TypeError {
                path: format!("{}{}", child("", name), error.path),
                reason: error.reason,
            },
            at: Box::new(source.clone()),
        })
}

/// A named expression's declared local dependencies. Input, import, provider
/// and late-output dependencies stay in their respective typed namespaces.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExpressionDependencies {
    pub source: Location,
    pub local_values: BTreeSet<String>,
}

/// A structured unresolved reference or dependency cycle.
#[derive(Debug, Eq, Error, PartialEq)]
pub enum DependencyError {
    #[error("{at}: local value {value} is not declared")]
    Missing { value: String, at: Box<Location> },
    #[error("local value cycle {path:?}")]
    Cycle { path: Vec<(String, Location)> },
    #[error("local value expansion exceeds its depth limit")]
    TooDeep,
}

/// Order local expressions so each declared dependency precedes its consumer.
/// Repeated uses of the same expression share one result. Unreachable
/// expressions cannot add requirements to the selected workload.
///
/// # Errors
///
/// Rejects missing dependencies, cycles and depth beyond the compiler budget.
pub fn dependency_order<'a>(
    graph: &'a BTreeMap<String, ExpressionDependencies>,
    selected: &'a BTreeSet<String>,
    max_depth: usize,
) -> Result<Vec<&'a str>, DependencyError> {
    let mut traversal = Traversal {
        graph,
        max_depth: max_depth.min(64),
        path: Vec::new(),
        done: BTreeSet::new(),
        ordered: Vec::new(),
    };
    for root in selected {
        traversal.visit(root, None)?;
    }
    Ok(traversal.ordered)
}

struct Traversal<'a> {
    graph: &'a BTreeMap<String, ExpressionDependencies>,
    max_depth: usize,
    path: Vec<(&'a str, &'a Location)>,
    done: BTreeSet<&'a str>,
    ordered: Vec<&'a str>,
}

impl<'a> Traversal<'a> {
    fn visit(&mut self, key: &'a str, from: Option<&Location>) -> Result<(), DependencyError> {
        if self.done.contains(key) {
            return Ok(());
        }
        let node = self
            .graph
            .get(key)
            .ok_or_else(|| DependencyError::Missing {
                value: key.into(),
                at: Box::new(from.cloned().unwrap_or_else(|| Location {
                    file: "selected local values".into(),
                    document: 0,
                    path: child("", key),
                    position: Position::default(),
                })),
            })?;
        if let Some(start) = self.path.iter().position(|(active, _)| *active == key) {
            return Err(DependencyError::Cycle {
                path: self.path[start..]
                    .iter()
                    .copied()
                    .chain([(key, &node.source)])
                    .map(|(key, origin)| (key.to_owned(), origin.clone()))
                    .collect(),
            });
        }
        if self.path.len() >= self.max_depth {
            return Err(DependencyError::TooDeep);
        }
        self.path.push((key, &node.source));
        for dependency in &node.local_values {
            self.visit(dependency, Some(&node.source))?;
        }
        self.path.pop();
        self.done.insert(key);
        self.ordered.push(key);
        Ok(())
    }
}

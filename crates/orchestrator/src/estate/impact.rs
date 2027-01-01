// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded dependency invalidation for one immutable estate graph.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::definitions::Digest;
use bigip_object::ObjectId;
use thiserror::Error;

use super::graph::{Dependency, Graph};

/// The exact material or scoped input that materially changed. Display-only
/// changes pass no material key. Unselected authorities have no dependents.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Input {
    Fact(Digest),
    Object(ObjectId),
    Authority(String),
    Output { unit: String, name: String },
    Deployment(String),
}

/// Reverse indexes are built once from resolved dependencies. The index knows
/// no provider client and requires no read when an unrelated key changes.
#[derive(Debug)]
pub struct Index {
    graph: Digest,
    roots: BTreeMap<Input, BTreeSet<String>>,
    dependents: BTreeMap<String, BTreeSet<String>>,
}

/// A resume position bound to this graph. Both emitted nodes and pending edges
/// are retained so page size and change order cannot duplicate a node.
#[derive(Debug)]
pub struct Cursor {
    graph: Digest,
    pending: BTreeSet<String>,
    emitted: BTreeSet<String>,
}

#[derive(Debug)]
pub struct Page {
    pub affected: Vec<String>,
    pub next: Option<Cursor>,
}

#[derive(Debug, Error)]
#[error("the impact cursor is stale or the requested budget is empty")]
pub struct Scope;

impl Index {
    /// Index the exact consumers of deployments, typed values, scoped facts,
    /// native references and writer stamps.
    #[must_use]
    pub fn from_graph(graph: &Graph) -> Self {
        let mut roots: BTreeMap<Input, BTreeSet<String>> = BTreeMap::new();
        let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (name, unit) in graph.units() {
            roots
                .entry(Input::Authority(unit.key.authority.clone()))
                .or_default()
                .insert(name.clone());
            roots
                .entry(Input::Deployment(name.clone()))
                .or_default()
                .insert(name.clone());
            for object in unit
                .footprint
                .changes
                .iter()
                .chain(&unit.footprint.references)
            {
                roots
                    .entry(Input::Object(object.clone()))
                    .or_default()
                    .insert(name.clone());
            }
            for dependency in unit.dependencies.keys() {
                match dependency {
                    Dependency::RequiresSuccess { producer } => {
                        dependents
                            .entry(producer.clone())
                            .or_default()
                            .insert(name.clone());
                    }
                    Dependency::Consumes {
                        producer, output, ..
                    } => {
                        roots
                            .entry(Input::Output {
                                unit: producer.clone(),
                                name: output.clone(),
                            })
                            .or_default()
                            .insert(name.clone());
                        dependents
                            .entry(producer.clone())
                            .or_default()
                            .insert(name.clone());
                    }
                    Dependency::RequiresFact { fact } => {
                        roots
                            .entry(Input::Fact(graph.facts()[fact].predicate))
                            .or_default()
                            .insert(name.clone());
                    }
                }
            }
        }
        Self {
            graph: graph.digest(),
            roots,
            dependents,
        }
    }

    /// Start invalidation for an exact set of changed inputs.
    #[must_use]
    pub fn start(&self, changes: &BTreeSet<Input>) -> Cursor {
        let pending = changes
            .iter()
            .filter_map(|input| self.roots.get(input))
            .flatten()
            .cloned()
            .collect();
        Cursor {
            graph: self.graph,
            pending,
            emitted: BTreeSet::new(),
        }
    }

    /// Expand a bounded page over the existing index. Submitting a page's work
    /// still requires the affected successor candidate and approval.
    ///
    /// # Errors
    /// The cursor belongs to a different graph or the caller has no budget.
    pub fn advance(&self, mut cursor: Cursor, budget: usize) -> Result<Page, Scope> {
        if cursor.graph != self.graph || budget == 0 {
            return Err(Scope);
        }
        let mut affected = Vec::new();
        while affected.len() < budget {
            let Some(name) = cursor.pending.pop_first() else {
                break;
            };
            cursor.emitted.insert(name.clone());
            if let Some(next) = self.dependents.get(&name) {
                cursor
                    .pending
                    .extend(next.difference(&cursor.emitted).cloned());
            }
            affected.push(name);
        }
        let next = (!cursor.pending.is_empty()).then_some(cursor);
        Ok(Page { affected, next })
    }
}

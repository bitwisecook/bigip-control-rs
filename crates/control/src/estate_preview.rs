// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read-only SDK composition of a checked estate graph and scoped observations.

use std::fmt;

use bigip_orchestrator::estate::{
    consistency::{
        Contract, ContractError, Cut, Expectation, ObligationKey, Reading, Relation, Report,
    },
    graph::{Graph, GraphError, Pack, Program},
    inventory::Time,
    qualification::Qualified,
};

/// An estate preview over immutable inputs. It has no provider or device
/// executor. The caller supplies already scoped, attributable readings.
#[derive(Debug)]
pub struct EstatePreview {
    graph: Graph,
    consistency: Contract,
}

/// Reasons a preview cannot freeze an exact graph and observation contract.
#[derive(Debug)]
pub enum EstatePreviewError {
    Graph(GraphError),
    Contract(ContractError),
}

impl fmt::Display for EstatePreviewError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Graph(error) => error.fmt(out),
            Self::Contract(error) => error.fmt(out),
        }
    }
}

impl std::error::Error for EstatePreviewError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Graph(error) => Some(error),
            Self::Contract(error) => Some(error),
        }
    }
}

impl EstatePreview {
    /// Freeze the same graph and obligations used to compare a configuration.
    ///
    /// # Errors
    ///
    /// Returns an explicit unresolved relationship, pack capability or
    /// comparison requirement instead of a partial runnable graph.
    pub fn build(
        program: &Program,
        placement: &Qualified,
        pack: Option<&dyn Pack>,
        expectations: impl IntoIterator<Item = Expectation>,
        relations: impl IntoIterator<Item = Relation>,
    ) -> Result<Self, EstatePreviewError> {
        let graph = Graph::compile(program, placement, pack).map_err(EstatePreviewError::Graph)?;
        let consistency = Contract::freeze(&graph, expectations, relations)
            .map_err(EstatePreviewError::Contract)?;
        Ok(Self { graph, consistency })
    }

    /// The projected unit order, prerequisites and effect scopes.
    #[must_use]
    pub const fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The exact subjects and facets an authorised reader needs to inspect.
    pub fn observations(&self) -> impl Iterator<Item = &ObligationKey> {
        self.consistency.obligations()
    }

    /// Evaluate returned evidence without sending a device or provider effect.
    #[must_use]
    pub fn compare(&self, cut: Cut, now: Time, observations: &[Reading]) -> Report {
        self.consistency.compare(cut, now, observations)
    }
}

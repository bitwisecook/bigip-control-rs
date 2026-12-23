// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Offline plans for blue/green and canary releases.

mod rollout;
mod strategy;

pub use rollout::{GateDecision, Progress, Rollout};
pub use strategy::{ReleaseStrategy, ReleaseView, Scope, Share, StageIntent, TrafficStage};

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::estate::{
    Allocation, Manifest, Plan, PlanError, WeightedTarget, allocation::BASIS_POINTS,
};
use bigip_object::ObjectId;

#[derive(Clone, Debug, Deserialize)]
pub struct Ingress {
    pub listener: ObjectId,
    pub blue: ObjectId,
    pub green: ObjectId,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "strategy", rename_all = "snake_case", deny_unknown_fields)]
pub enum Strategy {
    BlueGreen,
    Canary { stages: Vec<BTreeMap<String, u16>> },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub topology: Manifest,
    pub blue_revision: String,
    pub green_revision: String,
    pub ingress: BTreeMap<String, Ingress>,
    pub rollout: Strategy,
    /// The share of green now, in basis points, for each scope that has some.
    #[serde(default)]
    pub serving: BTreeMap<String, u16>,
}

#[derive(Debug)]
pub struct Stage {
    pub number: usize,
    pub name: String,
    pub promotion: bool,
    pub allocations: BTreeMap<String, Allocation>,
    pub estate: Plan,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("invalid application release: {0}")]
    Invalid(&'static str),
    #[error("traffic cannot move at {scope}: {reason}")]
    Excluded { scope: String, reason: String },
    #[error("{scope} cannot have {share} basis points: its smallest change is {granularity}")]
    Granularity {
        scope: String,
        share: u16,
        granularity: u16,
    },
    #[error("the release strategy failed: {0}")]
    Strategy(Box<bigip_call::Problem>),
    #[error(transparent)]
    Estate(#[from] PlanError),
}

impl Release {
    /// Returns all stages of the release. The estate journal of a stage holds
    /// the observations that its rollback restores.
    ///
    /// # Errors
    /// Returns an error if a scope, the topology, a revision or the order of
    /// the stages is not valid.
    pub fn plan(self) -> Result<Vec<Stage>, Error> {
        self.plan_with(&self.rollout)
    }

    /// Returns all stages of the release, with a strategy in the place of
    /// `rollout`.
    ///
    /// # Errors
    /// As [`Release::plan`], or a problem of the strategy.
    pub fn plan_with(
        &self,
        strategy: &(impl ReleaseStrategy + ?Sized),
    ) -> Result<Vec<Stage>, Error> {
        if self.blue_revision.trim().is_empty()
            || self.green_revision.trim().is_empty()
            || self.blue_revision == self.green_revision
            || self.ingress.is_empty()
            || self.ingress.keys().any(|scope| scope.trim().is_empty())
        {
            return Err(Error::Invalid(
                "distinct revisions and named ingress scopes are required",
            ));
        }
        let site_listeners: BTreeMap<_, _> = self
            .topology
            .sites
            .iter()
            .map(|site| (&site.name, &site.listener))
            .collect();
        let mut listeners = BTreeSet::new();
        for (scope, ingress) in &self.ingress {
            if site_listeners.get(scope) != Some(&&ingress.listener)
                || !listeners.insert(&ingress.listener)
            {
                return Err(Error::Invalid(
                    "each scope must name its own topology site and listener",
                ));
            }
        }
        let topology = Plan::build(self.topology.clone())?;
        if self
            .serving
            .keys()
            .any(|scope| !self.ingress.contains_key(scope))
        {
            return Err(Error::Invalid(
                "the present allocation names an unknown ingress scope",
            ));
        }
        let view = ReleaseView {
            application: self.topology.application.clone(),
            blue_revision: self.blue_revision.clone(),
            green_revision: self.green_revision.clone(),
            scopes: self
                .ingress
                .keys()
                .map(|scope| {
                    let green = self.serving.get(scope).copied().unwrap_or(0);
                    let scope = scope.clone();
                    (
                        scope,
                        Scope {
                            green,
                            ..Scope::default()
                        },
                    )
                })
                .collect(),
        };
        let mut plan = Vec::new();
        for stage in view.stages(strategy)? {
            let number = stage.number;
            let allocations: BTreeMap<_, _> = stage
                .shares
                .into_iter()
                .map(|(scope, share)| {
                    let ingress = &self.ingress[&scope];
                    let allocation = Allocation {
                        ingress: ingress.listener.clone(),
                        before: ingress.weights(share.before),
                        after: ingress.weights(share.after),
                    };
                    (scope, allocation)
                })
                .collect();
            let revision = format!(
                "{}/release/{}/{}/stage/{number}",
                self.topology.revision, self.blue_revision, self.green_revision
            );
            let changes = allocations.values().cloned().collect::<Vec<_>>();
            let estate = topology.allocate(revision, &changes)?;
            plan.push(Stage {
                number,
                name: stage.name,
                promotion: stage.promotion,
                allocations,
                estate,
            });
        }
        Ok(plan)
    }
}

impl Ingress {
    fn weights(&self, green: u16) -> Vec<WeightedTarget> {
        vec![
            WeightedTarget {
                target: self.blue.clone(),
                basis_points: BASIS_POINTS - green,
            },
            WeightedTarget {
                target: self.green.clone(),
                basis_points: green,
            },
        ]
    }
}

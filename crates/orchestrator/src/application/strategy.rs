// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The order in which traffic moves to a new revision.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;
use serde::{Deserialize, Serialize};

use super::{Error, Strategy};
use crate::estate::allocation::BASIS_POINTS;

/// The largest number of stages that a strategy can give.
const MAX_STAGES: usize = 1_000;

/// What a release strategy knows. It has logical scopes, and no device.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseView {
    pub application: String,
    pub blue_revision: String,
    pub green_revision: String,
    /// The places where traffic can move, such as a site.
    pub scopes: BTreeMap<String, Scope>,
}

/// One place where traffic can move from blue to green.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    /// The verified share of green now, in basis points.
    pub green: u16,
    /// The smallest change that the control can make. Each share must be a
    /// multiple of it, because a share is never rounded.
    pub granularity: u16,
    /// Why traffic cannot move here, such as DNS that gives one address for
    /// the two revisions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded: Option<String>,
    pub labels: BTreeMap<String, String>,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            green: 0,
            granularity: 1,
            excluded: None,
            labels: BTreeMap::new(),
        }
    }
}

/// What one stage must do. A scope that it omits keeps its share.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StageIntent {
    /// The name in the journal. It must be different in each stage.
    pub name: String,
    /// The new share of green in each scope, in basis points.
    pub green: BTreeMap<String, u16>,
}

/// Gives the stages of a release. It makes no write.
///
/// [`ReleaseView::stages`] checks the result, so a strategy of a user cannot
/// name an unknown scope or an unsupported share.
pub trait ReleaseStrategy {
    /// # Errors
    /// The release is not possible with this strategy.
    fn stages(&self, view: &ReleaseView) -> Result<Vec<StageIntent>, Error>;
}

/// The stages of a planner in another program.
impl ReleaseStrategy for [StageIntent] {
    fn stages(&self, _: &ReleaseView) -> Result<Vec<StageIntent>, Error> {
        Ok(self.to_vec())
    }
}

impl ReleaseStrategy for Strategy {
    fn stages(&self, view: &ReleaseView) -> Result<Vec<StageIntent>, Error> {
        let changes = match self {
            Self::BlueGreen => {
                vec![
                    view.scopes
                        .keys()
                        .map(|key| (key.clone(), BASIS_POINTS))
                        .collect(),
                ]
            }
            Self::Canary { stages } if stages.len() >= 2 => stages.clone(),
            Self::Canary { .. } => {
                return Err(Error::Invalid(
                    "canary requires a partial stage and promotion",
                ));
            }
        };
        let mut current: BTreeMap<_, _> = view
            .scopes
            .iter()
            .map(|(name, scope)| (name, scope.green))
            .collect();
        let count = changes.len();
        for (index, stage) in changes.iter().enumerate() {
            for (scope, next) in stage {
                let before = current.get_mut(scope).ok_or(Error::Invalid(UNKNOWN))?;
                if next <= before {
                    return Err(Error::Invalid(
                        "green weights must increase within 10000 basis points",
                    ));
                }
                *before = *next;
            }
            let promotion = current.values().all(|&green| green == BASIS_POINTS);
            if promotion != (index + 1 == count) {
                return Err(Error::Invalid(
                    "every stage must change allocation and only the final stage may promote",
                ));
            }
        }
        let stages = changes.into_iter().enumerate();
        Ok(stages
            .map(|(index, green)| StageIntent {
                name: format!("stage-{}", index + 1),
                green,
            })
            .collect())
    }
}

const UNKNOWN: &str = "stage names an unknown ingress scope";

/// The share of green before and after a stage, in basis points.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Share {
    pub before: u16,
    pub after: u16,
}

/// A checked stage, with the shares that it must find.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TrafficStage {
    pub number: usize,
    pub name: String,
    /// All traffic uses green after this stage.
    pub promotion: bool,
    pub shares: BTreeMap<String, Share>,
}

impl ReleaseView {
    /// Gets the stages from a strategy, and checks each one.
    ///
    /// # Errors
    /// The strategy fails, or a stage has no change, a name that is used, an
    /// unknown or excluded scope, or a share that the control cannot make.
    pub fn stages(
        &self,
        strategy: &(impl ReleaseStrategy + ?Sized),
    ) -> Result<Vec<TrafficStage>, Error> {
        let intents = strategy.stages(self)?;
        if intents.is_empty() || intents.len() > MAX_STAGES {
            return Err(Error::Invalid("a release has 1 to 1000 stages"));
        }
        let mut current: BTreeMap<_, _> = self
            .scopes
            .iter()
            .map(|(name, scope)| (name.as_str(), scope.green))
            .collect();
        let mut names = BTreeSet::new();
        let mut stages = Vec::new();
        for (index, intent) in intents.into_iter().enumerate() {
            if intent.name.trim().is_empty() || !names.insert(intent.name.clone()) {
                return Err(Error::Invalid("each stage needs its own name"));
            }
            if intent.green.is_empty() {
                return Err(Error::Invalid("every stage must change allocation"));
            }
            let mut shares = BTreeMap::new();
            for (name, after) in intent.green {
                let scope = self.scopes.get(&name).ok_or(Error::Invalid(UNKNOWN))?;
                if let Some(reason) = &scope.excluded {
                    return Err(Error::Excluded {
                        scope: name,
                        reason: reason.clone(),
                    });
                }
                let before = current[name.as_str()];
                if after == before || after > BASIS_POINTS {
                    return Err(Error::Invalid(
                        "each share must change within 10000 basis points",
                    ));
                }
                if after % scope.granularity.max(1) != 0 {
                    return Err(Error::Granularity {
                        scope: name,
                        share: after,
                        granularity: scope.granularity,
                    });
                }
                if let Some(share) = current.get_mut(name.as_str()) {
                    *share = after;
                }
                shares.insert(name, Share { before, after });
            }
            stages.push(TrafficStage {
                number: index + 1,
                name: intent.name,
                promotion: self
                    .scopes
                    .iter()
                    .filter(|(_, scope)| scope.excluded.is_none())
                    .all(|(name, _)| current[name.as_str()] == BASIS_POINTS),
                shares,
            });
        }
        Ok(stages)
    }
}

impl From<Problem> for Error {
    fn from(problem: Problem) -> Self {
        Self::Strategy(Box::new(problem))
    }
}

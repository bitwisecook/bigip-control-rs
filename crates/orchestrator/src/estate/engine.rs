// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Native and engine ownership boundaries and aggregate completion evidence.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{
    definitions::Digest, inventory::Time, placement::qualification::AuthorityStamp,
};
use bigip_object::ObjectId;
use bigip_planner::as3::{self, Review};
use serde::Serialize;
use thiserror::Error;

use super::{
    consistency::Facet,
    graph::{Footprint, GraphError, Unit},
};

pub(super) fn check_overlaps(units: &BTreeMap<String, Unit>) -> Result<(), GraphError> {
    let mut owners = BTreeMap::new();
    let blocked = |unit: &Unit, reason| GraphError::Unresolved {
        at: Box::new(unit.source.clone()),
        reason,
    };
    for (name, unit) in units {
        for tenant in &unit.footprint.tenants {
            let key = as3::key(tenant)
                .filter(|_| unit.authority.is_some())
                .ok_or_else(|| {
                    blocked(
                        unit,
                        "a tenant claim lacks a native authority or valid tenant",
                    )
                })?;
            if owners.insert((&unit.key.authority, key), name).is_some() {
                return Err(blocked(
                    unit,
                    "two units claim the same declaration engine tenant",
                ));
            }
        }
    }
    for (name, unit) in units {
        for object in &unit.footprint.changes {
            let direct = as3::tenant(&object.object).map(|_| object.object.clone());
            let tenant = direct.or_else(|| as3::partition_of(&object.object));
            if let Some(tenant) = tenant
                && owners
                    .get(&(&object.authority, tenant))
                    .is_some_and(|owner| *owner != name)
            {
                return Err(blocked(
                    unit,
                    "a native or generated write crosses a claimed engine tenant",
                ));
            }
        }
    }
    Ok(())
}

/// The carrier's independently qualified group/save behaviour on this exact
/// build. Unknown materialisation or hidden commands leave no executable plan.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Effects {
    pub complete: bool,
    pub qualification: Digest,
    pub saves: bool,
    pub changed_membership: bool,
    pub generated: BTreeSet<ObjectId>,
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("the engine scope, tenant ownership or generated footprint is incomplete")]
    Scope,
    #[error("the engine version, membership, writer or lock key changed")]
    Stale,
    #[error("the engine evidence cannot be represented")]
    Encoding,
}

/// Reviewed selective AS3 deployment and its complete ownership boundary.
#[derive(Debug)]
pub struct As3 {
    authority: AuthorityStamp,
    reviews: BTreeMap<String, Review>,
    effects: Effects,
    footprint: Footprint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TenantOutcome {
    Succeeded,
    Failed,
    Unresolved,
}

/// One attributed readback of realised state and required persistence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TenantProof {
    pub outcome: TenantOutcome,
    pub effective: bool,
    pub saved_members: BTreeSet<String>,
    pub evidence: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Completion {
    Succeeded,
    Partial {
        succeeded: BTreeSet<String>,
        failed: BTreeSet<String>,
        pending: BTreeSet<String>,
    },
}

impl As3 {
    /// Bound a reviewed AS3 tenant set, including generated native children and
    /// any group-wide save. Membership changes need an independent onboarding
    /// operation.
    ///
    /// # Errors
    /// Missing coverage, unreviewed drift, unowned effects or invalid tenants.
    pub fn freeze(
        authority: AuthorityStamp,
        approved_tenants: &BTreeSet<String>,
        reviews: BTreeMap<String, Review>,
        effects: Effects,
    ) -> Result<Self, EngineError> {
        if !effects.complete
            || effects.changed_membership
            || reviews.is_empty()
            || reviews.keys().ne(approved_tenants)
            || authority.target_generation == 0
            || authority.writer_epoch == 0
        {
            return Err(EngineError::Scope);
        }
        let mut changes = effects.generated.clone();
        for (tenant, review) in &reviews {
            let object = as3::key(tenant).ok_or(EngineError::Scope)?;
            if review.version.is_empty()
                || !review.drift.is_empty()
                || review.lock_key.as_ref().is_some_and(String::is_empty)
                || review.changes.iter().any(|change| !change.is_in(tenant))
            {
                return Err(EngineError::Scope);
            }
            changes.insert(ObjectId {
                authority: authority.authority.clone(),
                object,
            });
            changes.extend(review.changes.iter().map(|change| ObjectId {
                authority: authority.authority.clone(),
                object: change.object(),
            }));
        }
        if effects.generated.iter().any(|object| {
            object.authority != authority.authority
                || as3::partition_of(&object.object)
                    .and_then(|tenant| as3::tenant(&tenant).map(str::to_owned))
                    .is_none_or(|tenant| !approved_tenants.contains(&tenant))
        }) {
            return Err(EngineError::Scope);
        }
        let material = Digest::of("estate.as3-effects", &(&authority, &reviews, &effects))
            .map_err(|_| EngineError::Encoding)?;
        let conflicts = authority
            .physical
            .iter()
            .map(|member| format!("bigip-member:{}", member.physical_id))
            .chain(std::iter::once(authority.authority.clone()))
            .collect();
        let mut required_facets = BTreeSet::from([
            (Facet::Running, "as3-tenants".into()),
            (Facet::Active, "as3-realised".into()),
        ]);
        if effects.saves {
            required_facets.insert((Facet::Saved, "as3-save".into()));
        }
        let footprint = Footprint {
            representation: "bigip/as3@1".into(),
            material,
            changes,
            references: BTreeSet::new(),
            tenants: approved_tenants.clone(),
            conflicts,
            required_facets,
        };
        Ok(Self {
            authority,
            reviews,
            effects,
            footprint,
        })
    }

    #[must_use]
    pub const fn footprint(&self) -> &Footprint {
        &self.footprint
    }

    /// Check the exact native scope, installed engine build and each current
    /// optimistic lock key immediately before the conditional deployment.
    ///
    /// # Errors
    /// Any changed target, tenant set, engine version or lock key.
    pub fn precondition(
        &self,
        authority: &AuthorityStamp,
        current: &BTreeMap<String, Review>,
    ) -> Result<(), EngineError> {
        if authority != &self.authority
            || current.keys().ne(self.reviews.keys())
            || current
                .iter()
                .any(|(tenant, fresh)| &self.reviews[tenant] != fresh)
        {
            return Err(EngineError::Stale);
        }
        Ok(())
    }

    /// Classify aggregate outcome only against the exact admitted tenant set.
    /// Missing, failed or not-yet-realised tenants retain partial effects.
    ///
    /// # Errors
    /// Evidence refers to an unrequested tenant, the wrong attempt, or stale cut.
    pub fn verify(
        &self,
        attempt: Digest,
        original: Digest,
        proof_until: Time,
        now: Time,
        observations: &BTreeMap<String, TenantProof>,
    ) -> Result<Completion, EngineError> {
        if attempt != original
            || proof_until <= now
            || observations
                .keys()
                .any(|tenant| !self.reviews.contains_key(tenant))
        {
            return Err(EngineError::Stale);
        }
        let mut succeeded = BTreeSet::new();
        let mut failed = BTreeSet::new();
        let mut pending = BTreeSet::new();
        let required = self
            .authority
            .physical
            .iter()
            .map(|member| format!("{}#{}", member.physical_id, member.incarnation))
            .collect::<BTreeSet<_>>();
        for tenant in self.reviews.keys() {
            let part = match observations.get(tenant) {
                Some(proof)
                    if proof.outcome == TenantOutcome::Succeeded
                        && proof.effective
                        && (!self.effects.saves || proof.saved_members == required) =>
                {
                    &mut succeeded
                }
                Some(proof) if proof.outcome == TenantOutcome::Failed => &mut failed,
                _ => &mut pending,
            };
            part.insert(tenant.clone());
        }
        Ok(if failed.is_empty() && pending.is_empty() {
            Completion::Succeeded
        } else {
            Completion::Partial {
                succeeded,
                failed,
                pending,
            }
        })
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Shared release ownership, proof and protected consumer edges.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::definitions::Digest;
use bigip_object::ObjectId;
use serde::{Deserialize, Serialize};

use super::{
    Committed, ConditionalStore, History, HistoryError, Progress, ReceiptKind, fingerprint,
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Mode {
    OnDemand,
    Eager,
    Preinstalled,
    External,
}

/// Exact definition, selected native representation and owner identity. The
/// desired projection and observed lifecycle epoch are distinct.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Projection {
    pub owner: Digest,
    pub definition: Digest,
    pub export: String,
    pub representation: String,
    pub native: ObjectId,
    pub material: Digest,
    pub generation: u64,
    pub members: BTreeSet<String>,
}

impl Projection {
    /// The exact key used to coalesce installation or select a usable release.
    ///
    /// # Errors
    ///
    /// Fails for a projection without a canonical encoding.
    pub fn identity(&self) -> Result<Digest, HistoryError> {
        fingerprint("estate.shared-projection", self)
    }
}

/// Evidence for all common, active and persisted obligations on a member.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MemberProof {
    pub material: Digest,
    pub active: bool,
    pub saved: bool,
    pub reading: Digest,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Proof {
    pub projection: Digest,
    pub generation: u64,
    pub epoch: u64,
    pub members: BTreeMap<String, MemberProof>,
    pub complete: bool,
    pub valid_until: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Inspection {
    Present(Proof),
    Absent {
        projection: Digest,
        complete: bool,
        observed_until: u64,
        evidence: Digest,
    },
    Foreign,
    Unknown,
}

/// One mandatory installed export in the resolved transitive closure.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Need {
    pub projection: Projection,
    pub mode: Mode,
    pub owner_run: Option<Digest>,
    pub owner_operation: Option<Digest>,
    pub evidence: Inspection,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Resolution {
    Reuse(Digest),
    Observe(Digest),
    Install {
        projection: Digest,
        owner_run: Digest,
        operation: Digest,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SharedBlocker {
    Inputs,
    Dependency,
    Conflict,
}

/// Current exact release and its small owner lifecycle.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Release {
    Installing {
        owner_run: Digest,
        operation: Digest,
        claim: Digest,
    },
    Active {
        owner_run: Option<Digest>,
        proof: Proof,
    },
    Retiring {
        epoch: u64,
    },
    Retired {
        epoch: u64,
        proof: Digest,
    },
}

/// Scoped reverse-use proof used to fence an idle shared release.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Retirement {
    pub owner_run: Digest,
    pub projection: Digest,
    pub expected_epoch: u64,
    pub complete: bool,
    pub has_external_users: bool,
    pub observed_until: u64,
    pub evidence: Digest,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum UseState {
    Pending,
    Active,
    Uncertain,
    Retained,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Use {
    pub epoch: u64,
    pub state: UseState,
    pub proof: Digest,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Catalogue {
    projections: BTreeMap<Digest, Projection>,
    releases: BTreeMap<Digest, Release>,
    native_owners: BTreeMap<Digest, Digest>,
    uses: BTreeMap<Digest, BTreeMap<Digest, Use>>,
}

impl Catalogue {
    pub(super) fn projection(&self, identity: Digest) -> Result<&Projection, HistoryError> {
        self.projections
            .get(&identity)
            .ok_or(HistoryError::Ineligible)
    }

    pub(super) fn active_projection(
        &self,
        identity: Digest,
        now: u64,
    ) -> Result<&Projection, HistoryError> {
        if matches!(self.releases.get(&identity), Some(Release::Active { proof, .. }) if proof.valid_until > now)
        {
            self.projection(identity)
        } else {
            Err(HistoryError::Ineligible)
        }
    }

    pub(super) fn protected(
        &self,
        consumer: Digest,
        projections: &BTreeSet<Digest>,
        now: u64,
        attached: bool,
    ) -> bool {
        projections.iter().all(|projection| {
            let Some(Release::Active { proof, .. }) = self.releases.get(projection) else {
                return false;
            };
            proof.valid_until > now
                && self
                    .uses
                    .get(projection)
                    .and_then(|uses| uses.get(&consumer))
                    .is_some_and(|edge| {
                        edge.epoch == proof.epoch
                            && (edge.state == UseState::Active
                                || (!attached && edge.state == UseState::Pending))
                    })
        })
    }
}

impl<S: ConditionalStore> History<S> {
    /// Preview a complete shared closure before starting any owner operation.
    ///
    /// # Errors
    ///
    /// Fails closed for unknown scope, late owners and incompatible existing
    /// releases. The result contains no grants for owner or consumer sends.
    pub fn shared_preflight(
        &mut self,
        consumer_run: Digest,
        resolved: bool,
        needs: &[Need],
        now: u64,
    ) -> Result<Result<Vec<Resolution>, SharedBlocker>, HistoryError> {
        let (_, image) = self.read_image()?;
        image.current(&consumer_run)?;
        if !resolved {
            return Ok(Err(SharedBlocker::Inputs));
        }
        let mut resolutions = Vec::new();
        let mut seen = BTreeSet::new();
        for need in needs {
            let key = need.projection.identity()?;
            if !seen.insert(key) {
                continue;
            }
            match resolve(&image, need, now)? {
                Ok(resolution) => resolutions.push(resolution),
                Err(blocker) => return Ok(Err(blocker)),
            }
        }
        Ok(Ok(resolutions))
    }

    /// Claim one independently authorised owner operation. Another consumer
    /// resolving the same exact installation will find this claim.
    ///
    /// # Errors
    ///
    /// Rejects missing authority, incomplete inspection, foreign provenance,
    /// mismatched material or an already claimed native key.
    pub fn claim_shared(
        &mut self,
        version: u64,
        transition: Digest,
        need: &Need,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        self.commit(
            version,
            transition,
            "estate.shared-claim",
            need,
            |image, _| {
                let Ok(Resolution::Install {
                    projection,
                    owner_run,
                    operation,
                }) = resolve(image, need, now)?
                else {
                    return Err(HistoryError::Ineligible);
                };
                let native = fingerprint("estate.shared-native-key", &need.projection.native)?;
                if image
                    .shared
                    .native_owners
                    .get(&native)
                    .is_some_and(|existing| *existing != projection)
                {
                    return Err(HistoryError::Conflict);
                }
                let claim = fingerprint("estate.shared-owner-operation", &(projection, owner_run))?;
                image.shared.native_owners.insert(native, projection);
                image
                    .shared
                    .projections
                    .insert(projection, need.projection.clone());
                image.shared.releases.insert(
                    projection,
                    Release::Installing {
                        owner_run,
                        operation,
                        claim,
                    },
                );
                Ok(ReceiptKind::Updated(claim))
            },
        )
    }

    /// Record a current externally inspected installation without a mutation.
    /// This operation cannot adopt or displace any conflicting native owner.
    ///
    /// # Errors
    ///
    /// Rejects partial or mismatched installation evidence.
    pub fn reuse_shared(
        &mut self,
        version: u64,
        transition: Digest,
        projection: &Projection,
        proof: &Proof,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        self.commit(
            version,
            transition,
            "estate.shared-reuse",
            &(projection, proof),
            |image, _| {
                let key = projection.identity()?;
                check_proof(projection, key, proof, now)?;
                let native = fingerprint("estate.shared-native-key", &projection.native)?;
                if image
                    .shared
                    .native_owners
                    .get(&native)
                    .is_some_and(|existing| *existing != key)
                {
                    return Err(HistoryError::Conflict);
                }
                let owner_run = match image.shared.releases.get(&key) {
                    Some(Release::Active {
                        owner_run,
                        proof: existing,
                    }) if existing.epoch == proof.epoch => *owner_run,
                    None => None,
                    Some(_) => return Err(HistoryError::Conflict),
                };
                image.shared.native_owners.insert(native, key);
                image.shared.projections.insert(key, projection.clone());
                image.shared.releases.insert(
                    key,
                    Release::Active {
                        owner_run,
                        proof: proof.clone(),
                    },
                );
                Ok(ReceiptKind::Updated(key))
            },
        )
    }

    /// Publish an owner deployment only after its verified operation and every
    /// required member facet. This only changes the owner's release record.
    ///
    /// # Errors
    ///
    /// Rejects stale owner heads, unresolved operations and incorrect proof.
    pub fn publish_shared(
        &mut self,
        version: u64,
        transition: Digest,
        projection: Digest,
        operation: Digest,
        proof: &Proof,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        self.commit(version, transition, "estate.shared-publish", &(projection, operation, proof), |image, _| {
            let expected = image.shared.projections.get(&projection).ok_or(HistoryError::Ineligible)?;
            check_proof(expected, projection, proof, now)?;
            let Release::Installing { owner_run, operation: expected_operation, .. } = image.shared.releases.get(&projection).ok_or(HistoryError::Ineligible)? else {
                return Err(HistoryError::Ineligible);
            };
            image.current(owner_run)?;
            let work = image.work.get(&operation).ok_or(HistoryError::Ineligible)?;
            if work.run != *owner_run
                || operation != *expected_operation
                || work.work.class != super::super::graph::Class::Shared
                || work.work.authority != expected.native.authority
                || work.work.target_generation != expected.generation
                || !matches!(&work.progress, Progress::Succeeded { outputs, .. } if outputs.get(&expected.export) == Some(&expected.material))
            {
                return Err(HistoryError::Ineligible);
            }
            image.shared.releases.insert(projection, Release::Active { owner_run: Some(*owner_run), proof: proof.clone() });
            Ok(ReceiptKind::Updated(projection))
        })
    }

    /// Protect every required use in one conditional transition before any
    /// workload operation attaches an installed projection.
    ///
    /// # Errors
    ///
    /// A missing release or changed observation blocks the entire closure.
    pub fn protect_shared(
        &mut self,
        version: u64,
        transition: Digest,
        consumer: Digest,
        needs: &[Need],
        resolved: bool,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        if !resolved {
            return Err(HistoryError::Ineligible);
        }
        self.commit(
            version,
            transition,
            "estate.shared-protect",
            &(consumer, needs),
            |image, _| {
                image.current(&consumer)?;
                for need in needs {
                    let key = need.projection.identity()?;
                    let Inspection::Present(observed) = &need.evidence else {
                        return Err(HistoryError::Ineligible);
                    };
                    let Some(Release::Active { proof, .. }) = image.shared.releases.get(&key)
                    else {
                        return Err(HistoryError::Ineligible);
                    };
                    if observed.epoch != proof.epoch || proof.valid_until <= now {
                        return Err(HistoryError::Conflict);
                    }
                    check_proof(&need.projection, key, observed, now)?;
                    let users = image.shared.uses.entry(key).or_default();
                    if let Some(previous) = users.get(&consumer)
                        && previous.epoch != observed.epoch
                    {
                        return Err(HistoryError::Conflict);
                    }
                    users.entry(consumer).or_insert(Use {
                        epoch: observed.epoch,
                        state: UseState::Pending,
                        proof: fingerprint("estate.shared-observation", observed)?,
                    });
                }
                Ok(ReceiptKind::Updated(consumer))
            },
        )
    }

    /// Fence new attachments before a separately authorised deletion.
    ///
    /// # Errors
    ///
    /// Refuses unproved external absence or any pending, active, uncertain or
    /// retained consumer.
    pub fn begin_shared_retirement(
        &mut self,
        version: u64,
        transition: Digest,
        retirement: &Retirement,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        self.commit(
            version,
            transition,
            "estate.shared-retire-begin",
            retirement,
            |image, _| {
                let owner = image.current(&retirement.owner_run)?.deployment;
                let projection = image
                    .shared
                    .projections
                    .get(&retirement.projection)
                    .ok_or(HistoryError::Ineligible)?;
                let Some(Release::Active { proof, .. }) =
                    image.shared.releases.get(&retirement.projection)
                else {
                    return Err(HistoryError::Ineligible);
                };
                if projection.owner != owner
                    || proof.epoch != retirement.expected_epoch
                    || !retirement.complete
                    || retirement.has_external_users
                    || now >= retirement.observed_until
                    || image
                        .shared
                        .uses
                        .get(&retirement.projection)
                        .is_some_and(|uses| !uses.is_empty())
                {
                    return Err(HistoryError::Conflict);
                }
                image.shared.releases.insert(
                    retirement.projection,
                    Release::Retiring { epoch: proof.epoch },
                );
                Ok(ReceiptKind::Updated(retirement.projection))
            },
        )
    }

    /// Read one exact release, including a still-unpublished installation.
    ///
    /// # Errors
    ///
    /// Fails if the authorised history cannot establish its committed state.
    pub fn shared_release(&mut self, projection: Digest) -> Result<Option<Release>, HistoryError> {
        Ok(self.read_image()?.1.shared.releases.remove(&projection))
    }

    /// Inspect a consumer's exact use without including unrelated consumer counts.
    ///
    /// # Errors
    ///
    /// Fails if the authorised history cannot establish its committed state.
    pub fn shared_use(
        &mut self,
        projection: Digest,
        consumer: Digest,
    ) -> Result<Option<Use>, HistoryError> {
        Ok(self
            .read_image()?
            .1
            .shared
            .uses
            .get(&projection)
            .and_then(|uses| uses.get(&consumer))
            .copied())
    }

    /// Advance only the named consumer edge. Failure and uncertainty retain the
    /// edge against future retirement.
    ///
    /// # Errors
    ///
    /// Rejects missing edges, stale epochs and unsupported transition order.
    pub fn shared_use_state(
        &mut self,
        version: u64,
        transition: Digest,
        projection: Digest,
        consumer: Digest,
        replacement: Use,
    ) -> Result<Committed, HistoryError> {
        self.commit(
            version,
            transition,
            "estate.shared-use-state",
            &(projection, consumer, &replacement),
            |image, _| {
                let current = image
                    .shared
                    .uses
                    .get_mut(&projection)
                    .and_then(|uses| uses.get_mut(&consumer))
                    .ok_or(HistoryError::Ineligible)?;
                if current.epoch != replacement.epoch
                    || !allowed_use(current.state, replacement.state)
                {
                    return Err(HistoryError::Conflict);
                }
                *current = replacement;
                Ok(ReceiptKind::Updated(projection))
            },
        )
    }
}

fn resolve(
    image: &super::Image,
    need: &Need,
    now: u64,
) -> Result<Result<Resolution, SharedBlocker>, HistoryError> {
    let identity = need.projection.identity()?;
    let result = match &need.evidence {
        Inspection::Unknown => Err(SharedBlocker::Inputs),
        Inspection::Foreign => Err(SharedBlocker::Conflict),
        Inspection::Present(proof) => {
            if check_proof(&need.projection, identity, proof, now).is_err() {
                Err(SharedBlocker::Conflict)
            } else {
                match image.shared.releases.get(&identity) {
                    Some(Release::Installing { .. }) | None => Ok(Resolution::Observe(identity)),
                    Some(Release::Active {
                        proof: published, ..
                    }) if published.epoch == proof.epoch && published.valid_until > now => {
                        Ok(Resolution::Reuse(identity))
                    }
                    Some(
                        Release::Active { .. } | Release::Retiring { .. } | Release::Retired { .. },
                    ) => Err(SharedBlocker::Conflict),
                }
            }
        }
        Inspection::Absent {
            projection,
            complete,
            observed_until,
            ..
        } => {
            if identity != *projection || !complete || now >= *observed_until {
                Err(SharedBlocker::Inputs)
            } else {
                match image.shared.releases.get(&identity) {
                    Some(Release::Installing { .. }) => Ok(Resolution::Observe(identity)),
                    Some(_) => Err(SharedBlocker::Conflict),
                    None => {
                        let owner = need
                            .owner_run
                            .and_then(|owner| image.current(&owner).ok().map(|run| (owner, run)));
                        if let Some((owner_run, _)) =
                            owner.filter(|(_, run)| run.deployment == need.projection.owner)
                            && need.mode == Mode::OnDemand
                            && let Some(operation) = need.owner_operation.filter(|operation| {
                                image.work.get(operation).is_some_and(|work| {
                                    work.run == owner_run
                                        && work.work.class == super::super::graph::Class::Shared
                                        && work.work.authority == need.projection.native.authority
                                        && work.work.target_generation == need.projection.generation
                                        && work.work.output_names.contains(&need.projection.export)
                                })
                            })
                        {
                            Ok(Resolution::Install {
                                projection: identity,
                                owner_run,
                                operation,
                            })
                        } else {
                            Err(SharedBlocker::Dependency)
                        }
                    }
                }
            }
        }
    };
    Ok(result)
}

fn check_proof(
    projection: &Projection,
    identity: Digest,
    proof: &Proof,
    now: u64,
) -> Result<(), HistoryError> {
    if proof.projection != identity
        || proof.epoch == 0
        || proof.generation != projection.generation
        || now >= proof.valid_until
        || !proof.complete
        || projection.members.is_empty()
        || !projection.members.iter().eq(proof.members.keys())
        || proof
            .members
            .values()
            .any(|member| member.material != projection.material || !member.active || !member.saved)
    {
        return Err(HistoryError::Ineligible);
    }
    Ok(())
}

fn allowed_use(from: UseState, to: UseState) -> bool {
    from == to
        || matches!(
            (from, to),
            (
                UseState::Pending,
                UseState::Active | UseState::Uncertain | UseState::Retained
            ) | (UseState::Active, UseState::Uncertain | UseState::Retained)
                | (UseState::Uncertain, UseState::Active | UseState::Retained)
        )
}

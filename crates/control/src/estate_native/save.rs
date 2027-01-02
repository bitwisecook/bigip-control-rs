// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Partition-scoped persistence after a verified group revision.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use bigip_adaptor::baseline::ha::{Convergence, GroupAudit};
use bigip_object::ObjectId;
use bigip_orchestrator::estate::{
    consistency::{Contract, Facet},
    definitions::Digest,
    graph::{Class as UnitClass, Declaration, Dependency, Footprint, Graph, Target, Unsupported},
    history::{Attempt, Event, Outcome, Work},
    inventory::Coverage,
    qualification::{AuthorityStamp, MemberIdentity},
    session::{Comparison, Executor, Qualification},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Call, Class, Delivery, Error, Problem, blocking::Adaptor};

use super::{CONFIG_SYNC_CONVERGENCE, NativeEvidence, group::check_predecessor};

/// The optional receipt of the verified saved partition on every peer.
pub const SAVED_PARTITION: &str = "saved-partition";

/// The physical selection and converged revision to persist.
#[derive(Clone, Debug, Serialize)]
pub struct PartitionSaveSelection {
    pub name: String,
    pub slot: String,
    pub owner: String,
    pub authority: AuthorityStamp,
    pub group: GroupAudit,
    pub partition: String,
}

/// Independent read of the complete persistence scope of one member.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PartitionSnapshot {
    pub member: MemberIdentity,
    pub partition: String,
    pub coverage: Coverage,
    /// The pinned canonical projection, including the supported scope of all
    /// persistence effects. Running and saved use this same projection.
    pub projection: Digest,
    pub running: Digest,
    pub saved: Digest,
}

/// Implementations must enumerate the complete contents affected by a partition
/// save, including member-local objects, and independently read saved state.
/// A partial API response, `ConfigSync` status, or a save acknowledgement alone
/// cannot provide complete coverage.
pub trait PartitionSaveReader {
    /// Read one member through its own pinned route, with no external effect.
    ///
    /// # Errors
    /// The canonical projection or scope of either view cannot be established.
    fn partition_snapshot(
        &mut self,
        call: &Call,
        member: &MemberIdentity,
        partition: &str,
    ) -> Result<PartitionSnapshot, Error>;
}

/// The exact complete partition before-image covered by one save approval.
#[derive(Debug)]
pub struct ReviewedPartitionSave {
    selection: PartitionSaveSelection,
    baseline: BTreeMap<String, PartitionSnapshot>,
    footprint: Footprint,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StoredSnapshot {
    projection: Digest,
    running: Digest,
    saved: Digest,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SaveState {
    Ready,
    Saved,
}

impl ReviewedPartitionSave {
    /// Read the whole persistence scope without sending a save.
    ///
    /// # Errors
    /// The selection is incomplete, a receiver is unsaved, or the independent
    /// reads do not prove the complete before-image at one converged revision.
    pub fn preview(
        selection: PartitionSaveSelection,
        adaptor: &Adaptor,
        call: &Call,
        reader: &mut impl PartitionSaveReader,
    ) -> Result<Self, Error> {
        validate_selection(&selection)?;
        let (_, baseline) = read_partition(&selection, adaptor, call, reader)?;
        Ok(Self::from_baseline(selection, baseline)?)
    }

    /// Keep the reviewed scope and exact before-images for read-only recovery.
    ///
    /// # Errors
    /// The reviewed material cannot be encoded.
    pub fn stored(&self) -> Result<Value, Problem> {
        let selection = serde_json::to_value(&self.selection).map_err(|_| scope())?;
        let projections: BTreeMap<_, _> = self
            .baseline
            .iter()
            .map(|(name, snapshot)| {
                (
                    name,
                    StoredSnapshot {
                        projection: snapshot.projection,
                        running: snapshot.running,
                        saved: snapshot.saved,
                    },
                )
            })
            .collect();
        Ok(json!({"version": 1, "selection": selection, "members": projections}))
    }

    /// Reopen the original review with material retained in the approved graph.
    ///
    /// # Errors
    /// The saved selection or partition before-image differs from the approval.
    pub fn reopen(
        selection: PartitionSaveSelection,
        stored: &Value,
        material: Digest,
    ) -> Result<Self, Problem> {
        validate_selection(&selection)?;
        if stored["version"] != 1
            || stored["selection"] != serde_json::to_value(&selection).map_err(|_| scope())?
        {
            return Err(scope());
        }
        let mut saved: BTreeMap<String, StoredSnapshot> =
            serde_json::from_value(stored["members"].clone()).map_err(|_| scope())?;
        let baseline = selection
            .authority
            .physical
            .iter()
            .map(|member| {
                let image = saved.remove(&member.name).ok_or_else(scope)?;
                Ok((
                    member.name.clone(),
                    PartitionSnapshot {
                        member: member.clone(),
                        partition: selection.partition.clone(),
                        coverage: Coverage::Complete,
                        projection: image.projection,
                        running: image.running,
                        saved: image.saved,
                    },
                ))
            })
            .collect::<Result<_, Problem>>()?;
        let review = Self::from_baseline(selection, baseline)?;
        if !saved.is_empty() || review.footprint.material != material {
            return Err(scope());
        }
        Ok(review)
    }

    fn from_baseline(
        selection: PartitionSaveSelection,
        baseline: BTreeMap<String, PartitionSnapshot>,
    ) -> Result<Self, Problem> {
        if baseline.iter().any(|(name, snapshot)| {
            *name != selection.authority.layout.writer && snapshot.running != snapshot.saved
        }) {
            return Err(scope());
        }
        let material = Digest::of("estate.reviewed-partition-save", &(&selection, &baseline))
            .map_err(|_| scope())?;
        let conflicts = selection
            .authority
            .physical
            .iter()
            .map(|member| format!("bigip-member:{}", member.physical_id))
            .chain(std::iter::once(selection.authority.authority.clone()))
            .collect();
        let footprint = Footprint {
            representation: "bigip/save-partition@1".into(),
            material,
            changes: [ObjectId::new(
                &selection.authority.authority,
                "sys/config",
                &format!("/{}", selection.partition),
            )]
            .into(),
            references: BTreeSet::new(),
            tenants: BTreeSet::new(),
            conflicts,
            required_facets: [(Facet::Saved, SAVED_PARTITION.into())].into(),
        };
        Ok(Self {
            selection,
            baseline,
            footprint,
        })
    }

    /// Lower the reviewed save using one exact convergence output.
    ///
    /// # Errors
    /// The declared unit, placement, owner or consumed material differs.
    pub fn footprint(
        &self,
        declaration: &Declaration,
        authority: Option<&AuthorityStamp>,
    ) -> Result<Footprint, Unsupported> {
        if declaration.name != self.selection.name
            || declaration.owner != self.selection.owner
            || !matches!(&declaration.target, Target::Device { slot } if slot == &self.selection.slot)
            || authority != Some(&self.selection.authority)
            || declaration.class != UnitClass::Service
            || !consumes_convergence(declaration.dependencies.iter().map(|(edge, _)| edge))
            || declaration
                .outputs
                .keys()
                .any(|name| name != SAVED_PARTITION)
        {
            return Err(Unsupported {
                capability: "save of one completely reviewed partition".into(),
            });
        }
        Ok(self.footprint.clone())
    }

    fn state(&self, observed: &BTreeMap<String, PartitionSnapshot>) -> Result<SaveState, Problem> {
        if observed.keys().ne(self.baseline.keys())
            || observed.iter().any(|(name, snapshot)| {
                let before = &self.baseline[name];
                snapshot.coverage != Coverage::Complete
                    || snapshot.member != before.member
                    || snapshot.partition != before.partition
                    || snapshot.projection != before.projection
                    || snapshot.running != before.running
            })
        {
            return Err(scope());
        }
        if observed
            .values()
            .all(|member| member.saved == member.running)
        {
            Ok(SaveState::Saved)
        } else if observed == &self.baseline {
            Ok(SaveState::Ready)
        } else {
            Err(scope())
        }
    }
}

/// The graph route for a single qualified partition save. A resumed attempt
/// only reads running and saved state and never dispatches another save.
pub struct PartitionSaveExecutor<E> {
    adaptor: Adaptor,
    reader: E,
    approved: BTreeMap<Digest, ReviewedPartitionSave>,
}

impl<E> fmt::Debug for PartitionSaveExecutor<E> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("PartitionSaveExecutor")
            .field("effects", &self.approved.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl<E> PartitionSaveExecutor<E> {
    #[must_use]
    pub const fn open(adaptor: Adaptor, reader: E) -> Self {
        Self {
            adaptor,
            reader,
            approved: BTreeMap::new(),
        }
    }

    /// Attach the exact reviewed persistence effect to the compiled graph.
    ///
    /// # Errors
    /// The unit differs from the review or was already registered.
    pub fn register(
        &mut self,
        graph: &Graph,
        reviewed: ReviewedPartitionSave,
    ) -> Result<(), Problem> {
        let name = &reviewed.selection.name;
        graph
            .units()
            .get(name)
            .filter(|unit| {
                unit.class == UnitClass::Service
                    && unit.authority.as_ref() == Some(&reviewed.selection.authority)
                    && unit.key.owner == reviewed.selection.owner
                    && unit.footprint == reviewed.footprint
                    && consumes_convergence(unit.dependencies.keys())
                    && unit.outputs.keys().all(|name| name == SAVED_PARTITION)
            })
            .ok_or_else(scope)?;
        let effect = graph.effect(name).map_err(|_| scope())?.ok_or_else(scope)?;
        let std::collections::btree_map::Entry::Vacant(slot) = self.approved.entry(effect) else {
            return Err(scope());
        };
        slot.insert(reviewed);
        Ok(())
    }
}

impl<E: NativeEvidence + PartitionSaveReader> Executor for PartitionSaveExecutor<E> {
    fn qualify(&mut self, call: &Call, work: &Work) -> Result<Qualification, Error> {
        let review = selected(&self.approved, work)?;
        let (current, readback, facts) = self.reader.current(call, &review.selection.authority)?;
        if current != review.selection.authority {
            return Err(scope().into());
        }
        let (convergence, observed) =
            read_partition(&review.selection, &self.adaptor, call, &mut self.reader)?;
        check_predecessor(work, &convergence)?;
        review.state(&observed)?;
        let evidence = Digest::of(
            "estate.partition-save-dispatch",
            &(work.exact_effect, readback, convergence, observed),
        )
        .map_err(|_| scope())?;
        Ok(Qualification {
            exact_effect: work.exact_effect,
            target_generation: current.target_generation,
            writer_epoch: current.writer_epoch,
            evidence,
            facts,
        })
    }

    fn submit(&mut self, call: &Call, work: &Work, attempt: &Attempt) -> Result<Event, Error> {
        check_attempt(work, attempt)?;
        let review = selected(&self.approved, work)?;
        let device = self
            .adaptor
            .device(&review.selection.authority.layout.writer)?;
        let result = device.save_reviewed_partition(
            call,
            &review.selection.partition,
            &review.selection.authority.layout.members,
            || {
                let (current, _, _) = self.reader.current(call, &review.selection.authority)?;
                if current != review.selection.authority {
                    return Err(scope().into());
                }
                let (convergence, observed) =
                    read_partition(&review.selection, &self.adaptor, call, &mut self.reader)?;
                check_predecessor(work, &convergence)?;
                Ok(review.state(&observed)? == SaveState::Ready)
            },
        );
        if let Err(error) = &result
            && error.problem().delivery == Delivery::NotSent
        {
            return save_event(work, attempt, Outcome::Refused, None);
        }
        self.inspect(call, work, attempt, None)
    }

    fn inspect(
        &mut self,
        call: &Call,
        work: &Work,
        attempt: &Attempt,
        task: Option<Digest>,
    ) -> Result<Event, Error> {
        if task.is_some() {
            return Err(scope().into());
        }
        check_attempt(work, attempt)?;
        let review = selected(&self.approved, work)?;
        let (current, _, _) = self.reader.current(call, &review.selection.authority)?;
        if current != review.selection.authority {
            return Err(scope().into());
        }
        let (convergence, observed) =
            read_partition(&review.selection, &self.adaptor, call, &mut self.reader)?;
        check_predecessor(work, &convergence)?;
        match review.state(&observed)? {
            SaveState::Ready => save_event(work, attempt, Outcome::InDoubt, None),
            SaveState::Saved => {
                let receipt = Digest::of("estate.saved-partition", &(convergence, observed))
                    .map_err(|_| scope())?;
                save_event(work, attempt, Outcome::Verified, Some(receipt))
            }
        }
    }

    fn comparison(
        &mut self,
        call: &Call,
        run: Digest,
        contract: &Contract,
    ) -> Result<Option<Comparison>, Error> {
        self.reader.comparison(call, run, contract)
    }
}

fn complete_member(
    selection: &PartitionSaveSelection,
    snapshot: &PartitionSnapshot,
    member: &MemberIdentity,
    projection: Option<Digest>,
) -> bool {
    snapshot.member == *member
        && snapshot.partition == selection.partition
        && snapshot.coverage == Coverage::Complete
        && projection.is_none_or(|expected| snapshot.projection == expected)
}

fn validate_selection(selection: &PartitionSaveSelection) -> Result<(), Problem> {
    let authority = &selection.authority;
    if selection.name.is_empty()
        || selection.slot.is_empty()
        || selection.owner.is_empty()
        || authority.target_generation == 0
        || authority.writer_epoch == 0
        || selection
            .group
            .peers
            .keys()
            .ne(authority.layout.members.iter())
        || authority.physical.len() < 2
        || authority.physical.len() != authority.layout.members.len()
        || authority
            .physical
            .iter()
            .map(|member| &member.physical_id)
            .collect::<BTreeSet<_>>()
            .len()
            != authority.physical.len()
        || authority
            .physical
            .iter()
            .any(|member| member.physical_id.is_empty() || member.incarnation.is_empty())
        || authority
            .physical
            .iter()
            .map(|member| &member.name)
            .collect::<BTreeSet<_>>()
            != authority.layout.members.iter().collect()
        || selection.group.peers.get(&authority.layout.writer)
            != Some(&selection.group.expected.originator)
        || selection.partition.is_empty()
        || matches!(
            selection.partition.as_str(),
            "Common" | "all" | "all-partitions"
        )
        || !selection
            .partition
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(scope());
    }
    Ok(())
}

fn read_partition(
    selection: &PartitionSaveSelection,
    adaptor: &Adaptor,
    call: &Call,
    reader: &mut impl PartitionSaveReader,
) -> Result<(Convergence, BTreeMap<String, PartitionSnapshot>), Error> {
    adaptor
        .device(&selection.authority.layout.writer)?
        .require_native_save_partition(call, &selection.partition)?;
    let observe = || {
        selection.group.inspect(|name, group| {
            adaptor
                .device(name)?
                .config_sync_group(&call.fresh(), group)
        })
    };
    let before = observe()?;
    if !before.converged {
        return Err(scope().into());
    }
    let mut snapshots = BTreeMap::new();
    let mut projection = None;
    for member in &selection.authority.physical {
        let found = reader.partition_snapshot(&call.fresh(), member, &selection.partition)?;
        if !complete_member(selection, &found, member, projection) {
            return Err(scope().into());
        }
        projection = Some(found.projection);
        snapshots.insert(member.name.clone(), found);
    }
    if before != observe()? {
        return Err(scope().into());
    }
    Ok((before, snapshots))
}

fn selected<'a>(
    approved: &'a BTreeMap<Digest, ReviewedPartitionSave>,
    work: &Work,
) -> Result<&'a ReviewedPartitionSave, Problem> {
    approved
        .get(&work.exact_effect)
        .filter(|review| {
            let selection = &review.selection;
            work.class == UnitClass::Service
                && work.name == selection.name
                && work.authority == selection.authority.authority
                && work.target_generation == selection.authority.target_generation
                && work.writer_epoch == selection.authority.writer_epoch
                && work
                    .consumes
                    .values()
                    .filter(|outputs| outputs.contains(CONFIG_SYNC_CONVERGENCE))
                    .count()
                    == 1
        })
        .ok_or_else(scope)
}

fn consumes_convergence<'a>(edges: impl Iterator<Item = &'a Dependency>) -> bool {
    edges.filter(|edge| matches!(edge, Dependency::Consumes { output, .. } if output == CONFIG_SYNC_CONVERGENCE)).count() == 1
}

fn check_attempt(work: &Work, attempt: &Attempt) -> Result<(), Problem> {
    if work.target_generation != attempt.target_generation
        || work.writer_epoch != attempt.writer_epoch
    {
        return Err(scope());
    }
    Ok(())
}

fn save_event(
    work: &Work,
    attempt: &Attempt,
    outcome: Outcome,
    receipt: Option<Digest>,
) -> Result<Event, Error> {
    let evidence = receipt.unwrap_or(work.exact_effect);
    let outputs = receipt
        .filter(|_| work.output_names.contains(SAVED_PARTITION))
        .map_or_else(BTreeMap::new, |receipt| {
            [(SAVED_PARTITION.into(), receipt)].into()
        });
    let id = Digest::of(
        "estate.partition-save-event",
        &(attempt.id, work.exact_effect, outcome, evidence, &outputs),
    )
    .map_err(|_| scope())?;
    Ok(Event {
        id,
        attempt: attempt.id,
        scope: work.exact_effect,
        outcome,
        task: None,
        evidence,
        outputs,
    })
}

fn scope() -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.incomplete-baseline",
        "the save requires the same complete partition and converged peer revision",
    )
}

#[cfg(test)]
mod tests {
    use bigip_adaptor::baseline::ha::Revision;
    use bigip_orchestrator::estate::{Authority, AuthorityKind};

    use super::*;

    fn digest(text: &str) -> Digest {
        Digest::of("estate.partition-save.test", &text).unwrap()
    }

    fn fixture() -> ReviewedPartitionSave {
        let member = |name: &str| MemberIdentity {
            name: name.into(),
            physical_id: name.into(),
            incarnation: "1".into(),
            failure_domain: name.into(),
        };
        let selection = PartitionSaveSelection {
            name: "save".into(),
            slot: "pair".into(),
            owner: "commerce".into(),
            partition: "Shop".into(),
            group: GroupAudit {
                group: "/Common/pair".into(),
                peers: [
                    ("a".into(), "/Common/a".into()),
                    ("b".into(), "/Common/b".into()),
                ]
                .into(),
                expected: Revision {
                    originator: "/Common/a".into(),
                    id: 21,
                    device_data_id: 0,
                    timestamp: 22,
                },
            },
            authority: AuthorityStamp {
                authority: "edge".into(),
                target_generation: 1,
                writer_epoch: 2,
                layout: Authority {
                    kind: AuthorityKind::Ltm,
                    writer: "a".into(),
                    members: ["a".into(), "b".into()].into(),
                },
                physical: [member("a"), member("b")].into(),
            },
        };
        validate_selection(&selection).unwrap();
        let baseline = selection
            .authority
            .physical
            .iter()
            .map(|member| {
                let exact = digest(&member.name);
                let saved = if member.name == "a" {
                    digest("before")
                } else {
                    exact
                };
                (
                    member.name.clone(),
                    PartitionSnapshot {
                        member: member.clone(),
                        partition: "Shop".into(),
                        coverage: Coverage::Complete,
                        projection: digest("projection"),
                        running: exact,
                        saved,
                    },
                )
            })
            .collect();
        ReviewedPartitionSave::from_baseline(selection, baseline).unwrap()
    }

    #[test]
    fn save_recovery_requires_all_saved_state_to_match_the_approved_running_scope() {
        let review = fixture();
        let mut observed = review.baseline.clone();
        assert_eq!(review.state(&observed).unwrap(), SaveState::Ready);
        observed.get_mut("a").unwrap().saved = review.baseline["a"].running;
        assert_eq!(review.state(&observed).unwrap(), SaveState::Saved);
        let mut unexpected = observed.clone();
        unexpected.get_mut("b").unwrap().saved = digest("other receiver save");
        assert!(review.state(&unexpected).is_err());
        unexpected = observed.clone();
        unexpected.get_mut("a").unwrap().running = digest("unreviewed member-local change");
        assert!(review.state(&unexpected).is_err());
        observed.remove("b");
        assert!(review.state(&observed).is_err());
    }

    #[test]
    fn a_reopened_save_is_bound_to_the_original_scope_and_material() {
        let review = fixture();
        let mut stored = review.stored().unwrap();
        let reopened = ReviewedPartitionSave::reopen(
            review.selection.clone(),
            &stored,
            review.footprint.material,
        )
        .unwrap();
        assert_eq!(reopened.state(&review.baseline).unwrap(), SaveState::Ready);
        stored["members"]["a"]["running"] = json!(digest("different"));
        assert!(
            ReviewedPartitionSave::reopen(review.selection, &stored, review.footprint.material)
                .is_err()
        );
    }
}

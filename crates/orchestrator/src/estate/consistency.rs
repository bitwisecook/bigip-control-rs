// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Configuration consistency on the frozen target population.

use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    fmt,
};

use bigip_estate::{
    definitions::{Digest, Location},
    inventory::{Coverage, Time},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use super::graph::{Class, Graph, Unit};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub enum Facet {
    Running,
    Active,
    Saved,
    Publication,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub struct Subject {
    pub authority: String,
    /// Physical member incarnation or exact provider binding when there is no
    /// appliance member in this deployment unit.
    pub member: Member,
    pub generation: u64,
    pub epoch: u64,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub enum Member {
    Physical {
        identity: String,
        incarnation: String,
    },
    Provider(Digest),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub struct ObligationKey {
    pub unit: String,
    pub subject: Subject,
    pub facet: Facet,
    pub name: String,
}

/// Independently derived desired fields for either a common configuration or
/// a declared per-member value. The latter must name every required member.
#[derive(Clone, Eq, PartialEq, Serialize)]
pub enum Desired {
    Common(Value),
    PerMember(BTreeMap<String, Value>),
}

impl fmt::Debug for Desired {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Desired").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub struct Expectation {
    pub unit: String,
    pub facet: Facet,
    pub name: String,
    pub field: String,
    pub wanted: Desired,
    pub source_instance: String,
    pub max_age_seconds: u64,
    pub source: Location,
}

/// A named field in an observed unit, used by a cross-target relation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FieldRef {
    pub unit: String,
    pub member: Member,
    pub facet: Facet,
    pub expectation: String,
    pub path: String,
}

/// Two fields that must denote the same effective endpoint, reference or value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Relation {
    pub name: String,
    pub left: FieldRef,
    pub right: FieldRef,
    pub source: Location,
}

#[derive(Clone)]
struct Required {
    expected: Value,
    path: String,
    source_instance: String,
    max_age_seconds: u64,
    source: Location,
}

#[derive(Clone)]
struct Related {
    left: (ObligationKey, String),
    right: (ObligationKey, String),
    source: Location,
}

/// Immutable expectations keyed by physical member and scope. No observation
/// is consumed until the complete obligation population is frozen.
#[derive(Clone)]
pub struct Contract {
    graph: Digest,
    digest: Digest,
    required: BTreeMap<ObligationKey, Required>,
    relations: BTreeMap<String, Related>,
}

impl fmt::Debug for Contract {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Contract")
            .field("digest", &self.digest)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Error)]
pub enum ContractError {
    #[error("{at}: {reason}")]
    Unresolved {
        at: Box<Location>,
        reason: &'static str,
    },
    #[error("the consistency contract has no canonical representation")]
    Encoding,
}

/// One scoped coherent observation window. The final job settlement must
/// separately compare this cut with the latest accepted intent.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Cut {
    pub graph: Digest,
    pub accepted: Digest,
    pub fence: Digest,
    pub opened: Time,
    pub closed: Time,
}

#[derive(Clone, Eq, PartialEq, Serialize)]
pub struct Reading {
    pub key: ObligationKey,
    pub cut: Digest,
    pub source: String,
    pub evidence: String,
    pub observed: Time,
    pub current_until: Time,
    pub coverage: Coverage,
    pub value: Value,
}

impl fmt::Debug for Reading {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Reading")
            .field("key", &self.key)
            .field("source", &self.source)
            .field("evidence", &self.evidence)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Unknown {
    Cut,
    Missing,
    Conflict,
    WrongSource,
    Stale,
    Incomplete,
    MissingField,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Verdict {
    Match,
    Mismatch,
    Unknown(Unknown),
}

/// Scoped explanation. Evidence content is retained by its authorised owner,
/// with opaque references in the report.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Assessment {
    pub result: Verdict,
    pub source: Location,
    pub evidence: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Report {
    contract: Digest,
    cut: Cut,
    obligations: BTreeMap<ObligationKey, Assessment>,
    relations: BTreeMap<String, Assessment>,
    unexpected_evidence: bool,
}

impl Report {
    #[must_use]
    pub const fn cut(&self) -> &Cut {
        &self.cut
    }

    #[must_use]
    pub const fn obligations(&self) -> &BTreeMap<ObligationKey, Assessment> {
        &self.obligations
    }

    #[must_use]
    pub const fn relations(&self) -> &BTreeMap<String, Assessment> {
        &self.relations
    }

    /// Whether this report has complete configuration evidence. A matched
    /// report is also subject to the conditional settlement transaction.
    #[must_use]
    pub fn all_matched(&self) -> bool {
        !self.obligations.is_empty()
            && !self.unexpected_evidence
            && self
                .obligations
                .values()
                .chain(self.relations.values())
                .all(|assessment| assessment.result == Verdict::Match)
    }
}

impl Contract {
    /// Freeze expectation keys independently from the returned rows.
    ///
    /// # Errors
    ///
    /// Rejects missing deployment coverage, mismatched per-member targets and
    /// relations with unbound source fields.
    pub fn freeze(
        graph: &Graph,
        facets: impl IntoIterator<Item = Expectation>,
        relations: impl IntoIterator<Item = Relation>,
    ) -> Result<Self, ContractError> {
        let mut required = BTreeMap::new();
        let mut covered = BTreeSet::new();
        for facet in facets {
            let unit = graph
                .units()
                .get(&facet.unit)
                .ok_or_else(|| unresolved(&facet.source, "comparison unit is unresolved"))?;
            let subjects = subjects(unit);
            check_expectation(&facet, &subjects)?;
            for subject in subjects {
                let key = ObligationKey {
                    unit: facet.unit.clone(),
                    subject,
                    facet: facet.facet,
                    name: facet.name.clone(),
                };
                let expected = desired(&facet, &key.subject.member)?;
                if required
                    .insert(
                        key,
                        Required {
                            expected,
                            path: facet.field.clone(),
                            source_instance: facet.source_instance.clone(),
                            max_age_seconds: facet.max_age_seconds,
                            source: facet.source.clone(),
                        },
                    )
                    .is_some()
                {
                    return Err(unresolved(&facet.source, "duplicate comparison obligation"));
                }
            }
            covered.insert((facet.unit, facet.facet, facet.name));
        }
        for (name, unit) in graph.units() {
            if unit.class != Class::Prepare && unit.footprint.required_facets.is_empty() {
                return Err(unresolved(
                    &unit.source,
                    "deployment unit lacks mandatory comparison facets",
                ));
            }
            if unit
                .footprint
                .required_facets
                .iter()
                .any(|(facet, field)| !covered.contains(&(name.clone(), *facet, field.clone())))
            {
                return Err(unresolved(
                    &unit.source,
                    "required pack comparison facet is missing",
                ));
            }
        }
        let relationships = bind_relations(&required, relations)?;
        let mandatory: Vec<_> = required
            .iter()
            .map(|(key, item)| {
                (
                    key,
                    &item.expected,
                    &item.path,
                    &item.source_instance,
                    item.max_age_seconds,
                )
            })
            .collect();
        let related: Vec<_> = relationships
            .iter()
            .map(|(name, relation)| (name, &relation.left, &relation.right))
            .collect();
        let digest = Digest::of(
            "estate.consistency-contract",
            &(graph.digest(), mandatory, related),
        )
        .map_err(|_| ContractError::Encoding)?;
        Ok(Self {
            graph: graph.digest(),
            digest,
            required,
            relations: relationships,
        })
    }

    /// The independently frozen comparison rules admitted with this graph.
    #[must_use]
    pub const fn digest(&self) -> Digest {
        self.digest
    }

    /// The graph this comparison contract qualifies.
    #[must_use]
    pub const fn graph(&self) -> Digest {
        self.graph
    }

    /// The exact subjects and facets an authorised reader has to prove.
    pub fn obligations(&self) -> impl Iterator<Item = &ObligationKey> {
        self.required.keys()
    }

    /// Compare all mandatory subjects and relationships over the same cut.
    #[must_use]
    pub fn compare(&self, cut: Cut, now: Time, readings: &[Reading]) -> Report {
        let mut indexed = BTreeMap::new();
        let mut unexpected_evidence = false;
        for reading in readings {
            if !self.required.contains_key(&reading.key) {
                unexpected_evidence = true;
                continue;
            }
            match indexed.entry(&reading.key) {
                Entry::Vacant(slot) => {
                    slot.insert(Indexed::Reading(reading));
                }
                Entry::Occupied(slot) if slot.get() == &Indexed::Reading(reading) => {}
                Entry::Occupied(mut slot) => {
                    slot.insert(Indexed::Conflict);
                }
            }
        }
        let cut_valid = cut.graph == self.graph && cut.opened <= cut.closed && cut.closed <= now;
        let mut checked = BTreeMap::new();
        let obligations = self
            .required
            .iter()
            .map(|(key, required)| {
                let accepted = if cut_valid {
                    check_reading(required, indexed.get(key).copied(), &cut, now)
                } else {
                    Err(Unknown::Cut)
                };
                let (result, evidence) = match accepted {
                    Ok(reading) => {
                        let result = match reading.value.pointer(&required.path) {
                            Some(value) if value == &required.expected => Verdict::Match,
                            Some(_) => Verdict::Mismatch,
                            None => Verdict::Unknown(Unknown::MissingField),
                        };
                        checked.insert(key, reading);
                        (result, Some(reading.evidence.clone()))
                    }
                    Err(reason) => (Verdict::Unknown(reason), None),
                };
                (
                    key.clone(),
                    Assessment {
                        result,
                        source: required.source.clone(),
                        evidence,
                    },
                )
            })
            .collect();

        let relations = self
            .relations
            .iter()
            .map(|(name, related)| {
                let value = |(key, path): &(ObligationKey, String)| {
                    checked
                        .get(key)
                        .and_then(|reading| reading.value.pointer(path))
                };
                let result = match (value(&related.left), value(&related.right)) {
                    (Some(left), Some(right)) if left == right => Verdict::Match,
                    (Some(_), Some(_)) => Verdict::Mismatch,
                    _ => Verdict::Unknown(Unknown::MissingField),
                };
                (
                    name.clone(),
                    Assessment {
                        result,
                        source: related.source.clone(),
                        evidence: None,
                    },
                )
            })
            .collect();
        Report {
            contract: self.digest,
            cut,
            obligations,
            relations,
            unexpected_evidence,
        }
    }
}

fn subjects(unit: &Unit) -> BTreeSet<Subject> {
    let member = |member| Subject {
        authority: unit.key.authority.clone(),
        member,
        generation: unit.key.generation,
        epoch: unit.key.writer_epoch,
    };
    if let Some(target) = &unit.authority {
        return target
            .physical
            .iter()
            .map(|target| {
                member(Member::Physical {
                    identity: target.physical_id.clone(),
                    incarnation: target.incarnation.clone(),
                })
            })
            .collect();
    }
    unit.binding
        .map(|binding| member(Member::Provider(binding)))
        .into_iter()
        .collect()
}

fn check_expectation(
    facet: &Expectation,
    subjects: &BTreeSet<Subject>,
) -> Result<(), ContractError> {
    if subjects.is_empty()
        || facet.name.is_empty()
        || facet.source_instance.is_empty()
        || facet.max_age_seconds == 0
        || (!facet.field.is_empty() && !facet.field.starts_with('/'))
    {
        return Err(unresolved(
            &facet.source,
            "comparison obligation is incomplete",
        ));
    }
    if let Desired::PerMember(values) = &facet.wanted {
        let names: BTreeSet<_> = subjects
            .iter()
            .filter_map(|subject| match &subject.member {
                Member::Physical { identity, .. } => Some(identity),
                Member::Provider(_) => None,
            })
            .collect();
        if names.len() != subjects.len() || !names.into_iter().eq(values.keys()) {
            return Err(unresolved(
                &facet.source,
                "member-specific expectation does not cover the exact population",
            ));
        }
    }
    Ok(())
}

fn desired(facet: &Expectation, member: &Member) -> Result<Value, ContractError> {
    match (&facet.wanted, member) {
        (Desired::Common(value), _) => Ok(value.clone()),
        (Desired::PerMember(values), Member::Physical { identity, .. }) => values
            .get(identity)
            .cloned()
            .ok_or_else(|| unresolved(&facet.source, "member has no expected value")),
        (Desired::PerMember(_), Member::Provider(_)) => Err(unresolved(
            &facet.source,
            "provider has no physical-member expectations",
        )),
    }
}

fn bind_relations(
    required: &BTreeMap<ObligationKey, Required>,
    relations: impl IntoIterator<Item = Relation>,
) -> Result<BTreeMap<String, Related>, ContractError> {
    let mut relationships = BTreeMap::new();
    for relation in relations {
        let left = bind_reference(required, relation.left, &relation.source)?;
        let right = bind_reference(required, relation.right, &relation.source)?;
        if relation.name.is_empty()
            || relationships
                .insert(
                    relation.name,
                    Related {
                        left,
                        right,
                        source: relation.source.clone(),
                    },
                )
                .is_some()
        {
            return Err(unresolved(
                &relation.source,
                "invalid or duplicate comparison relation",
            ));
        }
    }
    Ok(relationships)
}

fn bind_reference(
    required: &BTreeMap<ObligationKey, Required>,
    reference: FieldRef,
    source: &Location,
) -> Result<(ObligationKey, String), ContractError> {
    let matching = required.keys().find(|key| {
        key.unit == reference.unit
            && key.subject.member == reference.member
            && key.facet == reference.facet
            && key.name == reference.expectation
    });
    let key = matching.ok_or_else(|| {
        unresolved(
            source,
            "relationship references an unknown comparison field",
        )
    })?;
    Ok((key.clone(), reference.path))
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Indexed<'a> {
    Reading(&'a Reading),
    Conflict,
}

fn check_reading<'a>(
    required: &Required,
    candidate: Option<Indexed<'a>>,
    cut: &Cut,
    now: Time,
) -> Result<&'a Reading, Unknown> {
    let Indexed::Reading(reading) = candidate.ok_or(Unknown::Missing)? else {
        return Err(Unknown::Conflict);
    };
    if reading.cut != cut.fence {
        return Err(Unknown::Cut);
    }
    if reading.source != required.source_instance || reading.evidence.is_empty() {
        return Err(Unknown::WrongSource);
    }
    if !(cut.opened..=cut.closed).contains(&reading.observed)
        || now >= reading.current_until
        || now.0.saturating_sub(reading.observed.0) > required.max_age_seconds
    {
        return Err(Unknown::Stale);
    }
    if reading.coverage != Coverage::Complete {
        return Err(Unknown::Incomplete);
    }
    Ok(reading)
}

fn unresolved(at: &Location, reason: &'static str) -> ContractError {
    ContractError::Unresolved {
        at: Box::new(at.clone()),
        reason,
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One dependency graph for preview and bounded deployment decisions.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use bigip_estate::{
    contracts::ValueType,
    definitions::{Digest, Location},
    placement::qualification::{AuthorityStamp, Qualified},
};
use bigip_object::ObjectId;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::consistency::Facet;

/// Unit type determines the reference serial tie-break among ready units.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Class {
    Prepare,
    Shared,
    Private,
    /// One writer's staged configuration, before group convergence.
    Stage,
    /// The separate effect that converges a staged revision.
    Converge,
    Service,
    Ingress,
    Publication,
}

impl Class {
    pub(super) fn needs_shared(self) -> bool {
        matches!(
            self,
            Self::Private
                | Self::Stage
                | Self::Converge
                | Self::Service
                | Self::Ingress
                | Self::Publication
        )
    }
}

/// Stable, exact identity of one unit in a frozen graph.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct UnitKey {
    pub assignment: Digest,
    pub incarnation: String,
    pub owner: String,
    pub authority: String,
    pub generation: u64,
    pub writer_epoch: u64,
    pub component: String,
    pub purpose: String,
    pub dimensions: BTreeMap<String, String>,
    pub representation: String,
}

/// One typed output of a successful deployment or preparation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Output {
    pub kind: ValueType,
    pub required: bool,
}

/// A named dependency with a typed interpretation.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Dependency {
    RequiresSuccess {
        producer: String,
    },
    Consumes {
        producer: String,
        output: String,
        field: String,
    },
    RequiresFact {
        fact: String,
    },
}

impl Dependency {
    fn producer(&self) -> Option<&str> {
        match self {
            Self::RequiresSuccess { producer } | Self::Consumes { producer, .. } => Some(producer),
            Self::RequiresFact { .. } => None,
        }
    }
}

/// A selected target. Native targets use the qualified placement. External
/// targets name the authorised provider binding and its current scope.
#[derive(Clone, Debug)]
pub enum Target {
    Device {
        slot: String,
    },
    Provider {
        authority: String,
        generation: u64,
        epoch: u64,
        binding: Digest,
    },
}

/// Portable declaration bound to a selected authority slot when needed.
#[derive(Clone, Debug)]
pub struct Declaration {
    pub name: String,
    pub owner: String,
    pub component: String,
    pub purpose: String,
    pub dimensions: BTreeMap<String, String>,
    pub target: Target,
    pub class: Class,
    pub outputs: BTreeMap<String, Output>,
    pub inputs: BTreeMap<String, ValueType>,
    pub dependencies: Vec<(Dependency, Location)>,
    pub source: Location,
}

/// A selected traffic relationship. Traffic runs from consumer to producer;
/// configuration waits for the producer in the opposite direction.
#[derive(Clone, Debug)]
pub struct Relationship {
    pub consumer: String,
    pub producer: String,
    pub purpose: String,
    pub source: Location,
}

/// A deployment cohort derived from a complete, scoped relationship result.
#[derive(Clone, Debug)]
pub struct Join {
    pub consumer: String,
    pub members: BTreeSet<String>,
    pub relationship: Digest,
    pub complete: bool,
    /// Proof for the allowed, resolved empty set. Unknown cannot become empty.
    pub allowed_empty: Option<Digest>,
    pub source: Location,
}

/// Known read-only facts, native objects that they prove, and the scoped
/// expectation identity. A fact is independent from a successful deployment.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Fact {
    pub predicate: Digest,
    pub object: Option<ObjectId>,
}

/// Material footprint returned by the registered renderer, including indirect
/// native writes and the conflict domains of their save and activation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Footprint {
    pub representation: String,
    /// Effective desired material. Two requests that touch the same native
    /// resources with different settings need different graph identities.
    pub material: Digest,
    pub changes: BTreeSet<ObjectId>,
    pub references: BTreeSet<ObjectId>,
    /// A declaration engine owns each whole tenant, including generated
    /// resources missing from any earlier entity list.
    pub tenants: BTreeSet<String>,
    pub conflicts: BTreeSet<String>,
    pub required_facets: BTreeSet<(Facet, String)>,
}

/// Pure renderer backed by independently qualified native capabilities.
pub trait Pack {
    fn pin(&self) -> &str;

    /// Describe the complete effect of the selected unit.
    ///
    /// # Errors
    ///
    /// Returns a precise capability gap for unsupported effect mechanisms.
    fn footprint(
        &self,
        unit: &Declaration,
        authority: Option<&AuthorityStamp>,
    ) -> Result<Footprint, Unsupported>;
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("{capability} is unavailable")]
pub struct Unsupported {
    pub capability: String,
}

/// Inputs from the compiler and selected relationships, before native lowering.
#[derive(Clone, Debug)]
pub struct Program {
    pub assignment: Digest,
    pub incarnation: String,
    pub declarations: Vec<Declaration>,
    pub relationships: Vec<Relationship>,
    pub joins: Vec<Join>,
    pub facts: BTreeMap<String, Fact>,
    /// Confirmed by the import expansion pass over this assignment's reachable
    /// definitions. Shared-class declarations identify each required producer.
    pub shared_closure_resolved: bool,
    pub source: Location,
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub key: UnitKey,
    pub class: Class,
    pub outputs: BTreeMap<String, Output>,
    pub inputs: BTreeMap<String, ValueType>,
    pub dependencies: BTreeMap<Dependency, Location>,
    pub footprint: Footprint,
    pub binding: Option<Digest>,
    pub authority: Option<AuthorityStamp>,
    pub source: Location,
}

impl Unit {
    pub(super) fn same_rendered_effect(&self, next: &Self) -> bool {
        self.key == next.key
            && self.class == next.class
            && self.inputs == next.inputs
            && self.outputs == next.outputs
            && self.dependencies.keys().eq(next.dependencies.keys())
            && self.footprint == next.footprint
            && self.binding == next.binding
            && self.authority == next.authority
    }
}

/// A deterministic, read-only view over the material program. Construction
/// rejects unknown requirements rather than issuing execution actions.
#[derive(Clone, Debug)]
pub struct Graph {
    units: BTreeMap<String, Unit>,
    order: Vec<String>,
    facts: BTreeMap<String, Fact>,
    digest: Digest,
}

#[derive(Debug, Error)]
pub enum GraphError {
    #[error("{at}: {reason}")]
    Unresolved {
        at: Box<Location>,
        reason: &'static str,
    },
    #[error("{at}: {gap}")]
    Pack { at: Box<Location>, gap: Unsupported },
    #[error("deployment cycle {path:?}")]
    Cycle { path: Vec<(String, Location)> },
    #[error("material graph has no canonical representation")]
    Encoding,
}

impl Graph {
    /// Bind checked placement, actual traffic relationships, required shared
    /// deployments and lowered native dependencies into one graph.
    ///
    /// # Errors
    ///
    /// Rejects missing renderer support, unresolved required relationships,
    /// ambiguous native ownership, invalid edges and cycles.
    pub fn compile(
        program: &Program,
        placement: &Qualified,
        pack: Option<&dyn Pack>,
    ) -> Result<Self, GraphError> {
        if program.assignment != placement.proposal().assignment || program.incarnation.is_empty() {
            return Err(unresolved(
                &program.source,
                "placement is for another assignment",
            ));
        }
        if !program.shared_closure_resolved {
            return Err(unresolved(
                &program.source,
                "required shared closure is unresolved",
            ));
        }
        let pack = pack
            .filter(|pack| !pack.pin().is_empty())
            .ok_or_else(|| unresolved(&program.source, "device pack is not registered"))?;
        let mut units = BTreeMap::new();
        let mut unit_keys = BTreeSet::new();
        for declaration in &program.declarations {
            let unit = lower(declaration, program, placement, pack)?;
            if !unit_keys.insert(unit.key.clone())
                || units.insert(declaration.name.clone(), unit).is_some()
            {
                return Err(unresolved(&declaration.source, "duplicate deployment key"));
            }
        }
        if units.is_empty() {
            return Err(unresolved(
                &program.source,
                "no deployment units were declared",
            ));
        }
        super::engine::check_overlaps(&units)?;
        add_declared_dependencies(program, placement, &mut units)?;
        let convergences = staged_convergences(&units)?;
        add_footprint_dependencies(program, &mut units, &convergences)?;
        validate_dependencies(program, &units, &convergences)?;
        let order = order(&units)?;
        let joins: BTreeSet<_> = program
            .joins
            .iter()
            .map(|join| {
                (
                    &join.consumer,
                    &join.members,
                    join.relationship,
                    join.allowed_empty,
                )
            })
            .collect();
        let material: Vec<_> = units
            .iter()
            .map(|(name, unit)| {
                (
                    name,
                    &unit.key,
                    unit.class,
                    &unit.outputs,
                    &unit.inputs,
                    unit.binding,
                    unit.dependencies.keys().collect::<Vec<_>>(),
                    &unit.footprint,
                )
            })
            .collect();
        let digest = Digest::of(
            "estate.dependency-graph",
            &(
                pack.pin(),
                placement.digest(),
                joins,
                material,
                &program.facts,
            ),
        )
        .map_err(|_| GraphError::Encoding)?;
        Ok(Self {
            units,
            order,
            facts: program.facts.clone(),
            digest,
        })
    }

    #[must_use]
    pub const fn units(&self) -> &BTreeMap<String, Unit> {
        &self.units
    }

    #[must_use]
    pub fn order(&self) -> &[String] {
        &self.order
    }

    #[must_use]
    pub const fn facts(&self) -> &BTreeMap<String, Fact> {
        &self.facts
    }

    /// Identify the exact operation effect for a named unit of this graph.
    ///
    /// # Errors
    /// The graph's selected unit cannot be represented canonically.
    pub fn effect(&self, name: &str) -> Result<Option<Digest>, GraphError> {
        self.units
            .get(name)
            .map(|unit| {
                Digest::of(
                    "estate.operation-effect",
                    &(self.digest, name, &unit.footprint),
                )
            })
            .transpose()
            .map_err(|_| GraphError::Encoding)
    }

    #[must_use]
    pub const fn digest(&self) -> Digest {
        self.digest
    }
}

fn lower(
    declaration: &Declaration,
    program: &Program,
    placement: &Qualified,
    pack: &dyn Pack,
) -> Result<Unit, GraphError> {
    let (authority, name, generation, writer_epoch, binding) = match &declaration.target {
        Target::Device { slot } => {
            let stamp = placement.proposal().selected.get(slot).ok_or_else(|| {
                unresolved(&declaration.source, "unit placement slot is unresolved")
            })?;
            (
                Some(stamp),
                stamp.authority.clone(),
                stamp.target_generation,
                stamp.writer_epoch,
                None,
            )
        }
        Target::Provider {
            authority,
            generation,
            epoch,
            binding,
        } => {
            if authority.is_empty() || *generation == 0 || *epoch == 0 {
                return Err(unresolved(
                    &declaration.source,
                    "provider scope is unresolved",
                ));
            }
            if !matches!(declaration.class, Class::Publication | Class::Prepare) {
                return Err(unresolved(
                    &declaration.source,
                    "device unit is missing its selected authority",
                ));
            }
            (None, authority.clone(), *generation, *epoch, Some(*binding))
        }
    };
    if declaration.owner.is_empty()
        || declaration.component.is_empty()
        || declaration.purpose.is_empty()
        || declaration.name.is_empty()
    {
        return Err(unresolved(
            &declaration.source,
            "deployment key is incomplete",
        ));
    }
    let footprint = pack
        .footprint(declaration, authority)
        .map_err(|gap| GraphError::Pack {
            at: Box::new(declaration.source.clone()),
            gap,
        })?;
    if footprint.representation.is_empty()
        || (!footprint.changes.is_empty() && footprint.conflicts.is_empty())
    {
        return Err(unresolved(
            &declaration.source,
            "pack omitted the representation or conflict scope",
        ));
    }
    if footprint
        .changes
        .iter()
        .any(|object| authority.is_none_or(|stamp| stamp.authority != object.authority))
    {
        return Err(unresolved(
            &declaration.source,
            "native write is outside the selected authority",
        ));
    }
    Ok(Unit {
        key: UnitKey {
            assignment: program.assignment,
            incarnation: program.incarnation.clone(),
            owner: declaration.owner.clone(),
            authority: name,
            generation,
            writer_epoch,
            component: declaration.component.clone(),
            purpose: declaration.purpose.clone(),
            dimensions: declaration.dimensions.clone(),
            representation: footprint.representation.clone(),
        },
        class: declaration.class,
        outputs: declaration.outputs.clone(),
        inputs: declaration.inputs.clone(),
        binding,
        authority: authority.cloned(),
        dependencies: declaration.dependencies.iter().cloned().collect(),
        footprint,
        source: declaration.source.clone(),
    })
}

fn add_declared_dependencies(
    program: &Program,
    placement: &Qualified,
    units: &mut BTreeMap<String, Unit>,
) -> Result<(), GraphError> {
    for relationship in &program.relationships {
        let target = |name| units.get(name).and_then(|unit| unit.authority.as_ref());
        let authorities = target(&relationship.consumer).zip(target(&relationship.producer));
        let found = authorities.is_some_and(|(consumer, producer)| {
            placement.paths().iter().any(|path| {
                path.from == consumer.authority
                    && path.to == producer.authority
                    && path.purpose == relationship.purpose
            })
        });
        if !found {
            return Err(unresolved(
                &relationship.source,
                "deployment relationship is unresolved",
            ));
        }
        add(
            units,
            &relationship.consumer,
            success(&relationship.producer),
            &relationship.source,
        )?;
    }
    for join in &program.joins {
        if !join.complete
            || !units.contains_key(&join.consumer)
            || (join.members.is_empty() && join.allowed_empty.is_none())
        {
            return Err(unresolved(
                &join.source,
                "required deployment join is unresolved",
            ));
        }
        for member in &join.members {
            add(units, &join.consumer, success(member), &join.source)?;
        }
    }
    let shared: Vec<_> = units
        .iter()
        .filter(|(_, unit)| unit.class == Class::Shared)
        .map(|(name, unit)| (success(name), unit.source.clone()))
        .collect();
    for unit in units.values_mut().filter(|unit| unit.class.needs_shared()) {
        for (prerequisite, source) in &shared {
            unit.dependencies
                .entry(prerequisite.clone())
                .or_insert_with(|| source.clone());
        }
    }
    Ok(())
}

fn add_footprint_dependencies(
    program: &Program,
    units: &mut BTreeMap<String, Unit>,
    convergences: &BTreeMap<String, String>,
) -> Result<(), GraphError> {
    let stages: BTreeMap<_, _> = convergences
        .iter()
        .map(|(stage, sync)| (sync.as_str(), stage.as_str()))
        .collect();
    let producers = native_producers(units, &stages)?;
    let mut facts = BTreeMap::new();
    for (name, fact) in &program.facts {
        if let Some(object) = &fact.object
            && facts.insert(object, name).is_some()
        {
            return Err(unresolved(
                &program.source,
                "native dependency has ambiguous fact sources",
            ));
        }
    }
    let mut dependencies = Vec::new();
    for (name, unit) in units.iter() {
        for reference in &unit.footprint.references {
            if unit.footprint.changes.contains(reference) {
                continue;
            }
            let paired_stage = stages
                .get(name.as_str())
                .copied()
                .filter(|stage| units[*stage].footprint.changes.contains(reference));
            let producer = paired_stage.or_else(|| producers.get(reference).map(String::as_str));
            let dependency = match producer {
                Some(writer) if writer == name => continue,
                Some(writer) => {
                    let producer = match convergences.get(writer) {
                        Some(convergence) if convergence != name => convergence.as_str(),
                        _ => writer,
                    };
                    success(producer)
                }
                None => {
                    let Some(fact) = facts.get(reference) else {
                        return Err(unresolved(
                            &unit.source,
                            "native reference lacks a producer or scoped fact",
                        ));
                    };
                    Dependency::RequiresFact {
                        fact: (*fact).clone(),
                    }
                }
            };
            dependencies.push((name.clone(), dependency));
        }
    }
    for (name, dependency) in dependencies {
        let unit = units
            .get_mut(&name)
            .expect("the unit supplied the dependency");
        unit.dependencies
            .entry(dependency)
            .or_insert_with(|| unit.source.clone());
    }
    Ok(())
}

/// Revisions of the same native object or group must form a single chain of
/// staged writers. Each later writer consumes a required output from its
/// predecessor's convergence. A dependency on completion alone cannot order
/// two candidates that were independently reviewed against the same revision.
fn native_producers(
    units: &BTreeMap<String, Unit>,
    stages: &BTreeMap<&str, &str>,
) -> Result<BTreeMap<ObjectId, String>, GraphError> {
    let mut owners: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (name, unit) in units {
        for object in &unit.footprint.changes {
            owners.entry(object).or_default().push(name.as_str());
        }
    }
    owners
        .into_iter()
        .map(|(object, writers)| {
            let producer = match writers.as_slice() {
                [writer] => *writer,
                _ => terminal_writer(&writers, units, stages).ok_or_else(|| {
                    unresolved(
                        &units[writers[0]].source,
                        "multiple units write the same native object",
                    )
                })?,
            };
            Ok((object.clone(), producer.to_owned()))
        })
        .collect()
}

fn terminal_writer<'a>(
    writers: &[&'a str],
    units: &BTreeMap<String, Unit>,
    stages: &BTreeMap<&str, &'a str>,
) -> Option<&'a str> {
    let mut sequence = BTreeMap::new();
    for writer in writers {
        let stage = match units[*writer].class {
            Class::Stage => *writer,
            Class::Converge => *stages.get(writer)?,
            _ => return None,
        };
        if sequence.insert(stage, *writer).is_some() {
            return None;
        }
    }

    let mut predecessors = BTreeSet::new();
    let mut first = None;
    for stage in sequence.keys().copied() {
        let step = &units[stage];
        let mut previous = step.dependencies.keys().filter_map(|edge| {
            let Dependency::Consumes {
                producer, output, ..
            } = edge
            else {
                return None;
            };
            let previous = *stages.get(producer.as_str())?;
            (sequence.contains_key(previous)
                && units[producer]
                    .outputs
                    .get(output)
                    .is_some_and(|field| field.required)
                && step.key.owner == units[previous].key.owner
                && step.authority == units[previous].authority)
                .then_some(previous)
        });
        match previous.next() {
            None if first.replace(stage).is_none() => {}
            Some(prior)
                if prior != stage && previous.next().is_none() && predecessors.insert(prior) => {}
            _ => return None,
        }
    }
    let terminal = sequence
        .iter()
        .find(|(stage, _)| !predecessors.contains(*stage))?;
    (predecessors.len() + 1 == sequence.len()).then_some(*terminal.1)
}

fn staged_convergences(
    units: &BTreeMap<String, Unit>,
) -> Result<BTreeMap<String, String>, GraphError> {
    let mut convergences = BTreeMap::new();
    for (name, unit) in units
        .iter()
        .filter(|(_, unit)| unit.class == Class::Converge)
    {
        let mut stages = unit.dependencies.keys().filter_map(|edge| {
            let Dependency::Consumes {
                producer, output, ..
            } = edge
            else {
                return None;
            };
            let stage = units.get(producer)?;
            (stage.class == Class::Stage
                && stage
                    .outputs
                    .get(output)
                    .is_some_and(|field| field.required))
            .then_some((producer, stage))
        });
        let (producer, stage) = stages
            .next()
            .ok_or_else(|| unresolved(&unit.source, "convergence requires the staged revision"))?;
        if stages.next().is_some()
            || stage.key.owner != unit.key.owner
            || stage.authority.is_none()
            || stage.authority != unit.authority
            || convergences
                .insert(producer.clone(), name.clone())
                .is_some()
        {
            return Err(unresolved(
                &unit.source,
                "convergence does not match one staged writer and owner",
            ));
        }
    }
    Ok(convergences)
}

fn validate_dependencies(
    program: &Program,
    units: &BTreeMap<String, Unit>,
    convergences: &BTreeMap<String, String>,
) -> Result<(), GraphError> {
    for (name, unit) in units {
        if unit.class == Class::Stage && !unit.outputs.values().any(|output| output.required) {
            return Err(unresolved(
                &unit.source,
                "staged configuration must provide its exact revision",
            ));
        }
        let mut bound_fields = BTreeSet::new();
        for (edge, source) in &unit.dependencies {
            if edge.producer().is_some_and(|producer| {
                units
                    .get(producer)
                    .is_some_and(|stage| stage.class == Class::Stage)
                    && convergences.get(producer) != Some(name)
            }) {
                return Err(unresolved(
                    source,
                    "staged configuration requires convergence before it can be used",
                ));
            }
            match edge {
                Dependency::RequiresSuccess { producer } => {
                    if !units.contains_key(producer) {
                        return Err(unresolved(source, "deployment dependency has no producer"));
                    }
                }
                Dependency::Consumes {
                    producer,
                    output,
                    field,
                } => {
                    let offered = units
                        .get(producer)
                        .and_then(|unit| unit.outputs.get(output))
                        .map(|spec| &spec.kind);
                    if offered.is_none() || offered != unit.inputs.get(field) {
                        return Err(unresolved(
                            source,
                            "material dependency has no compatible producer output",
                        ));
                    }
                    if !bound_fields.insert(field) {
                        return Err(unresolved(source, "material input has multiple producers"));
                    }
                }
                Dependency::RequiresFact { fact } => {
                    if !program.facts.contains_key(fact) {
                        return Err(unresolved(
                            source,
                            "fact dependency lacks a scoped expectation",
                        ));
                    }
                }
            }
        }
        if bound_fields.len() != unit.inputs.len() {
            return Err(unresolved(
                &unit.source,
                "material input has no declared producer",
            ));
        }
    }
    Ok(())
}

fn success(producer: &str) -> Dependency {
    Dependency::RequiresSuccess {
        producer: producer.into(),
    }
}

fn add(
    units: &mut BTreeMap<String, Unit>,
    to: &str,
    dependency: Dependency,
    source: &Location,
) -> Result<(), GraphError> {
    units
        .get_mut(to)
        .ok_or_else(|| unresolved(source, "deployment dependency has no consumer"))?
        .dependencies
        .entry(dependency)
        .or_insert_with(|| source.clone());
    Ok(())
}

fn order(units: &BTreeMap<String, Unit>) -> Result<Vec<String>, GraphError> {
    let mut pending = BTreeMap::new();
    let mut reverse = BTreeMap::<_, BTreeSet<_>>::new();
    let mut ready = BTreeSet::new();
    for (name, unit) in units {
        let producers: BTreeSet<_> = unit
            .dependencies
            .keys()
            .filter_map(Dependency::producer)
            .collect();
        if producers.is_empty() {
            ready.insert((unit.class, name));
        }
        for producer in &producers {
            reverse.entry(*producer).or_default().insert(name);
        }
        pending.insert(name, producers);
    }
    let mut ordered = Vec::with_capacity(units.len());
    while let Some((_, name)) = ready.pop_first() {
        ordered.push(name.clone());
        pending.remove(name);
        for consumer in reverse.get(name.as_str()).into_iter().flatten() {
            if let Some(producers) = pending.get_mut(consumer) {
                producers.remove(name.as_str());
                if producers.is_empty() {
                    ready.insert((units[*consumer].class, *consumer));
                }
            }
        }
    }
    if let Some((&name, _)) = pending.first_key_value() {
        let mut seen = BTreeMap::new();
        let mut trace: Vec<(String, Location)> = Vec::new();
        let mut current = name;
        loop {
            if let Some(start) = seen.insert(current.as_str(), trace.len()) {
                trace.drain(..start);
                if let Some((_, location)) = trace.first() {
                    trace.push((current.clone(), location.clone()));
                }
                return Err(GraphError::Cycle { path: trace });
            }
            let unit = &units[current];
            let edge = unit
                .dependencies
                .iter()
                .find_map(|(dep, source)| {
                    let (producer, _) = pending.get_key_value(&dep.producer()?.to_owned())?;
                    Some((*producer, source))
                })
                .ok_or_else(|| {
                    unresolved(&unit.source, "cannot order the remaining dependency graph")
                })?;
            trace.push((current.clone(), edge.1.clone()));
            current = edge.0;
        }
    }
    Ok(ordered)
}

fn unresolved(at: &Location, reason: &'static str) -> GraphError {
    GraphError::Unresolved {
        at: Box::new(at.clone()),
        reason,
    }
}

impl fmt::Display for UnitKey {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "{}@{}/{}",
            self.authority, self.generation, self.component
        )
    }
}

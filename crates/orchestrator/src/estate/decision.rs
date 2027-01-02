// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One bounded decision over a committed estate run.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use bigip_estate::definitions::Digest;

use super::{
    consistency::Contract,
    graph::{Class, Dependency, Graph},
    history::{Admission, Attempt, HistoryError, Progress, RunView, Work, WorkRecord},
};

/// A dependency that is missing, failed or carries new material.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Blocker {
    Producer(Digest),
    ProducerFailed(Digest),
    MissingFact(Digest),
    SharedProtection,
    MissingOutput { operation: Digest, name: String },
    ChangedOutput { operation: Digest, name: String },
    StagedRevision(Digest),
    ConflictingEvidence(Digest),
}

/// At most one proposed action. Accepting a proposal is a separate conditional
/// transition in the history. Inspect cannot submit or retry an effect.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    Inspect {
        attempt: Attempt,
        task: Option<Digest>,
    },
    Release {
        operation: Digest,
    },
    Claim {
        operation: Digest,
    },
    Qualify {
        operation: Digest,
        worker: String,
        epoch: u64,
    },
    Settle,
}

/// The exact reason the invocation stopped.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum State {
    Proposed,
    NeedsAdmission,
    NeedsApproval,
    NeedsDependency(Blocker),
    NeedsInputs(Blocker),
    NeedsSuccessor(Blocker),
    WaitingForDispatch,
    WaitingForEvidence(Attempt),
    Failed(Digest),
    Blocked(Blocker),
    Paused,
    Budget,
    Superseded,
    Succeeded { accepted: u64, report: Digest },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Decision {
    pub version: u64,
    pub candidate: Option<Digest>,
    pub eligible: Vec<Digest>,
    pub action: Option<Action>,
    pub state: State,
}

/// The caller may pause dispatch or request one recovery inspection. Time and
/// budgets are provided explicitly and are independent of device service probes.
#[derive(Clone, Debug)]
pub struct Limits {
    pub now: u64,
    pub deadline: u64,
    pub transitions_left: usize,
    pub pause_dispatch: bool,
    pub allow_inspection: bool,
    pub worker: Option<String>,
    pub facts: BTreeSet<Digest>,
}

/// Select the next observable transition from a single checkpoint. Neither
/// this function nor the returned action can send a provider or device request.
#[must_use]
pub fn decide(run: &RunView, limits: &Limits) -> Decision {
    let choice = |state, action, eligible| Decision {
        version: run.version,
        candidate: run.candidate,
        state,
        action,
        eligible,
    };
    if let Some(settlement) = &run.settlement {
        return choice(
            State::Succeeded {
                accepted: run.accepted,
                report: settlement.report,
            },
            None,
            Vec::new(),
        );
    }
    if limits.transitions_left == 0 || limits.now >= limits.deadline {
        return choice(State::Budget, None, Vec::new());
    }
    let ordered = ordered(run);
    if let Some((attempt, task)) = ordered.iter().find_map(|(_, item)| match &item.progress {
        Progress::Outstanding { attempt, task, .. } => Some((attempt, *task)),
        _ => None,
    }) {
        return if limits.allow_inspection {
            choice(
                State::Proposed,
                Some(Action::Inspect {
                    attempt: attempt.clone(),
                    task,
                }),
                Vec::new(),
            )
        } else {
            choice(State::WaitingForEvidence(attempt.clone()), None, Vec::new())
        };
    }
    for (operation, item) in &ordered {
        match &item.progress {
            Progress::Failed { .. } => return choice(State::Failed(**operation), None, Vec::new()),
            Progress::Quarantined { .. } => {
                return choice(
                    State::Blocked(Blocker::ConflictingEvidence(**operation)),
                    None,
                    Vec::new(),
                );
            }
            Progress::Admitted
            | Progress::Released
            | Progress::Claimed { .. }
            | Progress::Outstanding { .. }
            | Progress::Succeeded { .. } => {}
        }
    }
    if !run.current_head {
        return choice(State::Superseded, None, Vec::new());
    }
    if run.candidate.is_none() || run.graph.is_none() {
        return choice(State::NeedsAdmission, None, Vec::new());
    }
    if run
        .approved_until
        .is_none_or(|expires| limits.now >= expires)
    {
        return choice(State::NeedsApproval, None, Vec::new());
    }

    select_ready(run, limits, ordered)
}

fn select_ready(run: &RunView, limits: &Limits, ordered: Vec<(&Digest, &WorkRecord)>) -> Decision {
    let choice = |state, action, eligible| Decision {
        version: run.version,
        candidate: run.candidate,
        state,
        action,
        eligible,
    };
    let mut eligible = Vec::new();
    let mut action = None;
    let mut first_issue = None;
    let mut all_complete = !ordered.is_empty();
    for (operation, item) in ordered {
        if let Progress::Succeeded { outputs, .. } = &item.progress {
            if let Some(name) = item
                .work
                .required_outputs
                .iter()
                .find(|field| !outputs.contains_key(*field))
            {
                first_issue.get_or_insert_with(|| Blocker::MissingOutput {
                    operation: *operation,
                    name: name.clone(),
                });
                all_complete = false;
            }
            continue;
        }
        all_complete = false;
        if item.work.class.needs_shared() && !run.shared_protected {
            first_issue.get_or_insert(Blocker::SharedProtection);
            continue;
        }
        match dependencies(&item.work, &run.work, &limits.facts) {
            Ok(()) => {
                eligible.push(*operation);
                if action.is_none() {
                    action = next_for(operation, item, limits);
                }
            }
            Err(reason) => {
                first_issue.get_or_insert(reason);
            }
        }
    }
    if all_complete {
        if let Some(stage) = unpaired_stage(&run.work) {
            return choice(
                State::NeedsSuccessor(Blocker::StagedRevision(stage)),
                None,
                eligible,
            );
        }
        return if run.shared_attached {
            choice(State::Proposed, Some(Action::Settle), eligible)
        } else {
            choice(
                State::NeedsDependency(Blocker::SharedProtection),
                None,
                eligible,
            )
        };
    }
    if limits.pause_dispatch && !eligible.is_empty() {
        return choice(State::Paused, None, eligible);
    }
    if let Some(action) = action {
        return choice(State::Proposed, Some(action), eligible);
    }
    if !eligible.is_empty() {
        return choice(State::WaitingForDispatch, None, eligible);
    }
    let state = match first_issue {
        Some(blocker @ Blocker::SharedProtection) => State::NeedsDependency(blocker),
        Some(blocker @ Blocker::ChangedOutput { .. }) => State::NeedsSuccessor(blocker),
        Some(blocker @ (Blocker::ProducerFailed(_) | Blocker::ConflictingEvidence(_))) => {
            State::Blocked(blocker)
        }
        Some(blocker) => State::NeedsInputs(blocker),
        None => State::WaitingForDispatch,
    };
    choice(state, None, eligible)
}

pub(super) fn unpaired_stage(work: &BTreeMap<Digest, WorkRecord>) -> Option<Digest> {
    let converging = work
        .values()
        .filter(|record| record.work.class == Class::Converge)
        .flat_map(|record| record.work.consumes.keys())
        .collect::<BTreeSet<_>>();
    work.iter().find_map(|(operation, record)| {
        (record.work.class == Class::Stage && !converging.contains(operation)).then_some(*operation)
    })
}

fn ordered(run: &RunView) -> Vec<(&Digest, &WorkRecord)> {
    let mut ordered: Vec<_> = run.work.iter().collect();
    ordered.sort_by(|(left_id, left), (right_id, right)| {
        (
            left.work.class,
            &left.work.authority,
            &left.work.name,
            left_id,
        )
            .cmp(&(
                right.work.class,
                &right.work.authority,
                &right.work.name,
                right_id,
            ))
    });
    ordered
}

fn next_for(operation: &Digest, item: &WorkRecord, limits: &Limits) -> Option<Action> {
    match &item.progress {
        Progress::Admitted => Some(Action::Release {
            operation: *operation,
        }),
        Progress::Released => Some(Action::Claim {
            operation: *operation,
        }),
        Progress::Claimed { expires, .. } if limits.now >= *expires => Some(Action::Claim {
            operation: *operation,
        }),
        Progress::Claimed { worker, epoch, .. } if limits.worker.as_ref() == Some(worker) => {
            Some(Action::Qualify {
                operation: *operation,
                worker: worker.clone(),
                epoch: *epoch,
            })
        }
        Progress::Claimed { .. }
        | Progress::Outstanding { .. }
        | Progress::Failed { .. }
        | Progress::Quarantined { .. }
        | Progress::Succeeded { .. } => None,
    }
}

pub(super) fn dependencies(
    consumer: &Work,
    all: &BTreeMap<Digest, WorkRecord>,
    facts: &BTreeSet<Digest>,
) -> Result<(), Blocker> {
    for producer in &consumer.predecessors {
        let prerequisite = all.get(producer).ok_or(Blocker::Producer(*producer))?;
        let outputs = match &prerequisite.progress {
            Progress::Succeeded { outputs, .. } => outputs,
            Progress::Failed { .. } => return Err(Blocker::ProducerFailed(*producer)),
            Progress::Quarantined { .. } => return Err(Blocker::ConflictingEvidence(*producer)),
            Progress::Admitted
            | Progress::Released
            | Progress::Claimed { .. }
            | Progress::Outstanding { .. } => {
                return Err(Blocker::Producer(*producer));
            }
        };
        for name in consumer.consumes.get(producer).into_iter().flatten() {
            let actual = outputs.get(name).ok_or_else(|| Blocker::MissingOutput {
                operation: *producer,
                name: name.clone(),
            })?;
            let approved = consumer
                .approved_values
                .get(producer)
                .and_then(|values| values.get(name));
            if approved != Some(actual) {
                return Err(Blocker::ChangedOutput {
                    operation: *producer,
                    name: name.clone(),
                });
            }
        }
    }
    if let Some(fact) = consumer.facts.difference(facts).next() {
        return Err(Blocker::MissingFact(*fact));
    }
    Ok(())
}

/// Material values frozen into the affected consumer candidate before approval.
pub type BoundValues = BTreeMap<String, BTreeMap<String, BTreeMap<String, Digest>>>;

/// A candidate derived from a checked graph before approval. Its work records
/// are fixed and can be admitted only against this exact candidate digest.
pub struct Candidate {
    run: Digest,
    graph: Digest,
    contract: Option<Digest>,
    shared_projections: BTreeSet<Digest>,
    fingerprint: Digest,
    work: BTreeMap<Digest, Work>,
}

struct Predecessor<'a> {
    candidate: Digest,
    completed: BTreeMap<String, (Digest, &'a Work)>,
}

impl fmt::Debug for Candidate {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Candidate")
            .field("candidate", &self.fingerprint)
            .field("graph", &self.graph)
            .finish_non_exhaustive()
    }
}

impl Candidate {
    /// Lower the sealed graph into exact logical work for a single run.
    ///
    /// # Errors
    ///
    /// Rejects inconsistent work keys, dependency references or encoding.
    pub fn from_graph(
        run: Digest,
        graph: &Graph,
        values: &BoundValues,
    ) -> Result<Self, HistoryError> {
        Self::compile(run, graph, None, BTreeSet::new(), values, None)
    }

    /// Freeze work and exact comparison rules under a single approval digest.
    ///
    /// # Errors
    /// The contract belongs to another graph, or work material is invalid.
    pub fn from_contract(
        run: Digest,
        graph: &Graph,
        contract: &Contract,
        shared_projections: BTreeSet<Digest>,
        values: &BoundValues,
    ) -> Result<Self, HistoryError> {
        Self::check_contract(graph, contract, &shared_projections)?;
        Self::compile(
            run,
            graph,
            Some(contract.digest()),
            shared_projections,
            values,
            None,
        )
    }

    /// Re-render affected work against later material under a fresh approval.
    /// Successfully applied producers keep their original work and receipts.
    ///
    /// # Errors
    /// The run, prior graph, placement, receipts, comparison rules, or shared
    /// protection do not permit the successor.
    pub fn from_successor(
        run: &RunView,
        previous: &Graph,
        graph: &Graph,
        contract: &Contract,
        shared_projections: BTreeSet<Digest>,
        values: &BoundValues,
    ) -> Result<Self, HistoryError> {
        Self::check_contract(graph, contract, &shared_projections)?;
        let prior = previous
            .units()
            .values()
            .next()
            .ok_or(HistoryError::Ineligible)?;
        if !run.current_head
            || run.settlement.is_some()
            || run.graph != Some(previous.digest())
            || !run.shared_projections.is_subset(&shared_projections)
            || graph.units().values().any(|unit| {
                unit.key.assignment != prior.key.assignment
                    || unit.key.incarnation != prior.key.incarnation
            })
        {
            return Err(HistoryError::Ineligible);
        }
        let candidate = run.candidate.ok_or(HistoryError::Ineligible)?;
        let mut completed = BTreeMap::new();
        for (operation, record) in &run.work {
            match record.progress {
                Progress::Succeeded { .. } => {
                    let name = &record.work.name;
                    let old = previous.units().get(name).ok_or(HistoryError::Image)?;
                    let next = graph.units().get(name).ok_or(HistoryError::Ineligible)?;
                    if !same_completed_unit(old, next) {
                        return Err(HistoryError::Ineligible);
                    }
                    completed.insert(name.clone(), (*operation, &record.work));
                }
                Progress::Admitted | Progress::Released | Progress::Claimed { .. } => {}
                Progress::Outstanding { .. }
                | Progress::Failed { .. }
                | Progress::Quarantined { .. } => {
                    return Err(HistoryError::Conflict);
                }
            }
        }
        Self::compile(
            run.run,
            graph,
            Some(contract.digest()),
            shared_projections,
            values,
            Some(&Predecessor {
                candidate,
                completed,
            }),
        )
    }

    fn check_contract(
        graph: &Graph,
        contract: &Contract,
        shared_projections: &BTreeSet<Digest>,
    ) -> Result<(), HistoryError> {
        if contract.graph() != graph.digest() {
            return Err(HistoryError::Ineligible);
        }
        let shared_in_graph = graph
            .units()
            .values()
            .any(|unit| unit.class == super::graph::Class::Shared);
        let has_consumer = graph.units().values().any(|unit| unit.class.needs_shared());
        if shared_in_graph && has_consumer && shared_projections.is_empty() {
            return Err(HistoryError::Ineligible);
        }
        Ok(())
    }

    fn compile(
        run: Digest,
        graph: &Graph,
        contract: Option<Digest>,
        shared_projections: BTreeSet<Digest>,
        values: &BoundValues,
        predecessor: Option<&Predecessor<'_>>,
    ) -> Result<Self, HistoryError> {
        let prior = predecessor.map(|one| one.candidate);
        let operations: BTreeMap<_, _> = graph
            .units()
            .keys()
            .map(|name| Ok((name, operation_id(run, graph.digest(), name, predecessor)?)))
            .collect::<Result<_, HistoryError>>()?;
        let mut work = BTreeMap::new();
        for (name, unit) in graph.units() {
            let mut item = Work {
                name: name.clone(),
                class: unit.class,
                authority: unit.key.authority.clone(),
                target_generation: unit.key.generation,
                writer_epoch: unit.key.writer_epoch,
                conflict_domains: unit.footprint.conflicts.clone(),
                exact_effect: graph
                    .effect(name)
                    .map_err(|_| HistoryError::Image)?
                    .ok_or(HistoryError::Image)?,
                predecessors: BTreeSet::new(),
                consumes: BTreeMap::new(),
                approved_values: BTreeMap::new(),
                output_names: unit.outputs.keys().cloned().collect(),
                required_outputs: unit
                    .outputs
                    .iter()
                    .filter(|(_, output)| output.required)
                    .map(|(field, _)| field.clone())
                    .collect(),
                facts: BTreeSet::new(),
            };
            for dependency in unit.dependencies.keys() {
                match dependency {
                    Dependency::RequiresSuccess { producer } => {
                        item.predecessors.insert(operations[producer]);
                    }
                    Dependency::Consumes {
                        producer, output, ..
                    } => {
                        let operation = operations[producer];
                        item.predecessors.insert(operation);
                        item.consumes
                            .entry(operation)
                            .or_default()
                            .insert(output.clone());
                        if let Some(value) = values
                            .get(name)
                            .and_then(|by_producer| by_producer.get(producer))
                            .and_then(|items| items.get(output))
                        {
                            item.approved_values
                                .entry(operation)
                                .or_default()
                                .insert(output.clone(), *value);
                        }
                    }
                    Dependency::RequiresFact { fact } => {
                        item.facts.insert(graph.facts()[fact].predicate);
                    }
                }
            }
            if let Some((_, completed)) =
                predecessor.and_then(|previous| previous.completed.get(name))
            {
                item.exact_effect = completed.exact_effect;
                if &item != *completed {
                    return Err(HistoryError::Ineligible);
                }
            }
            work.insert(operations[name], item);
        }
        let candidate = super::history::admitted_material(
            run,
            graph.digest(),
            contract,
            &shared_projections,
            &work,
            prior,
        )?;
        Ok(Self {
            run,
            graph: graph.digest(),
            contract,
            shared_projections,
            fingerprint: candidate,
            work,
        })
    }

    #[must_use]
    pub const fn digest(&self) -> Digest {
        self.fingerprint
    }

    /// Check that the supplied approval selects these exact effects.
    ///
    /// # Errors
    ///
    /// Fails if the approval was issued against different material.
    pub fn admit(
        self,
        approved: Digest,
        approval: Digest,
        expires: u64,
    ) -> Result<Admission, HistoryError> {
        if approved != self.fingerprint {
            return Err(HistoryError::Ineligible);
        }
        Ok(Admission {
            run: self.run,
            candidate: self.fingerprint,
            graph: self.graph,
            contract: self.contract,
            shared_projections: self.shared_projections,
            work: self.work,
            approval,
            expires,
        })
    }
}

fn operation_id(
    run: Digest,
    graph: Digest,
    name: &str,
    predecessor: Option<&Predecessor<'_>>,
) -> Result<Digest, HistoryError> {
    let id = match predecessor {
        Some(previous) => {
            if let Some((operation, _)) = previous.completed.get(name) {
                return Ok(*operation);
            }
            Digest::of(
                "estate.successor-operation",
                &(run, graph, name, previous.candidate),
            )
        }
        None => Digest::of("estate.logical-operation", &(run, graph, name)),
    };
    id.map_err(|_| HistoryError::Image)
}

fn same_completed_unit(old: &super::graph::Unit, next: &super::graph::Unit) -> bool {
    old.key == next.key
        && old.class == next.class
        && old.inputs == next.inputs
        && old.outputs == next.outputs
        && old.dependencies.keys().eq(next.dependencies.keys())
        && old.footprint == next.footprint
        && old.binding == next.binding
        && old.authority == next.authority
}

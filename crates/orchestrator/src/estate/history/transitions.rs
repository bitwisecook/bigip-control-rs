// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::definitions::Digest;
use serde::{Deserialize, Serialize};

use super::super::{decision::dependencies, graph::Class};

use super::{
    Attempt, ClaimedRight, Committed, ConditionalStore, Event, History, HistoryError, Image,
    Outcome, Progress, ReceiptKind, Work, WorkRecord, fingerprint,
};

/// Approval for one exact frozen graph and admitted effect set. The approval
/// source has to be checked by the session before admission.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Admission {
    pub run: Digest,
    pub candidate: Digest,
    pub graph: Digest,
    #[serde(default)]
    pub contract: Option<Digest>,
    #[serde(default)]
    pub shared_projections: BTreeSet<Digest>,
    pub approval: Digest,
    pub expires: u64,
    pub work: BTreeMap<Digest, Work>,
}

/// Delivery claim for the selected worker incarnation and lease.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Claim {
    pub operation: Digest,
    pub worker: String,
    pub epoch: u64,
    pub expires: u64,
}

/// Exact evidence checked at dispatch. This names the consumed before-image
/// and right, together with the target and current writer epochs.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct QualifiedAttempt {
    pub attempt: Attempt,
    pub effect: Digest,
    pub candidate: Digest,
    pub acceptance: u64,
    pub facts: BTreeSet<Digest>,
}

/// Proposed work eligibility at one instant.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Release {
    pub operation: Digest,
    pub facts: BTreeSet<Digest>,
}

/// A material result that was not available at deployment completion.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BindOutput {
    pub attempt: Digest,
    pub scope: Digest,
    pub name: String,
    pub value: Digest,
    pub evidence: Digest,
}

/// A durable state operation interpreted by the bounded runner. Serialising a
/// command or holding an outbox reference does not confer any send permission.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Command {
    Admit(Admission),
    AdmitSuccessor {
        previous: Digest,
        admission: Admission,
    },
    Release(Release),
    Claim(Claim),
    Begin(QualifiedAttempt),
    BeginRouted {
        qualification: QualifiedAttempt,
        route: Digest,
    },
    Observe(Event),
    BindOutput(BindOutput),
    Retain(ClaimedRight),
}

impl<S: ConditionalStore> History<S> {
    /// Apply one scoped transition to the history. This entry point records
    /// decisions from the authorised session without performing remote I/O.
    ///
    /// Confirmed application of a \`Begin\` permits at most one call in the same
    /// process. Its replay, a failed call or a crash require inspection; they
    /// never provide a fresh send permission.
    ///
    /// # Errors
    ///
    /// Rejects stale checkpoint, head, lease and writer epochs, missing
    /// prerequisites, competing claims and inconsistent evidence.
    pub fn advance(
        &mut self,
        version: u64,
        transition: Digest,
        command: &Command,
        now: u64,
    ) -> Result<Committed, HistoryError> {
        // A contradictory use of an event ID must be observed and quarantined
        // even if the host submits both versions under the same transition ID.
        let transition = match command {
            Command::Observe(event) => fingerprint("estate.receipt-transition", event)?,
            Command::BindOutput(value) => fingerprint("estate.late-output", value)?,
            _ => transition,
        };
        self.commit(
            version,
            transition,
            "estate.transition",
            command,
            |image, _| {
                let subject = match command {
                    Command::Admit(admission) => admit(image, admission, None, now)?,
                    Command::AdmitSuccessor {
                        previous,
                        admission,
                    } => admit(image, admission, Some(*previous), now)?,
                    Command::Release(proposal) => release(image, proposal, now)?,
                    Command::Claim(claim) => claim_work(image, claim, now)?,
                    Command::Begin(qualified) => begin(image, qualified, None, now)?,
                    Command::BeginRouted {
                        qualification,
                        route,
                    } => begin(image, qualification, Some(*route), now)?,
                    Command::Observe(event) => observe(image, event, now)?,
                    Command::BindOutput(value) => bind_output(image, value, now)?,
                    Command::Retain(right) => retain(image, right)?,
                };
                Ok(ReceiptKind::Updated(subject))
            },
        )
    }
}

fn admit(
    image: &mut Image,
    admission: &Admission,
    previous: Option<Digest>,
    now: u64,
) -> Result<Digest, HistoryError> {
    let run = image.current(&admission.run)?;
    if now >= admission.expires
        || run.candidate != previous
        || run.settlement.is_some()
        || previous == Some(admission.candidate)
        || admission.work.is_empty()
        || run.contract.is_some() && admission.contract.is_none()
        || !run
            .shared_projections
            .is_subset(&admission.shared_projections)
    {
        return Err(HistoryError::Ineligible);
    }
    let retained = retained_successes(image, &run.operations, admission)?;
    if admission
        .work
        .keys()
        .any(|operation| image.work.contains_key(operation) && !retained.contains(operation))
    {
        return Err(HistoryError::Ineligible);
    }
    let material = admitted_material(
        admission.run,
        admission.graph,
        admission.contract,
        &admission.shared_projections,
        &admission.work,
        previous,
    )?;
    if material != admission.candidate {
        return Err(HistoryError::Ineligible);
    }
    check_staged_work(&admission.work)?;
    for (operation, work) in &admission.work {
        if work.name.is_empty()
            || work.authority.is_empty()
            || work.target_generation == 0
            || work.writer_epoch == 0
            || work.conflict_domains.is_empty()
            || !work.required_outputs.is_subset(&work.output_names)
            || work.predecessors.contains(operation)
            || work
                .predecessors
                .iter()
                .any(|need| !admission.work.contains_key(need))
            || work
                .consumes
                .keys()
                .any(|producer| !work.predecessors.contains(producer))
        {
            return Err(HistoryError::Ineligible);
        }
        for domain in &work.conflict_domains {
            if domain.is_empty()
                || image
                    .claims
                    .get(domain)
                    .is_some_and(|owner| *owner != admission.run)
            {
                return Err(HistoryError::Conflict);
            }
            image.claims.insert(domain.clone(), admission.run);
        }
    }
    let run = image
        .runs
        .get_mut(&admission.run)
        .ok_or(HistoryError::UnknownRun)?;
    run.candidate = Some(admission.candidate);
    run.graph = Some(admission.graph);
    run.contract = admission.contract;
    run.shared_projections
        .clone_from(&admission.shared_projections);
    run.approved_until = Some(admission.expires);
    run.approval = Some(admission.approval);
    run.operations = admission.work.keys().copied().collect();
    for (id, work) in &admission.work {
        image.work.entry(*id).or_insert_with(|| WorkRecord {
            run: admission.run,
            work: work.clone(),
            progress: Progress::Admitted,
            verified_at: None,
        });
    }
    Ok(admission.run)
}

fn check_staged_work(work: &BTreeMap<Digest, Work>) -> Result<(), HistoryError> {
    let mut converging = BTreeSet::new();
    for item in work.values() {
        if item.class == Class::Stage && item.required_outputs.is_empty() {
            return Err(HistoryError::Ineligible);
        }
        let mut stages = item.predecessors.iter().filter_map(|operation| {
            let stage = work.get(operation)?;
            (stage.class == Class::Stage).then_some((operation, stage))
        });
        match (item.class, stages.next()) {
            (Class::Converge, Some((operation, stage))) => {
                if stages.next().is_some()
                    || stage.authority != item.authority
                    || stage.target_generation != item.target_generation
                    || stage.writer_epoch != item.writer_epoch
                    || item
                        .consumes
                        .get(operation)
                        .is_none_or(|outputs| outputs.is_disjoint(&stage.required_outputs))
                    || !converging.insert(operation)
                {
                    return Err(HistoryError::Ineligible);
                }
            }
            (Class::Converge, None) | (_, Some(_)) => return Err(HistoryError::Ineligible),
            (_, None) => {}
        }
    }
    Ok(())
}

fn retained_successes(
    image: &Image,
    operations: &BTreeSet<Digest>,
    admission: &Admission,
) -> Result<BTreeSet<Digest>, HistoryError> {
    let mut retained = BTreeSet::new();
    for operation in operations {
        let record = image.work.get(operation).ok_or(HistoryError::Image)?;
        match record.progress {
            Progress::Succeeded { .. } if admission.work.get(operation) == Some(&record.work) => {
                retained.insert(*operation);
            }
            Progress::Admitted | Progress::Released | Progress::Claimed { .. } => {}
            Progress::Outstanding { .. }
            | Progress::Failed { .. }
            | Progress::Quarantined { .. } => {
                return Err(HistoryError::Conflict);
            }
            Progress::Succeeded { .. } => return Err(HistoryError::Ineligible),
        }
    }
    Ok(retained)
}

fn release(image: &mut Image, request: &Release, now: u64) -> Result<Digest, HistoryError> {
    let record = eligible(image, &request.operation, now)?;
    if record.progress != Progress::Admitted
        || dependencies(&record.work, &image.work, &request.facts).is_err()
    {
        return Err(HistoryError::Ineligible);
    }
    let record = image
        .work
        .get_mut(&request.operation)
        .ok_or(HistoryError::Ineligible)?;
    record.progress = Progress::Released;
    Ok(request.operation)
}

fn claim_work(image: &mut Image, claim: &Claim, now: u64) -> Result<Digest, HistoryError> {
    let record = eligible(image, &claim.operation, now)?;
    let next = match &record.progress {
        Progress::Released => Some(1),
        Progress::Claimed { epoch, expires, .. } if now >= *expires => epoch.checked_add(1),
        _ => None,
    };
    if claim.worker.is_empty() || now >= claim.expires || next != Some(claim.epoch) {
        return Err(HistoryError::Ineligible);
    }
    let record = image
        .work
        .get_mut(&claim.operation)
        .ok_or(HistoryError::Ineligible)?;
    record.progress = Progress::Claimed {
        worker: claim.worker.clone(),
        epoch: claim.epoch,
        expires: claim.expires,
    };
    Ok(claim.operation)
}

fn begin(
    image: &mut Image,
    qualified: &QualifiedAttempt,
    route: Option<Digest>,
    now: u64,
) -> Result<Digest, HistoryError> {
    super::routes::check(image, qualified, route, now)?;
    let attempt = &qualified.attempt;
    let record = eligible(image, &attempt.operation, now)?;
    let run = image.current(&record.run)?;
    let Progress::Claimed {
        worker,
        epoch,
        expires,
    } = &record.progress
    else {
        return Err(HistoryError::Ineligible);
    };
    if now >= *expires
        || worker != &attempt.worker
        || *epoch != attempt.worker_epoch
        || record.work.target_generation != attempt.target_generation
        || record.work.writer_epoch != attempt.writer_epoch
        || record.work.exact_effect != qualified.effect
        || run.candidate != Some(qualified.candidate)
        || run.accepted != qualified.acceptance
        || image.attempts.contains_key(&attempt.id)
    {
        return Err(HistoryError::Ineligible);
    }
    // Eligibility was checked at release, but a contradictory or newly
    // incomplete prerequisite can invalidate a previously released reference.
    if dependencies(&record.work, &image.work, &qualified.facts).is_err() {
        return Err(HistoryError::Ineligible);
    }
    if image.work.iter().any(|(operation, other)| {
        *operation != attempt.operation
            && matches!(
                other.progress,
                Progress::Outstanding { .. } | Progress::Quarantined { .. }
            )
            && !record
                .work
                .conflict_domains
                .is_disjoint(&other.work.conflict_domains)
    }) {
        return Err(HistoryError::Conflict);
    }
    let record = image
        .work
        .get_mut(&attempt.operation)
        .ok_or(HistoryError::Ineligible)?;
    record.progress = Progress::Outstanding {
        attempt: attempt.clone(),
        task: None,
        latest: None,
    };
    image.attempts.insert(attempt.id, attempt.operation);
    Ok(attempt.id)
}

fn eligible<'a>(
    image: &'a Image,
    operation: &Digest,
    now: u64,
) -> Result<&'a WorkRecord, HistoryError> {
    let record = image.work.get(operation).ok_or(HistoryError::Ineligible)?;
    let run = image.current(&record.run)?;
    if record.work.class.needs_shared()
        && !image
            .shared
            .protected(record.run, &run.shared_projections, now, false)
    {
        return Err(HistoryError::Ineligible);
    }
    if !run.operations.contains(operation)
        || run.approved_until.is_none_or(|expires| now >= expires)
        || record
            .work
            .conflict_domains
            .iter()
            .any(|domain| image.claims.get(domain) != Some(&record.run))
    {
        return Err(HistoryError::Ineligible);
    }
    Ok(record)
}

fn observe(image: &mut Image, event: &Event, now: u64) -> Result<Digest, HistoryError> {
    let operation = image
        .attempts
        .get(&event.attempt)
        .copied()
        .ok_or(HistoryError::Ineligible)?;
    let record = image
        .work
        .get_mut(&operation)
        .ok_or(HistoryError::Ineligible)?;
    if event.scope != record.work.exact_effect {
        return Err(HistoryError::Ineligible);
    }
    if let Some(previous) = image.events.get(&event.id) {
        if previous != event {
            let attempt = attempt_of(&record.progress)?;
            record.progress = Progress::Quarantined {
                attempt: attempt.clone(),
            };
            if previous.attempt != event.attempt
                && let Some(previous) = image
                    .attempts
                    .get(&previous.attempt)
                    .and_then(|id| image.work.get_mut(id))
            {
                let attempt = attempt_of(&previous.progress)?.clone();
                previous.progress = Progress::Quarantined { attempt };
            }
        }
        return Ok(operation);
    }
    if event.outcome == Outcome::Accepted && event.task.is_none() {
        return Err(HistoryError::Ineligible);
    }
    if event
        .outputs
        .keys()
        .any(|field| !record.work.output_names.contains(field))
    {
        return Err(HistoryError::Ineligible);
    }
    let next = next_progress(&record.progress, event)?;
    if matches!(next, Progress::Succeeded { .. })
        && !matches!(record.progress, Progress::Succeeded { .. })
    {
        record.verified_at = Some(now);
    }
    record.progress = next;
    image.events.insert(event.id, event.clone());
    Ok(operation)
}

fn attempt_of(progress: &Progress) -> Result<&Attempt, HistoryError> {
    match progress {
        Progress::Outstanding { attempt, .. }
        | Progress::Succeeded { attempt, .. }
        | Progress::Failed { attempt, .. }
        | Progress::Quarantined { attempt } => Ok(attempt),
        Progress::Admitted | Progress::Released | Progress::Claimed { .. } => {
            Err(HistoryError::Ineligible)
        }
    }
}

fn next_progress(progress: &Progress, event: &Event) -> Result<Progress, HistoryError> {
    let attempt = attempt_of(progress)?.clone();
    if attempt.id != event.attempt {
        return Err(HistoryError::Ineligible);
    }
    if !matches!(event.outcome, Outcome::Verified) && !event.outputs.is_empty() {
        return Ok(Progress::Quarantined { attempt });
    }
    match (progress, event.outcome) {
        (Progress::Quarantined { .. }, _) => Ok(progress.clone()),
        (
            Progress::Succeeded {
                evidence, outputs, ..
            },
            Outcome::Verified,
        ) if *evidence == event.evidence
            && event
                .outputs
                .iter()
                .all(|(name, value)| outputs.get(name) == Some(value)) =>
        {
            Ok(progress.clone())
        }
        (Progress::Failed { evidence, .. }, Outcome::Refused) if *evidence == event.evidence => {
            Ok(progress.clone())
        }
        (Progress::Succeeded { .. } | Progress::Failed { .. }, _) => {
            Ok(Progress::Quarantined { attempt })
        }
        (Progress::Outstanding { task, .. }, Outcome::Accepted | Outcome::InDoubt) => {
            if task
                .zip(event.task)
                .is_some_and(|(previous, actual)| previous != actual)
            {
                return Ok(Progress::Quarantined { attempt });
            }
            Ok(Progress::Outstanding {
                attempt,
                task: task.or(event.task),
                latest: Some(event.clone()),
            })
        }
        (Progress::Outstanding { .. }, Outcome::Verified) => Ok(Progress::Succeeded {
            attempt,
            evidence: event.evidence,
            outputs: event.outputs.clone(),
        }),
        (Progress::Outstanding { latest: None, .. }, Outcome::Refused) => Ok(Progress::Failed {
            attempt,
            evidence: event.evidence,
        }),
        (
            Progress::Outstanding {
                latest: Some(_), ..
            },
            Outcome::Refused,
        ) => Ok(Progress::Quarantined { attempt }),
        (Progress::Admitted | Progress::Released | Progress::Claimed { .. }, _) => {
            Err(HistoryError::Ineligible)
        }
    }
}

fn bind_output(image: &mut Image, output: &BindOutput, now: u64) -> Result<Digest, HistoryError> {
    let operation = image
        .attempts
        .get(&output.attempt)
        .copied()
        .ok_or(HistoryError::Ineligible)?;
    let record = image
        .work
        .get_mut(&operation)
        .ok_or(HistoryError::Ineligible)?;
    if record.work.exact_effect != output.scope || !record.work.output_names.contains(&output.name)
    {
        return Err(HistoryError::Ineligible);
    }
    let Progress::Succeeded {
        attempt, outputs, ..
    } = &mut record.progress
    else {
        return Err(HistoryError::Ineligible);
    };
    if let Some(previous) = outputs.get(&output.name) {
        if previous != &output.value {
            let attempt = attempt.clone();
            record.progress = Progress::Quarantined { attempt };
        }
    } else {
        outputs.insert(output.name.clone(), output.value);
        record.verified_at = Some(record.verified_at.map_or(now, |previous| previous.max(now)));
    }
    image
        .late_outputs
        .insert(fingerprint("estate.late-output", output)?, output.clone());
    Ok(operation)
}

fn retain(image: &mut Image, right: &ClaimedRight) -> Result<Digest, HistoryError> {
    image.current(&right.owner)?;
    if right.slot.is_empty() || right.generation == 0 {
        return Err(HistoryError::Ineligible);
    }
    if image
        .retained
        .get(&right.slot)
        .is_some_and(|existing| existing != right)
    {
        return Err(HistoryError::Conflict);
    }
    image.retained.insert(right.slot.clone(), right.clone());
    Ok(right.owner)
}

// Older low-level admissions had no independently frozen comparison rules.
pub(in crate::estate) fn admitted_material(
    run: Digest,
    graph: Digest,
    contract: Option<Digest>,
    projections: &BTreeSet<Digest>,
    work: &BTreeMap<Digest, Work>,
    previous: Option<Digest>,
) -> Result<Digest, HistoryError> {
    let material = if let Some(contract) = contract {
        fingerprint(
            "estate.admitted-work",
            &(run, graph, contract, projections, work),
        )
    } else if projections.is_empty() {
        fingerprint("estate.admitted-work", &(run, graph, work))
    } else {
        Err(HistoryError::Ineligible)
    }?;
    match previous {
        Some(previous) => fingerprint("estate.successor-candidate", &(previous, material)),
        None => Ok(material),
    }
}

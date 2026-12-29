// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The record of an estate transaction (layers.md "Estate transactions"):
//! a virtual transaction on each participant, a durable decision, then the
//! switches in the order of the release. The decision record is the commit
//! point of the estate. Before it, a failure aborts every participant;
//! after it, the release policy decides.

use std::collections::{BTreeMap, BTreeSet};

use bigip_adaptor::baseline::ha::{Convergence, GroupAudit, Revision};
use bigip_call::{Call, Class, Problem};
use serde::{Deserialize, Serialize};

use crate::allocation::Binding;
use crate::{RunState, Store, config_sync, run_id, unsettled_effect};

/// What the coordinator does when a participant refuses after the
/// decision.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ReleasePolicy {
    /// Switch back each participant that committed. The default.
    #[default]
    Revert,
    /// Keep the switched participants, and report the others for a
    /// decision.
    Hold,
    /// Prepare the refused participant again, and switch it.
    Retry,
}

impl ReleasePolicy {
    /// The name in records and bindings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Revert => "revert",
            Self::Hold => "hold",
            Self::Retry => "retry",
        }
    }

    /// The policy of a name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "revert" => Some(Self::Revert),
            "hold" => Some(Self::Hold),
            "retry" => Some(Self::Retry),
            _ => None,
        }
    }
}

/// Where one participant stands.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// Its prepare runs.
    Preparing,
    /// Every step before its switch committed, and it holds its locks.
    Prepared,
    /// It stopped before its switch, and removed what it staged.
    Aborted,
    /// Its switch committed.
    Switched,
    /// Its switch did not commit.
    Refused,
    /// Its switch was possibly applied; a recovery resolves it.
    InDoubt,
    /// Its compensation is verified, including a participant with no effect.
    Reverted,
}

impl Phase {
    /// The name in records and bindings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Prepared => "prepared",
            Self::Aborted => "aborted",
            Self::Switched => "switched",
            Self::Refused => "refused",
            Self::InDoubt => "in-doubt",
            Self::Reverted => "reverted",
        }
    }
}

/// The reviewed group reservation and the revision captured after the writer switch.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncParticipant {
    /// The group and the common revision of its peers before prepare.
    pub before: GroupAudit,
    /// The floating traffic group when the configuration group serves traffic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traffic_group: Option<String>,

    /// The exact writer revision captured under the group reservation.
    pub expected: Option<Revision>,
    /// The evidence used to release the next estate participant.
    pub evidence: Option<Convergence>,
    /// The peer serving this revision at the last successful readiness gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serving: Option<String>,
}

/// The reviewed replacement transaction and its original execution options.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RetryIntent {
    /// The stored preview accepted for this participant.
    pub draft: serde_json::Value,
    /// Whether the original release accepted an ordered plan.
    pub ordered: bool,
    /// Whether the release accepted steps without an inverse.
    pub accept_irreversible: bool,
    /// Whether the release explicitly forbade steps without an inverse.
    pub forbid_irreversible: bool,
    /// The maximum time the replacement may hold before its switch.
    pub hold_limit: std::time::Duration,
    /// The digest of the reviewed settings of each object, without its revision.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, String>,
}

/// One participant: a device and its virtual transaction.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Participant {
    /// The authority of the device.
    pub authority: String,
    /// The request ID of its transaction.
    pub request_id: String,
    /// The run of its transaction, once admitted.
    pub run: Option<String>,
    /// Where it stands.
    pub phase: Phase,
    /// The reviewed intent for a replacement, absent in older records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_intent: Option<RetryIntent>,
    /// The runs that prepared it again, for the policy `retry`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retries: Vec<String>,
    /// The run of its switch back, for the policy `revert`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revert: Option<String>,
    /// The reverse `ConfigSync` revision and its verified peer evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revert_sync: Option<SyncParticipant>,
    /// The serving path whose traffic this participant moves, for the
    /// switch on the DNS device that is the traffic commit point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traffic: Option<String>,
    /// The whole group when this authority is its designated writer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncParticipant>,
}

impl Participant {
    /// The name of the participant: the authority of a device, or
    /// `traffic:<path>` for the traffic switch of a serving path.
    #[must_use]
    pub fn label(&self) -> String {
        if let Some(group) = &self.sync {
            return format!("sync:{}:{}", self.authority, group.before.group);
        }
        self.traffic
            .as_ref()
            .map_or_else(|| self.authority.clone(), |path| format!("traffic:{path}"))
    }
}

/// Where the estate transaction stands.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum EstateState {
    /// The participants prepare.
    Preparing,
    /// Every participant prepared, and no decision is recorded.
    Prepared,
    /// The decision `commit` is recorded; the switches run.
    Decided,
    /// Every participant switched.
    Committed,
    /// No participant switched: the run stopped before the decision.
    Aborted,
    /// A participant refused after the decision, and the policy acted.
    Partial,
}

impl EstateState {
    /// True for a state that does not change again.
    #[must_use]
    pub const fn is_final(self) -> bool {
        matches!(self, Self::Committed | Self::Aborted | Self::Partial)
    }

    /// The name in records and bindings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Prepared => "prepared",
            Self::Decided => "decided",
            Self::Committed => "committed",
            Self::Aborted => "aborted",
            Self::Partial => "partial",
        }
    }
}

/// A durable decision to compensate a partially switched stage.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Compensation {
    /// Index of the first participant that refused after the forward decision.
    pub refused_participant: usize,
}

/// The decision of a person to end a stage that no recovery can finish.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Closure {
    /// Who decided.
    pub actor: String,
    /// Why, such as the values that the devices keep.
    pub reason: String,
    /// Seconds since 1970.
    pub at: u64,
}

/// What a stage of a release does to the traffic. A new process reads it here,
/// and does not ask the strategy or the control again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseStage {
    /// The position in the release, from 1.
    pub number: usize,
    /// The version of the control that made the edits.
    pub control: String,
    /// The share of green before and after the stage, in basis points, for each
    /// scope.
    pub shares: BTreeMap<String, (u16, u16)>,
}

/// One estate transaction, as the journal keeps it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EstateRecord {
    /// The ID.
    pub id: String,
    /// The release.
    pub release: String,
    /// The stage.
    pub stage: String,
    /// The reviewed intent and connection scope of a host-managed workload stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workload_binding: Option<String>,
    /// The approved participant previews supplied by a host plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workload_approval: Option<String>,
    /// The epoch of the coordinator. A coordinator that takes the run
    /// again makes it higher.
    pub epoch: u64,
    /// The release policy.
    pub policy: ReleasePolicy,
    /// The participants, in the order of the release.
    pub participants: Vec<Participant>,
    /// The reservations that the stage uses, each with the objects that have
    /// its address.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub allocations: BTreeMap<String, Binding>,
    /// The shares of traffic that the stage gives, for a stage of a release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_stage: Option<ReleaseStage>,
    /// Seconds since 1970 of the decision `commit`: the commit point.
    pub decision: Option<u64>,
    /// A compensation decision supersedes forward execution without releasing reservations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compensation: Option<Compensation>,
    /// The person who ended the stage, if no recovery could finish it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closure>,
    /// The state.
    pub state: EstateState,
    /// The first failure: the authority, the code and the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_failure: Option<(String, String, String)>,
}

impl EstateRecord {
    /// The durable transaction ID for a release and stage.
    #[must_use]
    pub fn id_for(release: &str, stage: &str) -> String {
        format!(
            "estate-{}",
            &crate::run_id(&format!("{release}/{stage}"))[4..]
        )
    }

    /// A new record, with every participant preparing.
    #[must_use]
    pub fn new(
        release: &str,
        stage: &str,
        policy: ReleasePolicy,
        participants: &[(String, String)],
    ) -> Self {
        Self {
            id: Self::id_for(release, stage),
            release: release.into(),
            stage: stage.into(),
            epoch: 1,
            workload_binding: None,
            workload_approval: None,
            policy,
            participants: participants
                .iter()
                .map(|(authority, request_id)| Participant {
                    authority: authority.clone(),
                    request_id: request_id.clone(),
                    run: None,
                    phase: Phase::Preparing,
                    retry_intent: None,
                    retries: vec![],
                    revert: None,
                    revert_sync: None,
                    traffic: None,
                    sync: None,
                })
                .collect(),
            allocations: BTreeMap::new(),
            release_stage: None,
            decision: None,
            compensation: None,
            closed: None,
            state: EstateState::Preparing,
            first_failure: None,
        }
    }

    /// Records the first failure, and keeps an earlier one.
    pub fn failed(&mut self, authority: &str, code: &str, message: &str) {
        if self.first_failure.is_none() {
            self.first_failure = Some((authority.into(), code.into(), message.into()));
        }
    }
}

/// The switch of a participant, its retries and their inverses.
fn run_ids(participant: &Participant) -> BTreeSet<String> {
    let mut ids: BTreeSet<_> = participant.revert.iter().cloned().collect();
    for id in participant.run.iter().chain(&participant.retries) {
        // An interruption can leave an inverse that the stage does not name yet.
        ids.extend([id.clone(), run_id(&format!("revert-{id}"))]);
    }
    ids
}

/// The stage that this run belongs to.
pub(crate) fn stage_of(store: &dyn Store, run: &str) -> Result<Option<String>, Problem> {
    let has = |record: &EstateRecord| record.participants.iter().any(|p| run_ids(p).contains(run));
    Ok(store.estates()?.into_iter().find(has).map(|r| r.id))
}

/// The stage of this run that a person ended. Such a run settles what it sent,
/// and sends no more changes.
pub(crate) fn closed_stage(store: &dyn Store, run: &str) -> Result<Option<String>, Problem> {
    let closed = |record: &EstateRecord| {
        record.closed.is_some() && record.participants.iter().any(|p| run_ids(p).contains(run))
    };
    Ok(store.estates()?.into_iter().find(closed).map(|r| r.id))
}

/// The runs of a stage that are not final, each with its authority: the
/// switches, their retries and their inverses.
///
/// # Errors
/// The problem of the journal.
pub fn open_runs(
    store: &dyn Store,
    record: &EstateRecord,
) -> Result<Vec<(String, crate::RunRecord)>, Problem> {
    let mut open = Vec::new();
    for participant in &record.participants {
        for id in run_ids(participant) {
            if let Some(run) = store.get(&id)?.filter(|run| !run.state.is_final()) {
                open.push((participant.authority.clone(), run));
            }
        }
    }
    Ok(open)
}

/// Checks that a stage can end: none of its pushes has an unknown result, and
/// after the decision none of its runs. Before the decision, a run in doubt can
/// stay: its own footprint still holds its device.
///
/// # Errors
/// `conflict` for a stage that cannot end; the problem of the journal.
pub fn check_close(store: &dyn Store, record: &EstateRecord) -> Result<(), Problem> {
    if record.decision.is_some() {
        let open = open_runs(store, record)?;
        if let Some((_, run)) = open.iter().find(|(_, run)| run.state == RunState::InDoubt) {
            return Err(held(&run.id));
        }
    }
    let groups = record.participants.iter().filter_map(|p| p.sync.as_ref());
    for authority in groups.flat_map(|group| group.before.peers.keys()) {
        config_sync::check_pending(store, authority)?;
    }
    Ok(())
}

/// Ends a stage that no recovery can finish, and gives up its
/// reservations. Each participant keeps its phase. The caller holds the lock
/// of the coordinator, and stopped the runs that sent nothing.
///
/// # Errors
/// As [`check_close`], and `conflict` while a run is not final, except a run
/// with an unsettled effect in a stage without a decision.
pub fn close(
    store: &dyn Store,
    record: &mut EstateRecord,
    closure: Closure,
) -> Result<(), Problem> {
    check_close(store, record)?;
    let open = open_runs(store, record)?;
    let unknown =
        |run: &crate::RunRecord| record.decision.is_none() && crate::unsettled_effect(run);
    if let Some((_, run)) = open.iter().find(|(_, run)| !unknown(run)) {
        return Err(held(&run.id));
    }
    record.closed = Some(closure);
    record.state = EstateState::Partial;
    store.put_estate(record)
}

/// Binds the next group inverse to the reservation before its executor can drive it.
///
/// Call under the estate coordinator lock, after preparing the reviewed run in the
/// journal and before driving it. Recovery uses the recorded ID even if the run has
/// already begun. Only a new, unattempted run can be bound for the first time.
///
/// # Errors
/// A stale estate, an out-of-order inverse, or a run that does not match the estate.
pub fn record_group_inverse(
    store: &dyn Store,
    record: &mut EstateRecord,
    index: usize,
    inverse: &str,
) -> Result<(), Problem> {
    record_inverse(store, record, index, inverse, group_compensation_at)
}

/// Binds the next independent inverse before it can dispatch.
///
/// # Errors
/// A stale estate, an out-of-order inverse, or a run with different ownership.
pub fn record_independent_inverse(
    store: &dyn Store,
    record: &mut EstateRecord,
    index: usize,
    inverse: &str,
) -> Result<(), Problem> {
    record_inverse(store, record, index, inverse, independent_compensation_at)
}

fn record_inverse(
    store: &dyn Store,
    record: &mut EstateRecord,
    index: usize,
    inverse: &str,
    eligible: fn(&EstateRecord, usize) -> Option<&Participant>,
) -> Result<(), Problem> {
    let invalid = || {
        Problem::new(
            Class::Conflict,
            "bigip.lock.held",
            "the inverse run does not match the next reserved group compensation",
        )
    };
    if !store.durable() || store.get_estate(&record.id)?.as_ref() != Some(record) {
        return Err(invalid());
    }
    let participant = eligible(record, index).ok_or_else(invalid)?;
    let source = participant.run.as_deref().ok_or_else(invalid)?;
    let request = format!("revert-{source}");
    if inverse != run_id(&request) {
        return Err(invalid());
    }
    if let Some(admitted) = &participant.revert {
        return if admitted == inverse {
            Ok(())
        } else {
            Err(invalid())
        };
    }
    let original = store.get(source)?.ok_or_else(invalid)?;
    let child = store.get(inverse)?.ok_or_else(invalid)?;
    if original.state != RunState::Committed
        || original.id != source
        || original.authority != participant.authority
        || original.request_id != participant.request_id
        || source != run_id(&participant.request_id)
        || child.state != RunState::Admitted
        || child.id != inverse
        || child.deferred_estate.as_deref() != Some(record.id.as_str())
        || child.authority != participant.authority
        || child.owner != original.owner
        || child.request_id != request
        || !child.attempts.is_empty()
    {
        return Err(invalid());
    }

    let mut updated = record.clone();
    updated.participants[index].revert = Some(inverse.into());
    store.put_estate(&updated)?;
    *record = updated;
    Ok(())
}

pub(crate) fn group_compensation_at(record: &EstateRecord, index: usize) -> Option<&Participant> {
    let participant = next_compensation_at(record, index)?;
    let group = participant.sync.as_ref()?;
    let evidence = group.evidence.as_ref()?;
    (evidence.converged
        && group.expected.as_ref() == Some(&evidence.expected)
        && evidence.peers.keys().eq(group.before.peers.keys())
        && (group.traffic_group.is_none()
            || group
                .serving
                .as_ref()
                .is_some_and(|authority| group.before.peers.contains_key(authority))))
    .then_some(participant)
}

pub(crate) fn independent_compensation_at(
    record: &EstateRecord,
    index: usize,
) -> Option<&Participant> {
    let participant = next_compensation_at(record, index)?;
    (record.participants.first()?.sync.is_some()
        && participant.sync.is_none()
        && participant.traffic.is_none())
    .then_some(participant)
}

fn next_compensation_at(record: &EstateRecord, index: usize) -> Option<&Participant> {
    let compensation = record.compensation.as_ref()?;
    let (refused, later) = record
        .participants
        .get(compensation.refused_participant..)?
        .split_first()?;
    let before = record
        .participants
        .get(..compensation.refused_participant)?;
    let next = before
        .iter()
        .rposition(|participant| participant.phase == Phase::Switched)?;
    let participant = before.get(index)?;
    (record.state == EstateState::Decided
        && record.decision.is_some()
        && record.policy == ReleasePolicy::Revert
        && refused.phase == Phase::Refused
        && later.iter().all(|other| other.phase == Phase::Aborted)
        && next == index
        && before
            .iter()
            .all(|other| matches!(other.phase, Phase::Switched | Phase::Reverted)))
    .then_some(participant)
}

/// Refuses a device operation overlapping another estate's group reservation.
///
/// # Errors
/// The problem of the journal or a conflicting reservation.
pub fn check_reserved(
    store: &dyn Store,
    authority: &str,
    caller: Option<(&str, &str)>,
) -> Result<(), Problem> {
    check_reservations(store, authority, |record, index, participant| {
        caller.is_some_and(|(estate, run)| {
            estate == record.id
                && participant.authority == authority
                && (approved_inverse(record, index) == Some(run)
                    || participant.sync.is_some()
                        && (run == run_id(&participant.request_id)
                            || approved_retry(record, participant) == Some(run)))
        })
    })
}

fn approved_retry<'a>(record: &EstateRecord, participant: &'a Participant) -> Option<&'a str> {
    let retry = participant.retries.last()?;
    (record.state == EstateState::Decided
        && record.decision.is_some()
        && record.policy == ReleasePolicy::Retry
        && participant.retry_intent.is_some()
        && *retry == run_id(&format!("{}/retry", participant.request_id)))
    .then_some(retry.as_str())
}

pub(crate) fn approved_inverse(record: &EstateRecord, index: usize) -> Option<&str> {
    let group = group_compensation_at(record, index)
        .or_else(|| independent_compensation_at(record, index))?;
    let source = group.run.as_deref()?;
    let inverse = group.revert.as_deref()?;
    (inverse == run_id(&format!("revert-{source}"))).then_some(inverse)
}

pub(crate) fn check_sync_reserved(
    store: &dyn Store,
    authority: &str,
    estate: Option<&str>,
) -> Result<(), Problem> {
    check_reservations(store, authority, |record, _, _| {
        estate == Some(record.id.as_str())
    })
}

fn check_reservations(
    store: &dyn Store,
    authority: &str,
    allowed: impl Fn(&EstateRecord, usize, &Participant) -> bool,
) -> Result<(), Problem> {
    for record in store
        .estates()?
        .into_iter()
        .filter(|record| !record.state.is_final())
    {
        for (index, participant) in record.participants.iter().enumerate() {
            let group_peer = participant
                .sync
                .as_ref()
                .is_some_and(|sync| sync.before.peers.contains_key(authority));
            let independent_undo = participant.authority == authority
                && participant.sync.is_none()
                && participant.traffic.is_none()
                && matches!(participant.phase, Phase::Switched | Phase::Reverted)
                && record
                    .compensation
                    .as_ref()
                    .is_some_and(|choice| index < choice.refused_participant);
            if (group_peer || independent_undo) && !allowed(&record, index, participant) {
                return Err(held(&record.id));
            }
        }
    }
    Ok(())
}

pub(crate) fn held(id: &str) -> Problem {
    Problem::new(
        Class::Conflict,
        "bigip.lock.held",
        format!("run {id} still holds a conflicting footprint"),
    )
    .operation("execution.gate")
}

/// Takes every device gate needed to publish a group reservation. While
/// held, peers cannot start an executor effect in the same journal.
///
/// # Errors
/// The journal cannot exclude a peer, or a peer has an unsettled effect.
pub fn reserve_groups(
    store: &dyn Store,
    call: &Call,
    record: &EstateRecord,
) -> Result<Vec<Box<dyn Send>>, Problem> {
    let authorities = record
        .participants
        .iter()
        .filter_map(|participant| participant.sync.as_ref())
        .flat_map(|group| group.before.peers.keys())
        .collect::<BTreeSet<_>>();
    let mut guards = Vec::new();
    for authority in &authorities {
        let guard = store
            .execution_lock(call, authority, None)?
            .ok_or_else(no_group_lock)?;
        guards.push(guard);
        check_reserved(store, authority, None)?;
        config_sync::check_pending(store, authority)?;
    }
    if !authorities.is_empty() {
        for run in store.all()? {
            if authorities.contains(&run.authority) && unsettled_effect(&run) {
                return Err(held(&run.id));
            }
        }
    }
    Ok(guards)
}

pub(crate) fn no_group_lock() -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.journal.estate",
        "the journal cannot exclude other ConfigSync participants",
    )
}

/// Verifies that an estate still owns this exact handoff before permitting
/// its matching journalled manual push.
///
/// # Errors
/// The request does not match the estate's recorded pending writer revision.
pub fn check_handoff(
    store: &dyn Store,
    estate_id: &str,
    request_id: &str,
    intent: &bigip_adaptor::baseline::ha::GroupSync,
) -> Result<String, Problem> {
    let record = store
        .get_estate(estate_id)?
        .filter(|record| record.state == EstateState::Decided && record.decision.is_some());
    if let Some(record) = record {
        for (index, participant) in record.participants.iter().enumerate() {
            if participant.authority != intent.writer {
                continue;
            }
            if record.compensation.is_some() {
                if let Some(inverse) = approved_inverse(&record, index)
                    && let Some(source) = participant.run.as_deref()
                    && request_id == sync_request(&format!("revert-{source}"))
                    && participant
                        .revert_sync
                        .as_ref()
                        .is_some_and(|group| matches_handoff(group, intent))
                {
                    return Ok(inverse.to_owned());
                }
            } else if request_id == sync_request(&participant.request_id)
                && participant
                    .sync
                    .as_ref()
                    .is_some_and(|group| matches_handoff(group, intent))
            {
                let run = if participant.retries.is_empty() {
                    participant
                        .run
                        .as_deref()
                        .filter(|run| *run == run_id(&participant.request_id))
                } else {
                    approved_retry(&record, participant)
                };
                if let Some(run) = run {
                    return Ok(run.to_owned());
                }
            }
        }
    }
    Err(Problem::new(
        Class::Integrity,
        "bigip.estate.run",
        "the ConfigSync request does not match the estate's recorded writer revision",
    ))
}

fn matches_handoff(
    group: &SyncParticipant,
    intent: &bigip_adaptor::baseline::ha::GroupSync,
) -> bool {
    group.before.group == intent.target.group
        && group.before.peers == intent.target.peers
        && group.before.expected == intent.previous
        && group.expected.as_ref() == Some(&intent.target.expected)
}

/// Stable `ConfigSync` request identity for a writer participant.
#[must_use]
pub fn sync_request(writer_request: &str) -> String {
    format!("{writer_request}/config-sync")
}

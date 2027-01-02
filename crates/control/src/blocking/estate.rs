// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The coordinator of an estate transaction (layers.md "Two phases with a
//! durable decision"): each participant prepares in parallel, the journal
//! records the decision `commit`, then each participant switches in the
//! order of the release. A participant that refuses after the decision
//! goes to the release policy. A coordinator that restarts takes the run
//! with a higher epoch: without a decision it aborts every participant;
//! with one it resolves each switch and continues.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use bigip_adaptor::baseline::ha::{Convergence, GroupAudit, GroupKind, GroupSync};
use bigip_adaptor::port::Unit;
use bigip_adaptor::{Read, View};
use bigip_application::association::{self, Lookup, Report, Resolver};
use bigip_call::{Call, Class, Error, Problem, RunRef};
use bigip_execution::RunState;
use bigip_execution::estate::{
    Closure, Compensation, EstateRecord, EstateState, Phase, ReleasePolicy, ReleaseStage,
    RetryIntent, SyncParticipant, reserve_groups, sync_request,
};

use super::{
    Adaptor, CommitOutcome, Device, Estate, EstateTransaction, Irreversible, Place, Prepared,
    outcome_of,
};

impl Estate {
    /// Looks up read-only associations for a workload or an exact object.
    /// The resolver supplies evidence only for authorities in this estate.
    ///
    /// # Errors
    /// The estate does not contain an authority, the provider failed, or its
    /// evidence is invalid or out of scope.
    pub fn workload_associations(
        &self,
        call: &Call,
        lookup: Lookup,
        resolver: &dyn Resolver,
    ) -> Result<Report, Error> {
        call.check()?;
        self.check_association_target(&lookup)?;
        let report = association::lookup(call, resolver, lookup)?;
        self.check_association_report(call, &report)?;
        Ok(report)
    }

    pub(crate) fn check_association_target(&self, lookup: &Lookup) -> Result<(), Error> {
        if let Lookup::Object(object) = lookup {
            self.adaptor().device(&object.authority)?;
        }
        Ok(())
    }

    pub(crate) fn check_association_report(
        &self,
        call: &Call,
        report: &Report,
    ) -> Result<(), Error> {
        let authorities: BTreeSet<_> = report
            .associations()
            .map(|(_, association)| association.object.authority.as_str())
            .collect();
        for authority in authorities {
            call.check()?;
            self.adaptor().device(authority)?;
        }
        Ok(call.check()?)
    }
}

/// A checked estate preview and its prior group evidence.
#[derive(Debug)]
pub struct EstatePreview {
    /// Device plans in switch order.
    pub participants: Vec<(String, bigip_adaptor::Preview)>,
    /// Verified group evidence keyed by writer.
    pub config_sync: Vec<(String, Convergence)>,
}

/// The code of a stage that ended with a refusal after its decision.
const STAGE_PARTIAL: &str = "bigip.estate.partial";
const NOTHING_LEFT: &str = "no device keeps the change";

/// The status of an estate transaction, from the journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EstateStatus {
    /// The ID.
    pub id: String,
    /// The state.
    pub state: EstateState,
    /// The epoch of the coordinator.
    pub epoch: u64,
    /// True once the decision `commit` is recorded.
    pub decided: bool,
    /// The approved native workload plan digest, when a host supplied one.
    pub workload_approval: Option<String>,
    /// Each participant, in the order of the release, with its phase: the
    /// authority of a device, or `traffic:<path>` for the traffic switch of
    /// a serving path, which is last.
    pub participants: Vec<(String, Phase)>,
    /// Configuration-sync reservations and their most recent peer evidence.
    pub sync_groups: std::collections::BTreeMap<String, SyncParticipant>,

    /// The shares of traffic that the stage gives, for a stage of a release.
    pub release_stage: Option<ReleaseStage>,
    /// The first failure: the authority, the code and the message. When a stage
    /// ends and a device keeps a change, the message also names that device,
    /// with the objects that changed before the switch. A stage that was stopped
    /// without a failure has its own name here in place of an authority.
    pub first_failure: Option<(String, String, String)>,
    /// The person who ended the stage with [`Estate::close`].
    pub closed: Option<Closure>,
}

impl From<&EstateRecord> for EstateStatus {
    fn from(record: &EstateRecord) -> Self {
        Self {
            id: record.id.clone(),
            state: record.state,
            epoch: record.epoch,
            decided: record.decision.is_some(),
            workload_approval: record.workload_approval.clone(),
            participants: record
                .participants
                .iter()
                .map(|p| (p.label(), p.phase))
                .collect(),
            sync_groups: record
                .participants
                .iter()
                .filter_map(|participant| Some((participant.label(), participant.sync.clone()?)))
                .collect(),
            release_stage: record.release_stage.clone(),
            first_failure: record.first_failure.clone(),
            closed: record.closed.clone(),
        }
    }
}

/// Prepares at most `parallel` participants at the same time, or one after the
/// other if a source runs on the thread of the caller.
fn prepare_each(
    transactions: &mut [super::Transaction],
    deferred: &[bool],
    require_deferred: bool,
    parallel: usize,
    call: &Call,
    estate: &str,
    admitted: impl Fn(usize, &RunRef) -> Result<(), Error> + Sync,
) -> Vec<Result<Option<Prepared>, Error>> {
    let prepare = |(index, tx): (usize, &mut super::Transaction)| {
        if deferred[index] {
            match admit_deferred(tx, call, estate) {
                Ok(run) => {
                    admitted(index, &run)?;
                    return Ok(None);
                }
                Err(error)
                    if !require_deferred && error.problem().code == "bigip.qualify.capability" => {}
                Err(error) => return Err(error),
            }
        }
        tx.prepare_with_admission(call, Some(estate), |run| admitted(index, run))
            .map(Some)
    };
    if transactions
        .iter()
        .any(|tx| tx.device.place() == Place::Caller)
    {
        return transactions.iter_mut().enumerate().map(prepare).collect();
    }
    let parallel = parallel.min(deferred.len());
    each(transactions.iter_mut().enumerate(), parallel, prepare)
}

/// Does the work for each item, with at most `parallel` at the same time. A
/// panic is the error of its item only.
fn each<T: Send, R: Send>(
    items: impl ExactSizeIterator<Item = T> + Send,
    parallel: usize,
    work: impl Fn(T) -> Result<R, Error> + Sync,
) -> Vec<Result<R, Error>> {
    if parallel <= 1 || cfg!(target_family = "wasm") {
        return items.map(work).collect();
    }
    let mut results: Vec<_> = (0..items.len()).map(|_| None).collect();
    let left = Mutex::new(items.zip(&mut results));
    let next = || left.lock().unwrap_or_else(PoisonError::into_inner).next();
    std::thread::scope(|scope| {
        for _ in 0..parallel {
            scope.spawn(|| {
                while let Some((item, result)) = next() {
                    *result = catch_unwind(AssertUnwindSafe(|| work(item))).ok();
                }
            });
        }
    });
    results
        .into_iter()
        .map(|result| {
            result.unwrap_or_else(|| {
                Err(Problem::new(
                    Class::Internal,
                    "bigip.estate.panic",
                    "the work for a device panicked",
                )
                .into())
            })
        })
        .collect()
}

fn record_retry_intents<'a>(
    record: &mut EstateRecord,
    transactions: impl Iterator<Item = &'a super::Transaction>,
    call: &Call,
) {
    if record.policy != ReleasePolicy::Retry {
        return;
    }
    for (participant, tx) in record.participants.iter_mut().zip(transactions) {
        let mut draft = tx.stored();
        draft["request_id"] = serde_json::json!(format!("{}/retry", tx.request_id));
        participant.retry_intent = Some(RetryIntent {
            draft,
            ordered: tx.ordered,
            accept_irreversible: tx.irreversible == Irreversible::Accept,
            forbid_irreversible: tx.call_for(call).forbids_irreversible(),
            hold_limit: tx.hold_limit,
            settings: reviewed_settings(tx, tx.preview().units_for_execution()),
        });
    }
}

fn reviewed_settings(tx: &super::Transaction, units: &[Unit]) -> BTreeMap<String, String> {
    let view = tx.baseline.as_ref();
    view.map_or_else(BTreeMap::new, |view| {
        bigip_adaptor::reviewed::settings(view, units, &tx.edits)
    })
}

/// Plans a second try from what the device has now, if the settings and the plan
/// are still as reviewed. The first try gives an object, such as an LTM policy, a
/// new revision, so the stored units do not fit any more.
///
/// # Errors
/// `stale` with the objects that another writer changed.
fn replan(
    tx: &mut super::Transaction,
    intent: &RetryIntent,
    first: Option<&bigip_execution::RunRecord>,
    call: &Call,
) -> Result<(), Error> {
    if intent.settings.is_empty() {
        return Ok(());
    }
    let Some(reviewed) = tx.approved.take() else {
        return Ok(());
    };
    tx.load(call)?;
    let preview = tx.preview();
    if !preview.is_ready() {
        // The qualification gives the blocker.
        return Ok(());
    }
    let fresh = preview.units_for_execution();
    let changed = bigip_adaptor::reviewed::changed(&intent.settings, &reviewed_settings(tx, fresh));
    let units = first.map_or(&[][..], |run| run.units.get(..run.done).unwrap_or_default());
    let done = units
        .iter()
        .map(Unit::from_json)
        .collect::<Result<Vec<_>, _>>()?;
    // The copies are new, and the plan shows each field that the first try set in
    // place and that is different now. A draft leaves its owner as it was.
    let in_place = done
        .iter()
        .filter(|unit| bigip_adaptor::copy::made_draft(unit).is_none());
    let own: BTreeSet<String> = reviewed
        .iter()
        .chain(fresh)
        .filter_map(bigip_adaptor::copy::staged)
        .map(|(_, copy)| copy)
        .chain(in_place.flat_map(Unit::each).map(|unit| unit.key.clone()))
        .map(|key| key.to_string())
        .collect();
    let changed: Vec<_> = changed
        .into_iter()
        .filter(|key| !own.contains(key))
        .collect();
    let what = if !changed.is_empty() {
        format!(
            "another writer changed {} after the review",
            changed.join(", ")
        )
    } else if !bigip_adaptor::reviewed::is_rest(fresh, &reviewed, &done) {
        "the device needs other steps than the reviewed ones".into()
    } else {
        return Ok(());
    };
    Err(Problem::new(Class::Stale, "bigip.preview.changed", what)
        .device(&tx.device.authority)
        .into())
}

fn admit_deferred(tx: &mut super::Transaction, call: &Call, estate: &str) -> Result<RunRef, Error> {
    let preview = tx.qualify(call)?;
    preview.admit_ordered(tx.ordered)?;
    preview.admit_irreversible(tx.irreversible == Irreversible::Accept, &tx.call_for(call))?;
    tx.device.adaptor.with_executor(&tx.device.authority, |e| {
        Ok(e.audit(tx.audit)
            .for_owner(tx.owner.as_deref())
            .for_estate(Some(estate))
            .admit_deferred_group_switch(call, &tx.request_id, &preview, &tx.edits)?)
    })
}

/// Every participant prepared and validated, with no decision yet. A drop
/// of the handle before `commit` leaves the run without a decision, and
/// the next recovery aborts it.
#[derive(Debug)]
pub struct PreparedEstate {
    adaptor: Adaptor,
    record: EstateRecord,
    prepared: Vec<Prepared>,
}

impl EstateTransaction {
    /// Sets the release policy: what the coordinator does when a
    /// participant refuses after the decision. The default is `revert`.
    pub fn policy(&mut self, policy: ReleasePolicy) -> &mut Self {
        self.policy = policy;
        self
    }

    /// The release policy.
    #[must_use]
    pub fn release_policy(&self) -> ReleasePolicy {
        self.policy
    }

    /// Treats the writer and its peers as one device-group participant.
    /// The group must share the reviewed prior revision before prepare.
    /// Accept the possible receiving save when attaching the group.
    /// Group revert requires a qualified direct writer and inverse route.
    ///
    /// # Errors
    /// The stage contains an overlapping participant or the save was refused.
    pub fn sync_group(
        &mut self,
        writer: &str,
        before: GroupAudit,
        traffic_group: Option<String>,
        accept_receiving_save: bool,
    ) -> Result<(), Error> {
        if !accept_receiving_save {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.irreversible",
                "the receiving ConfigSync peers can save their configuration",
            )
            .into());
        }
        let writers = self
            .stage
            .devices
            .iter()
            .filter(|authority| authority.as_str() == writer)
            .count();
        if writers != 1
            || !before.peers.contains_key(writer)
            || self.sync_groups.contains_key(writer)
            || self
                .stage
                .devices
                .iter()
                .any(|a| a != writer && before.peers.contains_key(a))
            || self
                .estate
                .paths
                .iter()
                .any(|path| before.peers.contains_key(&path.dns))
            || self.sync_groups.values().any(|group| {
                group
                    .before
                    .peers
                    .keys()
                    .any(|a| before.peers.contains_key(a))
            })
        {
            return Err(Problem::new(
                Class::Invalid, "bigip.estate.violations",
                "a ConfigSync group needs one designated writer and no overlapping device or DNS participant",
            ).into());
        }
        self.sync_groups.insert(
            writer.into(),
            SyncParticipant {
                before,
                traffic_group,
                expected: None,
                evidence: None,
                serving: None,
            },
        );
        Ok(())
    }

    fn workload_binding(&self) -> Result<Option<String>, Error> {
        let Some(scope) = &self.workload_scope else {
            return Ok(None);
        };
        let participants = self
            .transactions
            .iter()
            .map(|tx| {
                tx.check_typed_intent()?;
                let intent = tx.typed_intent.as_deref().ok_or_else(|| {
                    Problem::new(
                        Class::Invalid,
                        "bigip.estate.violations",
                        "a scoped workload stage requires typed participant drafts",
                    )
                })?;
                Ok::<_, Problem>(serde_json::json!([
                    tx.device.authority,
                    intent,
                    tx.ordered,
                    tx.irreversible == Irreversible::Accept
                ]))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let paths = self
            .estate
            .paths
            .iter()
            .map(|path| {
                let cohorts = path.cohorts.each_ref().map(|cohort| {
                serde_json::json!({"pool": cohort.pool, "listeners": cohort.listeners})
            });
                serde_json::json!({
                    "name": path.name, "dns": path.dns, "wide_ip": path.wide_ip, "cohorts": cohorts,
                })
            })
            .collect::<Vec<_>>();
        Ok(Some(bigip_adaptor::stored_digest(&serde_json::json!({
            "scope": scope, "policy": self.policy, "participants": participants,
            "paths": paths, "sync_groups": self.sync_groups,
        }))))
    }

    /// Binds the stage identity and workload scope to the ordered participant previews.
    ///
    /// # Errors
    /// The stage is unscoped, the previews are out of order or the workload draft changed.
    pub fn workload_approval(
        &self,
        previews: &[(String, bigip_adaptor::Preview)],
    ) -> Result<String, Error> {
        let binding = self.workload_binding()?.ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                "approval requires a scoped workload",
            )
        })?;
        if !self
            .stage
            .devices
            .iter()
            .eq(previews.iter().map(|(authority, _)| authority))
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                "the reviewed previews do not match the stage's ordered participants",
            )
            .into());
        }
        let plans = previews
            .iter()
            .map(|(authority, preview)| (authority, preview.digest()))
            .collect::<Vec<_>>();
        Ok(bigip_adaptor::stored_digest(&serde_json::json!({
            "stage": self.id(), "binding": binding, "participants": plans,
        })))
    }

    fn check_workload_record(&self, record: &EstateRecord) -> Result<(), Error> {
        let binding = self.workload_binding()?;
        if binding.is_none() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                "stage lookup requires a scoped workload draft",
            )
            .into());
        }
        if record.release != self.release
            || record.stage != self.stage.name
            || record.workload_binding != binding
        {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.request.reused",
                "the estate stage is bound to another workload or management scope",
            )
            .into());
        }
        Ok(())
    }

    /// Reads the matching scoped workload stage without recovering it.
    ///
    /// # Errors
    /// The problem of the journal or a different intent for this stage.
    pub fn workload_status(&self) -> Result<Option<EstateStatus>, Error> {
        self.estate
            .adaptor
            .0
            .store
            .get_estate(&self.id())?
            .map(|record| {
                self.check_workload_record(&record)?;
                Ok(EstateStatus::from(&record))
            })
            .transpose()
    }

    /// Recovers only this scoped workload stage under its journal lock.
    ///
    /// # Errors
    /// The problem of the journal, a mismatched intent, or a recovery failure.
    pub fn recover_workload(&self, call: &Call) -> Result<Option<EstateStatus>, Error> {
        let store = &self.estate.adaptor.0.store;
        let id = self.id();
        let _coordinator = store.estate_lock(call, &id)?;
        let Some(mut record) = store.get_estate(&id)? else {
            return Ok(None);
        };
        self.check_workload_record(&record)?;
        self.estate.recover_record(call, &mut record)?;
        Ok(Some(EstateStatus::from(&record)))
    }

    /// Reads the prior revision of every group in the stage before preparing.
    ///
    /// # Errors
    /// A peer did not verify the reviewed revision or the manual group policy.
    pub fn preview_sync_groups(&self, call: &Call) -> Result<Vec<(String, Convergence)>, Error> {
        self.sync_groups
            .iter()
            .map(|(authority, group)| {
                review_group_start(&self.estate, call, authority, group)
                    .map(|evidence| (authority.clone(), evidence))
            })
            .collect()
    }

    /// Prepares the participants in parallel, up to the limit of
    /// [`Estate::parallel`]: stage, apply the copies, take
    /// the locks and validate the switch. A failure aborts every
    /// participant, with no effect on traffic.
    ///
    /// # Errors
    /// The error of the first participant that failed, after the abort of
    /// the others; `invalid` for a rule of the estate; `conflict` for a
    /// release and stage that ran before.
    pub fn prepare(&mut self, call: &Call) -> Result<PreparedEstate, Error> {
        self.prepare_reviewed(call, None)
    }

    /// Checks a host-approved workload stage before any participant can prepare.
    /// Each participant then qualifies against its reviewed units again before admission.
    ///
    /// # Errors
    /// The workload approval is stale or a stage precondition fails.
    pub fn prepare_approved_workload(
        &mut self,
        call: &Call,
        approval: &str,
    ) -> Result<PreparedEstate, Error> {
        self.prepare_reviewed(call, Some(approval))
    }

    fn prepare_reviewed(
        &mut self,
        call: &Call,
        approval: Option<&str>,
    ) -> Result<PreparedEstate, Error> {
        self.check_sync_drafts(call)?;
        let workload_binding = self.workload_binding()?;
        let previews = self.preflight(call, approval)?;
        self.check_allocations(call)?;
        let traffic = self.plan_traffic(call, &previews)?;
        let adaptor = self.estate.adaptor.clone();
        let store = Arc::clone(&adaptor.0.store);
        let participants = self
            .transactions
            .iter()
            .chain(traffic.iter().map(|(_, tx)| tx))
            .map(|tx| (tx.device.authority.clone(), tx.request_id.clone()))
            .collect::<Vec<_>>();
        let mut record =
            EstateRecord::new(&self.release, &self.stage.name, self.policy, &participants);
        record.workload_binding = workload_binding;
        record.workload_approval = approval.map(str::to_owned);
        record.allocations.clone_from(&self.allocations);
        record.release_stage = self.controlled.as_ref().map(|c| c.record.clone());
        for participant in &mut record.participants[..self.transactions.len()] {
            participant.sync = self.sync_groups.get(&participant.authority).cloned();
        }
        for (participant, (path, _)) in record.participants[self.transactions.len()..]
            .iter_mut()
            .zip(&traffic)
        {
            participant.traffic = Some(path.clone());
        }
        let grouped_revert = self.qualify_grouped_revert(call, &record, &previews, &traffic)?;
        record_retry_intents(
            &mut record,
            self.transactions
                .iter()
                .chain(traffic.iter().map(|(_, tx)| tx)),
            call,
        );
        let _coordinator = self.admit_stage(call, &record)?;
        self.transactions
            .extend(traffic.into_iter().map(|(_, tx)| tx));
        let deferred = self.deferred_participants(&record, grouped_revert);
        let results = {
            // Recovery needs the run IDs even if the process stops while
            // a participant has outstanding staging or lock operations.
            let estate_id = record.id.clone();
            let preparing = Mutex::new(&mut record);
            prepare_each(
                &mut self.transactions,
                &deferred,
                grouped_revert,
                self.estate.parallel,
                call,
                &estate_id,
                |index, run| {
                    let mut record = preparing.lock().unwrap_or_else(PoisonError::into_inner);
                    record.participants[index].run = Some(run.0.clone());
                    store.put_estate(&record)?;
                    Ok(())
                },
            )
        };
        let mut prepared = Vec::new();
        let mut failure: Option<Error> = None;
        for (participant, result) in record.participants.iter_mut().zip(results) {
            match result {
                Ok(handle) => {
                    participant.phase = Phase::Prepared;
                    prepared.extend(handle);
                }
                Err(error) => {
                    if failure.is_none() {
                        let problem = error.problem();
                        record.first_failure = Some((
                            participant.label(),
                            problem.code.clone(),
                            problem.explained(),
                        ));
                        failure = Some(error);
                    }
                }
            }
        }
        if let Some(error) = failure {
            drop(prepared);
            // An uncertain prepare retains the group reservation until its
            // native effects can be resolved and the prepared run stopped.
            return Err(match abort(&adaptor, &mut record, None) {
                Ok(left) => with_left(error, left),
                Err(pending @ Error::InDoubt(_)) => {
                    let why = pending.problem().explained();
                    let left = format!("the abort is not complete, call recover(): {why}");
                    with_left(error, Some(left))
                }
                Err(abort_error) => abort_error,
            });
        }
        record.state = EstateState::Prepared;
        store.put_estate(&record)?;
        Ok(PreparedEstate {
            adaptor,
            record,
            prepared,
        })
    }

    fn deferred_participants(&self, record: &EstateRecord, grouped_revert: bool) -> Vec<bool> {
        record
            .participants
            .iter()
            .zip(&self.transactions)
            .map(|(participant, tx)| {
                participant.sync.is_some()
                    && (grouped_revert
                        || self.policy == ReleasePolicy::Retry
                            && bigip_execution::has_deferred_group_route(&tx.preview()))
            })
            .collect()
    }

    fn qualify_grouped_revert(
        &self,
        call: &Call,
        record: &EstateRecord,
        previews: &[(String, bigip_adaptor::Preview)],
        traffic: &[(String, super::Transaction)],
    ) -> Result<bool, Error> {
        if record.policy != ReleasePolicy::Revert || self.sync_groups.is_empty() {
            return Ok(false);
        }
        let ([writer, later @ ..], Some((authority, preview))) =
            (record.participants.as_slice(), previews.first())
        else {
            return Err(revert_topology());
        };
        if writer.sync.is_none()
            || later.is_empty()
            || later.iter().any(|participant| participant.sync.is_some())
            || authority != &writer.authority
        {
            return Err(revert_topology());
        }
        if later.len() > 1 {
            for (_, preview) in &previews[1..] {
                check_compensation_tail(preview)?;
            }
            for (_, tx) in traffic {
                check_compensation_tail(&tx.preview())?;
            }
        }
        self.estate.adaptor.with_executor(authority, |executor| {
            executor.qualify_deferred_group_revert(call, preview)?;
            Ok(())
        })?;
        Ok(true)
    }

    fn preflight(
        &mut self,
        call: &Call,
        approval: Option<&str>,
    ) -> Result<Vec<(String, bigip_adaptor::Preview)>, Error> {
        let previews = self.preview(call)?;
        if let Some(approval) = approval
            && self.workload_approval(&previews)? != approval
        {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the workload stage changed after the approved preview",
            )
            .into());
        }
        // A blocker, or a step without an inverse, on any device refuses the
        // stage before the first device prepares.
        for (tx, (_, preview)) in self.transactions.iter().zip(&previews) {
            if let Some(blocker) = preview.blockers.first() {
                return Err(blocker.clone().into());
            }
            preview.admit_ordered(tx.ordered)?;
            preview
                .admit_irreversible(tx.irreversible == Irreversible::Accept, &tx.call_for(call))?;
        }
        if approval.is_some() {
            for (tx, (_, preview)) in self.transactions.iter_mut().zip(&previews) {
                tx.approved = Some(preview.units_for_execution().to_vec());
            }
        }
        Ok(previews)
    }

    fn check_sync_drafts(&self, call: &Call) -> Result<(), Error> {
        if !self.sync_groups.is_empty() && call.forbids_irreversible() {
            return Err(sync_save_refused());
        }
        if self.sync_groups.keys().any(|authority| {
            !self
                .transactions
                .iter()
                .any(|tx| &tx.device.authority == authority)
        }) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                "a ConfigSync writer lacks a stage draft",
            )
            .into());
        }
        Ok(())
    }

    fn admit_stage(
        &self,
        call: &Call,
        record: &EstateRecord,
    ) -> Result<Option<Box<dyn Send>>, Error> {
        let store = self.estate.adaptor.0.store.as_ref();
        let coordinator = store.estate_lock(call, &record.id)?;
        if !self.sync_groups.is_empty() && (!store.durable() || coordinator.is_none()) {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.journal.estate",
                "ConfigSync stages need a durable journal with coordinator locks",
            )
            .into());
        }
        if let Some(earlier) = store.get_estate(&record.id)? {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.estate.exists",
                format!(
                    "{} of {} ran before as {}, which is {}",
                    self.stage.name,
                    self.release,
                    earlier.id,
                    earlier.state.as_str()
                ),
            )
            .into());
        }
        let _reservation = reserve_groups(store, call, record)?;
        self.preview_sync_groups(call)?;
        for (writer, group) in &self.sync_groups {
            super::config_sync::qualify_group(&self.estate, call, writer, &group.before)?;
        }
        store.put_estate(record)?;
        Ok(coordinator)
    }

    /// Prepares each participant, records the decision, and switches each
    /// participant in the order of the release.
    ///
    /// # Errors
    /// As [`Self::prepare`] and [`PreparedEstate::commit`].
    pub fn commit(&mut self, call: &Call) -> Result<Vec<(String, CommitOutcome)>, Error> {
        self.prepare(call)?.commit(call)
    }
}

impl PreparedEstate {
    pub(crate) fn runs_on_caller(&self) -> bool {
        self.record.participants.iter().any(|participant| {
            self.adaptor.place(&participant.authority) == Place::Caller
                || participant.sync.as_ref().is_some_and(|group| {
                    group
                        .before
                        .peers
                        .keys()
                        .any(|peer| self.adaptor.place(peer) == Place::Caller)
                })
        })
    }

    /// The ID of the estate transaction in the journal.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.record.id
    }

    /// The status, from this handle.
    #[must_use]
    pub fn status(&self) -> EstateStatus {
        EstateStatus::from(&self.record)
    }

    /// Checks that each participant still holds its locks, records the
    /// decision `commit`, and switches each participant in the order of
    /// the release. After the decision, a participant that refuses goes to
    /// the release policy, and the deadline and the cancellation of `call` no
    /// longer stop the stage.
    ///
    /// # Errors
    /// `conflict` when a participant lost a lock before the decision, after
    /// the abort of every participant; `in-doubt` with the run of a switch
    /// that was possibly applied (a recovery resolves it); `partial` with
    /// the outcome of each participant when one refused after the decision.
    pub fn commit(mut self, call: &Call) -> Result<Vec<(String, CommitOutcome)>, Error> {
        if self
            .record
            .participants
            .iter()
            .any(|participant| participant.sync.is_some())
            && call.forbids_irreversible()
        {
            return Err(sync_save_refused());
        }
        let store = Arc::clone(&self.adaptor.0.store);
        let _coordinator = store.estate_lock(call, &self.record.id)?;
        self.check_prepared(store.as_ref())?;
        // Before the decision, each lock must still be held, with its token.
        let mut lost = None;
        for handle in &self.prepared {
            let run = handle.run();
            let held = self.adaptor.with_executor(&run.authority, |e| {
                let record = e.for_estate(Some(&self.record.id)).keep(call, &run.id)?;
                Ok(record.state == RunState::Prepared && record.holds_each_lock())
            })?;
            if !held && lost.is_none() {
                lost = Some(run.authority.clone());
            }
        }
        if let Some(authority) = lost {
            let message = format!("{authority} lost a lock before the decision");
            self.record
                .failed(&authority, "bigip.estate.lock-lost", &message);
            self.prepared.clear();
            let left = abort(&self.adaptor, &mut self.record, None)?;
            let lost = Problem::new(Class::Conflict, "bigip.estate.lock-lost", message);
            return Err(with_left(lost.into(), left));
        }
        self.review_group_decision(call)?;
        self.commit_allocations(call)?;
        // The commit point of the estate.
        self.record.decision = Some(super::now_seconds());
        self.record.state = EstateState::Decided;
        store.put_estate(&self.record)?;
        // The keepers stop: each switch gives up its locks in its own
        // transaction.
        for handle in &mut self.prepared {
            handle.stop_keeper();
        }
        switch_all(&self.adaptor, &mut self.record, call)
    }

    fn review_group_decision(&mut self, call: &Call) -> Result<(), Error> {
        if self.record.policy == ReleasePolicy::Hold {
            return Ok(());
        }
        let estate = Estate::new(self.adaptor.clone(), vec![]);
        for participant in &self.record.participants {
            if let Some(group) = &participant.sync
                && let Err(error) = review_group_start(&estate, call, &participant.authority, group)
            {
                let label = participant.label();
                let problem = error.problem();
                self.record
                    .failed(&label, &problem.code, &problem.explained());
                self.prepared.clear();
                let left = abort(&self.adaptor, &mut self.record, None)?;
                return Err(with_left(error, left));
            }
        }
        Ok(())
    }

    /// Keeps the reservations of the stage. Without them, no participant
    /// switches.
    fn commit_allocations(&mut self, call: &Call) -> Result<(), Error> {
        let kept = self
            .adaptor
            .commit_allocations(call, &self.record.allocations);
        if let Err(error) = kept {
            let problem = error.problem();
            self.record
                .failed("allocation", &problem.code, &problem.explained());
            self.prepared.clear();
            let left = abort(&self.adaptor, &mut self.record, None)?;
            return Err(with_left(error, left));
        }
        Ok(())
    }

    /// Aborts before the decision: each participant removes what it staged
    /// and gives up its locks. With the policy `revert`, it also undoes what it
    /// changed in place. The first failure of the status names each device that
    /// keeps such a change, with its objects.
    ///
    /// # Errors
    /// The problem of the journal, or `in-doubt` for an undo without a known
    /// result: [`Estate::recover`] goes on with it.
    pub fn stop(mut self) -> Result<EstateStatus, Error> {
        let store = Arc::clone(&self.adaptor.0.store);
        let _coordinator = store.estate_lock(&Call::new(), &self.record.id)?;
        self.check_prepared(store.as_ref())?;
        self.prepared.clear();
        abort(&self.adaptor, &mut self.record, None)?;
        Ok(EstateStatus::from(&self.record))
    }

    fn check_prepared(&self, store: &dyn bigip_execution::Store) -> Result<(), Error> {
        if store.get_estate(&self.record.id)?.is_none_or(|record| {
            record.state != EstateState::Prepared || record.epoch != self.record.epoch
        }) {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.estate.lock-lost",
                "the prepared estate is no longer held by this coordinator",
            )
            .into());
        }
        Ok(())
    }
}

impl Estate {
    /// Loads the same read from every device of the estate, some at the same
    /// time. Each device has its own result, so one that does not answer hides
    /// no other. As with [`super::Device::load`], a view can have an answer that
    /// a cache kept.
    #[must_use]
    pub fn load(
        &self,
        call: &Call,
        read: impl Into<Read>,
    ) -> BTreeMap<String, Result<View, Error>> {
        self.load_kept(call, read, Duration::MAX)
    }

    /// As [`Self::load`], and each device answers. The caches keep the answers.
    #[must_use]
    pub fn load_fresh(
        &self,
        call: &Call,
        read: impl Into<Read>,
    ) -> BTreeMap<String, Result<View, Error>> {
        self.load_kept(call, read, Duration::ZERO)
    }

    /// As [`Self::load`], with answers that are less than `max_age` old.
    #[must_use]
    pub fn load_kept(
        &self,
        call: &Call,
        read: impl Into<Read>,
        max_age: Duration,
    ) -> BTreeMap<String, Result<View, Error>> {
        let read = read.into();
        let devices = self.adaptor.devices();
        let load = |device: &Device| device.load_kept(call, read.clone(), max_age);
        let views = if devices.iter().any(|device| device.place() == Place::Caller) {
            devices.iter().map(load).collect()
        } else {
            each(devices.iter(), self.parallel.min(devices.len()), load)
        };
        let names = devices.iter().map(|device| device.authority().to_owned());
        names.zip(views).collect()
    }

    /// Takes each estate transaction of the journal that has no final
    /// state, with a higher epoch. Without a decision it aborts every
    /// participant. With one it resolves each switch, switches the
    /// participants that did not switch yet, and applies the release
    /// policy to a refusal.
    ///
    /// # Errors
    /// The problem of the journal. The error of one estate transaction is
    /// in its status, not here.
    pub fn recover(&self, call: &Call) -> Result<Vec<EstateStatus>, Error> {
        let store = Arc::clone(&self.adaptor.0.store);
        let mut out = Vec::new();
        for summary in store.estates()? {
            if summary.state.is_final() {
                continue;
            }
            let _coordinator = store.estate_lock(call, &summary.id)?;
            let Some(mut record) = store.get_estate(&summary.id)? else {
                continue;
            };
            if record.state.is_final() {
                continue;
            }
            self.recover_record(call, &mut record)?;
            out.push(EstateStatus::from(&record));
        }
        Ok(out)
    }

    fn recover_record(&self, call: &Call, record: &mut EstateRecord) -> Result<(), Error> {
        if record.state.is_final() {
            return Ok(());
        }
        record.epoch += 1;
        self.adaptor.0.store.put_estate(record)?;
        if record.compensation.is_some() {
            recover_group_restore(&self.adaptor, record, call)?;
            return Ok(());
        }
        if record.decision.is_none() {
            if let Err(error) = abort(&self.adaptor, record, Some(call))
                && !matches!(error, Error::InDoubt(_))
            {
                return Err(error);
            }
        } else {
            let _ = switch_all(&self.adaptor, record, call);
        }
        Ok(())
    }

    /// Ends a stage that no recovery can finish, such as one whose revert
    /// stopped because another writer changed the device, or one whose abort is
    /// in doubt because a device does not answer. The state
    /// becomes [`EstateState::Partial`], and other work can change the devices
    /// again. It changes no value and switches nothing: it only stops the runs
    /// that sent no change, which removes their locks and copies. So call
    /// [`Self::recover`] first, read each device and decide on its values. The
    /// journal keeps the actor and the reason. A stage that is final stays as
    /// it is.
    ///
    /// For a stage without a decision, the first failure of the status names
    /// each device whose result is not known and each device that keeps a change
    /// in place, with the objects. A run in doubt still holds its own device,
    /// until [`Adaptor::recover`] settles it without a new change.
    ///
    /// # Errors
    /// `invalid` without an actor or a reason; `not-found` for an ID that the
    /// journal does not have; `conflict` while a push of the stage is not
    /// settled, or a run of a decided stage.
    pub fn close(
        &self,
        call: &Call,
        id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<EstateStatus, Error> {
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                "the end of a stage needs an actor and a reason",
            )
            .into());
        }
        self.status(id)?;
        let store = Arc::clone(&self.adaptor.0.store);
        let _coordinator = store.estate_lock(call, id)?;
        let mut record = store.get_estate(id)?.ok_or_else(|| not_found(id))?;
        if !record.state.is_final() {
            bigip_execution::estate::check_close(store.as_ref(), &record)?;
            for (authority, run) in bigip_execution::estate::open_runs(store.as_ref(), &record)? {
                self.adaptor.with_executor(&authority, |executor| {
                    let executor = executor.for_estate(Some(id));
                    Ok(executor.stop(&RunRef(run.id.clone()))?)
                })?;
            }
            let closure = Closure {
                actor: actor.into(),
                reason: reason.into(),
                at: super::now_seconds(),
            };
            if record.decision.is_none() {
                let errors = vec![None; record.participants.len()];
                let left = left_changed(store.as_ref(), &record, &[], &errors)?;
                note_left(&mut record, left.as_deref());
            }
            bigip_execution::estate::close(store.as_ref(), &mut record, closure)?;
        }
        Ok(EstateStatus::from(&record))
    }

    /// The status of an estate transaction, from the journal.
    ///
    /// # Errors
    /// `not-found` for an ID that the journal does not have.
    pub fn status(&self, id: &str) -> Result<EstateStatus, Error> {
        let record = self.adaptor.0.store.get_estate(id)?;
        let record = record.ok_or_else(|| not_found(id))?;
        Ok(EstateStatus::from(&record))
    }
}

fn not_found(id: &str) -> Problem {
    Problem::new(
        Class::NotFound,
        "bigip.estate.not-found",
        format!("no estate transaction {id}"),
    )
}

/// Aborts every participant of a run without a decision, and gives what the
/// devices keep. A recovery gives its call: a prepare that a stopped
/// coordinator left then goes on to its hold, and stops. Without one, the abort
/// has a call of its own, because that of the program can be over.
///
/// With the policy `revert`, each participant then undoes what it changed in
/// place. Until that is complete the stage is not final, so a recovery comes
/// back here.
fn abort(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    recovery: Option<&Call>,
) -> Result<Option<String>, Error> {
    let own = Call::new();
    let call = recovery.unwrap_or(&own);
    let mut pending = None;
    for participant in &mut record.participants {
        if let Some(id) = &participant.run {
            let run = RunRef(id.clone());
            let status = adaptor.with_executor(&participant.authority, |e| {
                let e = e.for_estate(Some(&record.id));
                let mut status = e.status(&run)?;
                if recovery.is_some()
                    && status.deferred_estate.is_none()
                    && !status.state.is_final()
                    && status.state != RunState::Prepared
                {
                    status = e.drive(call, &run)?;
                }
                if !status.state.is_final() {
                    status = e.stop(&run)?;
                }
                Ok(status)
            })?;
            if !status.state.is_final() {
                participant.phase = Phase::InDoubt;
                pending = Some(run);
                continue;
            }
        }
        participant.phase = Phase::Aborted;
    }
    let store = Arc::clone(&adaptor.0.store);
    store.put_estate(record)?;
    let mut errors = vec![None; record.participants.len()];
    if let Some(run) = pending {
        let left = left_changed(store.as_ref(), record, &[], &errors)?;
        let doubt = Error::in_doubt(
            run,
            "",
            Problem::new(
                Class::Unavailable,
                "bigip.run.in-doubt",
                "the estate still has an unresolved preparation",
            ),
        );
        return Err(with_left(doubt, left));
    }
    if record.policy == ReleasePolicy::Revert {
        let sources = sources_before_switch(adaptor, &record.participants)?;
        if let Err(error) = switch_back(adaptor, record, call, &sources, 0, &mut errors) {
            let left = left_changed(store.as_ref(), record, &[], &errors)?;
            return Err(with_left(error, left));
        }
    }
    let left = left_changed(store.as_ref(), record, &[], &errors)?;
    record.state = EstateState::Aborted;
    note_left(record, left.as_deref());
    store.put_estate(record)?;
    Ok(left)
}

/// Keeps in the journal what the devices keep, with the first failure, so that
/// the status gives it after a restart.
fn note_left(record: &mut EstateRecord, left: Option<&str>) {
    let Some(left) = left else { return };
    if let Some((_, _, message)) = &mut record.first_failure {
        *message = format!("{message}; {left}");
    } else {
        record.failed(&record.stage.clone(), STAGE_PARTIAL, left);
    }
}

/// Adds the result of a second try to the first failure, so that the status shows
/// both tries.
fn note_second_try(record: &mut EstateRecord, label: &str, outcome: &Result<CommitOutcome, Error>) {
    let result = match outcome {
        Ok(_) => "committed".into(),
        Err(Error::InDoubt(_)) => return,
        Err(error) => {
            let problem = error.problem();
            format!("stopped: {}: {}", problem.code, problem.explained())
        }
    };
    if let Some((_, _, message)) = &mut record.first_failure {
        *message = format!("{message}; the second try on {label} {result}");
    }
}

/// The error of a stage with what the devices keep in its message.
fn with_left(error: Error, left: Option<String>) -> Error {
    let Some(left) = left else { return error };
    let mut problem = error.problem().clone();
    problem.message = format!("{}; {left}", problem.explained());
    match error {
        Error::Conflict(mut conflict) => {
            conflict.problem = problem;
            Error::Conflict(conflict)
        }
        Error::InDoubt(mut doubt) => {
            doubt.last_attempt = problem;
            Error::InDoubt(doubt)
        }
        Error::Partial(mut partial) => {
            partial.problem = problem;
            Error::Partial(partial)
        }
        Error::Refused(mut refused) => {
            refused.problem = problem;
            Error::Refused(refused)
        }
        _ => problem.into(),
    }
}

/// The runs that changed a device in place and did not switch it, one place for
/// each participant.
fn sources_before_switch(
    adaptor: &Adaptor,
    participants: &[bigip_execution::estate::Participant],
) -> Result<Vec<Option<CommitOutcome>>, Error> {
    let store = adaptor.0.store.as_ref();
    let source = |participant: &bigip_execution::estate::Participant| match &participant.run {
        Some(run) if !changed_before_switch(store, participant)?.is_empty() => {
            Ok(Some(CommitOutcome::before_switch(adaptor.run(run)?)))
        }
        _ => Ok(None),
    };
    participants.iter().map(source).collect()
}

/// Switches each participant that has not switched, in the order of the
/// release. A switch in doubt stops the coordinator; a refusal goes to
/// the release policy. The decision is recorded, so the deadline and the
/// cancellation of the caller do not apply: a switch that they stop would
/// leave the stage half-way, and the policy would act on it.
fn switch_all(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    call: &Call,
) -> Result<Vec<(String, CommitOutcome)>, Error> {
    if record.compensation.is_some() {
        return Err(Problem::new(
            Class::Integrity,
            "bigip.estate.run",
            "the stage recorded a compensation decision and cannot proceed forward",
        )
        .into());
    }
    let call = &call.detached();
    let store = Arc::clone(&adaptor.0.store);
    let mut done: Vec<(String, CommitOutcome)> = Vec::new();
    for index in 0..record.participants.len() {
        let participant = record.participants[index].clone();
        let id = participant
            .retries
            .last()
            .or(participant.run.as_ref())
            .cloned()
            .ok_or_else(|| {
                Problem::new(
                    Class::Integrity,
                    "bigip.estate.run",
                    format!("{} has no run", participant.authority),
                )
            })?;
        if participant.traffic.is_some() && participant.phase != Phase::Switched {
            refresh_group_gates(adaptor, record, index, call)?;
        }
        let authority = participant.authority.clone();
        let label = participant.label();
        let switched = switch_participant(adaptor, &record.id, &participant, &id, call);
        let group_retry_safe = participant.sync.is_none()
            || switched.as_ref().is_ok_and(|status| {
                matches!(status.state, RunState::Refused | RunState::NotCommitted)
            });
        let mut outcome = switched.and_then(|status| outcome_of(adaptor, &authority, &status));
        let mut second = !participant.retries.is_empty();
        if let Err(error) = &outcome
            && !matches!(error, Error::InDoubt(_))
            && record.policy == ReleasePolicy::Retry
            && participant.retries.is_empty()
            && group_retry_safe
        {
            let problem = error.problem();
            record.failed(&label, &problem.code, &problem.explained());
            record.participants[index].phase = Phase::Refused;
            store.put_estate(record)?;
            outcome = retry(adaptor, record, index, call);
            second = true;
        }
        if second {
            note_second_try(record, &label, &outcome);
        }
        match outcome {
            Ok(outcome) => {
                if participant.sync.is_some()
                    && let Err(error) = finish_group(adaptor, record, index, call, &outcome)
                {
                    record.participants[index].phase = Phase::InDoubt;
                    store.put_estate(record)?;
                    return Err(error);
                }
                record.participants[index].phase = Phase::Switched;
                store.put_estate(record)?;
                done.push((label, outcome));
            }
            Err(error @ Error::InDoubt(_)) => {
                record.participants[index].phase = Phase::InDoubt;
                store.put_estate(record)?;
                return Err(error);
            }
            Err(error) => {
                if record.policy == ReleasePolicy::Revert
                    && record.participants[..index]
                        .iter()
                        .any(|participant| participant.sync.is_some())
                {
                    return begin_group_restore(adaptor, record, index, call, &id, &error);
                }
                record.participants[index].phase = Phase::Refused;
                let problem = error.problem();
                record.failed(&label, &problem.code, &problem.explained());
                store.put_estate(record)?;
                let revert = record.policy == ReleasePolicy::Revert;
                return refuse(adaptor, record, call, index, &done, &error, revert);
            }
        }
    }
    record.state = EstateState::Committed;
    store.put_estate(record)?;
    Ok(done)
}

fn switch_participant(
    adaptor: &Adaptor,
    estate_id: &str,
    participant: &bigip_execution::estate::Participant,
    id: &str,
    call: &Call,
) -> Result<bigip_execution::RunRecord, Error> {
    let authority = &participant.authority;
    adaptor.with_executor(authority, |e| {
        let e = e.for_estate(Some(estate_id));
        let run = RunRef(id.to_owned());
        let mut status = e.status(&run)?;
        let deferred = status.deferred_estate.is_some();
        let retry_group = participant
            .sync
            .as_ref()
            .filter(|_| deferred || !participant.retries.is_empty());
        let check_retry = || check_retry_group(adaptor, call, authority, &run, retry_group);
        if !status.state.is_final() && status.state != RunState::Prepared {
            if (deferred
                && status
                    .attempts
                    .iter()
                    .all(|attempt| attempt.receipt.is_none()))
                || (status.hold.is_none()
                    && status.switch.is_some_and(|switch| {
                        !status
                            .attempts
                            .iter()
                            .any(|attempt| attempt.index == switch)
                    }))
            {
                check_retry()?;
            }
            status = e.drive(call, &run)?;
        }
        if status.state == RunState::Prepared {
            check_retry()?;
            status = e.proceed(call, &run)?;
        }
        Ok(status)
    })
}

fn revert_topology() -> Error {
    Problem::new(
        Class::Unsupported,
        "bigip.estate.violations",
        "group Revert requires one group writer first and at least one independent participant",
    )
    .into()
}

fn check_compensation_tail(preview: &bigip_adaptor::Preview) -> Result<(), Error> {
    let (units, switch) = bigip_execution::arrange(preview.units_for_execution())?;
    if units.is_empty()
        || matches!(units.as_slice(), [unit]
            if switch.is_none() && unit.guarantee != bigip_adaptor::port::Guarantee::PerStep
                && bigip_adaptor::cycle::cycle_of(&unit.key.kind).is_none())
    {
        return Ok(());
    }
    Err(Problem::new(
        Class::Unsupported,
        "bigip.estate.violations",
        "later participants in a group Revert may not apply changes before their switch",
    )
    .into())
}

fn sync_save_refused() -> Error {
    Problem::new(
        Class::Invalid,
        "bigip.preview.irreversible",
        "the receiving ConfigSync peers can save their configuration",
    )
    .into()
}

fn finish_group(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    index: usize,
    call: &Call,
    outcome: &CommitOutcome,
) -> Result<(), Error> {
    let participant = record.participants[index].clone();
    let sync = participant.sync.as_ref().ok_or_else(|| {
        Problem::new(
            Class::Integrity,
            "bigip.estate.run",
            "the participant has no group reservation",
        )
    })?;
    let estate = Estate::new(adaptor.clone(), vec![]);
    let hold = |cause: Problem| {
        Error::in_doubt(
            outcome.run.id.clone(),
            outcome.attempt().unwrap_or_default(),
            cause,
        )
    };
    let changed =
        || {
            Problem::new(Class::Stale, "bigip.preview.changed",
        "the ConfigSync writer did not report a revision attributable to the estate's switch")
        .device(&participant.authority)
        };
    let mut target = sync.before.clone();
    if let Some(expected) = &sync.expected {
        target.expected = expected.clone();
    } else {
        let read = adaptor
            .device(&participant.authority)
            .and_then(|device| device.config_sync_group(call, &target.group))
            .map_err(|error| hold(error.problem().clone()))?;
        let expected = target
            .peers
            .get(&participant.authority)
            .filter(|name| **name == read.local)
            .and_then(|name| read.members.get(name))
            .and_then(Option::as_ref)
            .ok_or_else(|| hold(changed()))?;
        if expected != &sync.before.expected {
            if !outcome.is_committed() || expected.originator != read.local {
                return Err(hold(changed()));
            }
        } else if outcome.is_committed() {
            return Err(hold(changed()));
        }
        target.expected = expected.clone();
        let entry = record.participants[index]
            .sync
            .as_mut()
            .expect("group reservation");
        entry.expected = Some(expected.clone());
        // Recovery uses the reviewed revision even if the writer changes later.
        adaptor.0.store.put_estate(record).map_err(hold)?;
    }
    if target.expected != sync.before.expected {
        let intent = GroupSync {
            writer: participant.authority.clone(),
            previous: sync.before.expected.clone(),
            target: target.clone(),
        };
        estate
            .apply_config_sync_reserved(
                call,
                &sync_request(&participant.request_id),
                &intent,
                true,
                Some(&record.id),
            )
            .map_err(|error| match error {
                Error::InDoubt(_) => error,
                _ => hold(error.problem().clone()),
            })?;
    }
    verify_group(adaptor, record, index, call)?;
    Ok(())
}

fn begin_group_restore(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    index: usize,
    call: &Call,
    failed_run: &str,
    failure: &Error,
) -> Result<Vec<(String, CommitOutcome)>, Error> {
    let store = adaptor.0.store.as_ref();
    let pending = |cause| Error::in_doubt(RunRef(failed_run.into()), "", cause);
    let Some(failed) = store.get(failed_run)? else {
        return Err(pending(failure.problem().clone()));
    };
    if failed.authority != record.participants[index].authority
        || failed.done != 0
        || !matches!(failed.state, RunState::NotCommitted | RunState::Refused)
    {
        return Err(pending(failure.problem().clone()));
    }
    let participant = &mut record.participants[index];
    participant.phase = Phase::Refused;
    let label = participant.label();
    let problem = failure.problem();
    record.failed(&label, &problem.code, &problem.explained());
    record.compensation = Some(Compensation {
        refused_participant: index,
    });
    store.put_estate(record)?;
    let waits = recover_group_restore(adaptor, record, call)?;
    if record.state == EstateState::Partial {
        let outcomes = record
            .participants
            .iter()
            .enumerate()
            .map(|(position, participant)| {
                let error = match position.cmp(&index) {
                    std::cmp::Ordering::Equal => Some(failure.clone()),
                    std::cmp::Ordering::Greater => Some(
                        Problem::new(
                            Class::Cancelled,
                            "bigip.estate.not-switched",
                            "an earlier participant refused, so this one did not switch",
                        )
                        .into(),
                    ),
                    std::cmp::Ordering::Less => None,
                };
                (participant.label(), error)
            })
            .collect();
        return Err(Error::Partial(Box::new(bigip_call::Partial {
            problem: Problem::new(
                problem.class,
                "bigip.estate.partial",
                format!(
                    "{label} refused, and the group went back: {}",
                    problem.message
                ),
            ),
            outcomes,
        })));
    }

    let recovery_id = record.participants[..index]
        .iter()
        .rfind(|participant| participant.phase == Phase::Switched)
        .and_then(|participant| {
            let source = participant.run.as_ref()?;
            let request = format!("revert-{source}");
            Some(if participant.revert_sync.is_some() {
                config_sync_id(&request)
            } else {
                bigip_execution::run_id(&request)
            })
        })
        .unwrap_or_else(|| failed_run.to_owned());
    // An inverse that stopped before its send gives its own reason.
    let cause = store
        .get(&recovery_id)?
        .filter(|run| matches!(run.state, RunState::NotCommitted | RunState::Refused))
        .filter(|run| run.id != failed_run)
        .and_then(|run| bigip_execution::problem_of(&run))
        .or(waits)
        .unwrap_or_else(|| {
            Problem::new(
                Class::Unavailable,
                "bigip.estate.run",
                format!(
                    "{label} refused, and the group did not go back yet: {}",
                    problem.message
                ),
            )
        });
    Err(Error::in_doubt(RunRef(recovery_id), "", cause))
}

/// Settles the `ConfigSync` leg of a durably bound, committed group inverse.
/// Gives the reason if a device cannot go back now.
fn recover_group_restore(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    call: &Call,
) -> Result<Option<Problem>, Error> {
    let Some(refused_index) = record
        .compensation
        .as_ref()
        .map(|choice| choice.refused_participant)
    else {
        return Ok(None);
    };
    if record.policy != ReleasePolicy::Revert
        || record.decision.is_none()
        || record
            .participants
            .get(refused_index)
            .is_none_or(|participant| participant.phase != Phase::Refused)
        || !stop_compensation_tail(adaptor, record, refused_index + 1, call)?
    {
        return Ok(None);
    }
    let before = &record.participants[..refused_index];
    let Some(index) = before
        .iter()
        .rposition(|participant| participant.phase == Phase::Switched)
    else {
        if before
            .iter()
            .all(|participant| participant.phase == Phase::Reverted)
        {
            record.state = EstateState::Partial;
            adaptor.0.store.put_estate(record)?;
        }
        return Ok(None);
    };
    for participant in &before[index + 1..] {
        if participant.sync.is_none()
            && participant.phase == Phase::Reverted
            && !independent_inverse_verified(adaptor, record, participant, call)?
        {
            return Ok(None);
        }
    }
    if record.participants[index].sync.is_none() {
        return recover_independent_inverse(adaptor, record, index, call);
    }
    let participant = record.participants[index].clone();
    let (Some(source), Some(forward)) = (&participant.run, &participant.sync) else {
        return Ok(None);
    };
    let Some(mut group) = reverse_group(forward, participant.revert_sync)? else {
        return Ok(None);
    };
    let store = adaptor.0.store.as_ref();
    let authority = &participant.authority;
    if let Err(error) = finish_deferred_inverse(adaptor, record, index, call, &group) {
        return match error {
            Error::InDoubt(doubt) => Ok(Some(doubt.last_attempt)),
            error => Err(error),
        };
    }
    let Some(inverse) = record.participants[index].revert.as_deref() else {
        return Ok(None);
    };
    if !store
        .get(inverse)?
        .is_some_and(|run| run.authority == *authority && run.state == RunState::Committed)
    {
        return Ok(None);
    }
    let inverse_request = format!("revert-{source}");
    let outcome = restore_group_push(adaptor, record, index, call, &inverse_request, &mut group);
    match outcome {
        Ok(()) => {
            record.participants[index].revert_sync = Some(group);
            record.participants[index].phase = Phase::Reverted;
            if record.participants[..refused_index]
                .iter()
                .all(|participant| participant.phase == Phase::Reverted)
            {
                record.state = EstateState::Partial;
            }

            store.put_estate(record)?;
        }
        Err(Error::InDoubt(doubt)) => return Ok(Some(doubt.last_attempt)),
        Err(error) => return Err(error),
    }
    Ok(None)
}

/// Stops the unstarted tail without driving any participant toward its switch.
fn stop_compensation_tail(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    start: usize,
    call: &Call,
) -> Result<bool, Error> {
    let store = adaptor.0.store.as_ref();
    for index in start..record.participants.len() {
        let participant = &record.participants[index];
        if participant.phase == Phase::Aborted {
            continue;
        }
        let Some(id) = &participant.run else {
            return Ok(false);
        };
        let Some(run) = store.get(id)? else {
            return Ok(false);
        };
        if run.authority != participant.authority
            || id != &bigip_execution::run_id(&participant.request_id)
            || run.request_id != participant.request_id
            || run.done != 0
            || !run.attempts.is_empty()
        {
            return Ok(false);
        }
        let stopped = adaptor
            .with_executor(&participant.authority, |executor| {
                let executor = executor.for_estate(Some(&record.id));
                let run_ref = RunRef(id.clone());
                if matches!(run.state, RunState::Admitted | RunState::Prepared) {
                    executor.stop(&run_ref)?;
                }
                Ok(executor.settle_stopped_preparation(call, &run_ref)?)
            })
            .unwrap_or(false);
        if !stopped {
            return Ok(false);
        }
        record.participants[index].phase = Phase::Aborted;
        store.put_estate(record)?;
    }
    Ok(true)
}

fn recover_independent_inverse(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    index: usize,
    call: &Call,
) -> Result<Option<Problem>, Error> {
    let store = adaptor.0.store.as_ref();
    let participant = record.participants[index].clone();
    if participant.traffic.is_some() {
        return Ok(None);
    }
    let Some(source) = participant.run.as_deref() else {
        return Ok(None);
    };
    let request = format!("revert-{source}");
    let inverse_id = bigip_execution::run_id(&request);
    let authority = &participant.authority;
    if participant.revert.is_none() {
        let Some(source) = store.get(source)?.filter(|run| run.authority == *authority) else {
            return Ok(None);
        };
        if source.state == RunState::Satisfied {
            if independent_no_effect_verified(adaptor, &participant, &source, call)? {
                record.participants[index].phase = Phase::Reverted;
                store.put_estate(record)?;
            }
            return Ok(None);
        }
        if source.state != RunState::Committed {
            return Ok(None);
        }
        let mut tx = outcome_of(adaptor, authority, &source)?.inverse_draft()?;
        let preview = match tx.qualify(call) {
            Ok(preview) => preview,
            Err(error) => return Ok(Some(error.problem().clone())),
        };
        let inverse = adaptor.with_executor(authority, |executor| {
            Ok(executor
                .audit(tx.audit)
                .for_owner(tx.owner.as_deref())
                .for_estate(Some(&record.id))
                .admit_deferred_independent_inverse(call, index, &request, &preview, &tx.edits)?)
        });
        let inverse = match inverse {
            Ok(inverse) => inverse,
            Err(error) => return Ok(Some(error.problem().clone())),
        };
        bigip_execution::estate::record_independent_inverse(store, record, index, &inverse.0)?;
    }
    let bound = &record.participants[index];
    if bound.revert.as_deref() != Some(&inverse_id) {
        return Ok(None);
    }
    let inverse = RunRef(inverse_id);
    let driven = adaptor.with_executor(authority, |executor| {
        Ok(executor
            .for_estate(Some(&record.id))
            .drive(call, &inverse)?)
    });
    let driven = match driven {
        Ok(run) => run,
        Err(error) => return Ok(Some(error.problem().clone())),
    };
    if driven.state == RunState::Committed
        && independent_inverse_verified(adaptor, record, bound, call)?
    {
        record.participants[index].phase = Phase::Reverted;
        store.put_estate(record)?;
    }
    Ok(None)
}

fn independent_inverse_verified(
    adaptor: &Adaptor,
    record: &EstateRecord,
    participant: &bigip_execution::estate::Participant,
    call: &Call,
) -> Result<bool, Error> {
    use bigip_adaptor::port::{Outcome, Unit, verify};

    let Some(inverse) = participant.revert.as_deref() else {
        let Some(source) = participant.run.as_deref() else {
            return Ok(false);
        };
        let Some(source) = adaptor.0.store.get(source)? else {
            return Ok(false);
        };
        return independent_no_effect_verified(adaptor, participant, &source, call);
    };
    let Some(run) = adaptor.0.store.get(inverse)?.filter(|run| {
        run.state == RunState::Committed
            && run.cause.is_none()
            && run.clear.is_empty()
            && run.authority == participant.authority
            && run.deferred_estate.as_deref() == Some(record.id.as_str())
            && participant
                .run
                .as_ref()
                .is_some_and(|source| run.request_id == format!("revert-{source}"))
    }) else {
        return Ok(false);
    };
    let ([stored], Some(attempt), Some(digest)) = (
        run.units.as_slice(),
        run.winner.as_deref(),
        run.readback.as_deref(),
    ) else {
        return Ok(false);
    };
    let unit = Unit::from_json(stored)?;
    if !unit.joined.is_empty() || unit.expect.is_empty() {
        return Ok(false);
    }
    let appliance = adaptor.appliance(&participant.authority)?;
    let Some(writes) = appliance.writes() else {
        return Ok(false);
    };
    Ok(matches!(
        verify(writes.source.as_ref(), call, &unit, attempt),
        Outcome::Committed { readback, .. }
            if readback.drift.is_empty() && readback.clear.is_empty()
                && readback.digest.as_deref() == Some(digest)
    ))
}

/// A satisfied participant can be compensated without an inverse only when
/// its admitted plan and execution history prove that it owned no effects.
fn independent_no_effect_verified(
    adaptor: &Adaptor,
    participant: &bigip_execution::estate::Participant,
    source: &bigip_execution::RunRecord,
    call: &Call,
) -> Result<bool, Error> {
    if participant.traffic.is_some()
        || participant.sync.is_some()
        || source.state != RunState::Satisfied
        || source.authority != participant.authority
        || source.request_id != participant.request_id
        || source.id != bigip_execution::run_id(&participant.request_id)
        || source.creation_claims.is_some()
        || !source.units.is_empty()
        || !source.attempts.is_empty()
        || !source.locks.is_empty()
        || source.done != 0
        || source.cause.is_some()
        || source.winner.is_some()
    {
        return Ok(false);
    }
    let Some(edits) = source
        .edits
        .iter()
        .map(bigip_execution::json_edit)
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(false);
    };
    bigip_execution::check_typed_intent(
        source.typed_intent.as_deref(),
        source.owner.as_deref(),
        &edits,
        None,
    )?;
    let appliance = adaptor.appliance(&participant.authority)?;
    let approved = bigip_adaptor::Preview::from_units(vec![]);
    Ok(appliance
        .refresh(call, &approved, &edits)
        .is_ok_and(|fresh| fresh.is_ready() && fresh.units_for_execution().is_empty()))
}

fn reverse_group(
    forward: &SyncParticipant,
    saved: Option<SyncParticipant>,
) -> Result<Option<SyncParticipant>, Error> {
    let Some(previous) = forward.expected.clone() else {
        return Ok(None);
    };
    let group = saved.unwrap_or_else(|| {
        let mut before = forward.before.clone();
        before.expected = previous.clone();
        SyncParticipant {
            before,
            traffic_group: forward.traffic_group.clone(),
            expected: None,
            evidence: None,
            serving: None,
        }
    });
    if group.before.expected != previous
        || group.before.group != forward.before.group
        || group.before.peers != forward.before.peers
        || group.traffic_group != forward.traffic_group
    {
        return Err(Problem::new(
            Class::Integrity,
            "bigip.estate.run",
            "the saved reverse ConfigSync intent does not match the forward group",
        )
        .into());
    }
    Ok(Some(group))
}

fn finish_deferred_inverse(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    index: usize,
    call: &Call,
    group: &SyncParticipant,
) -> Result<(), Error> {
    let store = adaptor.0.store.as_ref();
    let participant = record.participants[index].clone();
    let estate = Estate::new(adaptor.clone(), vec![]);
    let authority = &participant.authority;
    let Some(source) = participant.run.as_ref() else {
        return Ok(());
    };
    let inverse_request = format!("revert-{source}");
    let inverse_id = bigip_execution::run_id(&inverse_request);
    let hold = |cause| Error::in_doubt(RunRef(inverse_id.clone()), "", cause);
    let review = || {
        review_group_start(&estate, call, authority, group)
            .map_err(|error| hold(error.problem().clone()))
    };
    if participant.revert.is_none() {
        review()?;
        let source = store
            .get(source)?
            .filter(|run| run.authority == *authority && run.state == RunState::Committed)
            .ok_or_else(|| {
                hold(Problem::new(
                    Class::Integrity,
                    "bigip.estate.run",
                    "the group inverse has no committed source run",
                ))
            })?;
        let mut tx = outcome_of(adaptor, authority, &source)?.inverse_draft()?;
        let preview = tx
            .qualify(call)
            .map_err(|error| hold(error.problem().clone()))?;
        preview.admit_ordered(tx.ordered)?;
        preview.admit_irreversible(tx.irreversible == Irreversible::Accept, &tx.call_for(call))?;
        let inverse = adaptor
            .with_executor(authority, |e| {
                Ok(e.audit(tx.audit)
                    .for_owner(tx.owner.as_deref())
                    .for_estate(Some(&record.id))
                    .admit_deferred_group_inverse(
                        call,
                        index,
                        &inverse_request,
                        &preview,
                        &tx.edits,
                    )?)
            })
            .map_err(|error| hold(error.problem().clone()))?;
        bigip_execution::estate::record_group_inverse(store, record, index, &inverse.0)?;
    }
    bigip_execution::estate::check_reserved(store, authority, Some((&record.id, &inverse_id)))?;
    let Some(run) = store.get(&inverse_id)? else {
        return Ok(());
    };
    if run.state.is_final() {
        return Ok(());
    }
    // Before the inverse may have sent a write, prove that all peers still
    // have the forward revision. After a possible send, recover by the run.
    if run.state == RunState::Admitted
        && run.attempts.iter().all(|attempt| attempt.receipt.is_none())
    {
        review()?;
    }
    adaptor
        .with_executor(authority, |e| {
            e.for_estate(Some(&record.id))
                .drive(call, &RunRef(inverse_id.clone()))?;
            Ok(())
        })
        .map_err(|error| hold(error.problem().clone()))
}

/// Checks that the device still shows what the inverse of a participant
/// left there.
fn check_inverse_stays(
    adaptor: &Adaptor,
    participant: &bigip_execution::estate::Participant,
    call: &Call,
) -> Result<(), Problem> {
    let appliance = adaptor
        .appliance(&participant.authority)
        .map_err(|error| error.problem().clone())?;
    let run = match &participant.revert {
        Some(id) => adaptor.0.store.get(id)?,
        None => None,
    };
    let (Some(run), Some(writes)) = (run, appliance.writes()) else {
        return Ok(());
    };
    let units = run
        .units
        .iter()
        .map(bigip_adaptor::port::Unit::from_json)
        .collect::<Result<Vec<_>, _>>()?;
    let changed = bigip_adaptor::port::overtaken(
        writes.source.as_ref(),
        call,
        &units,
        &run.places(),
        &units,
    )?;
    if changed.is_empty() {
        return Ok(());
    }
    Err(Problem::new(
        Class::Stale,
        "bigip.preview.changed",
        format!(
            "another writer changed {} after the revert",
            changed.join(", ")
        ),
    )
    .device(&participant.authority))
}

fn restore_group_push(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    index: usize,
    call: &Call,
    request: &str,
    group: &mut SyncParticipant,
) -> Result<(), Error> {
    let authority = record.participants[index].authority.clone();
    let hold = |cause| Error::in_doubt(RunRef(config_sync_id(request)), "", cause);
    let stale = || {
        Problem::new(
            Class::Stale,
            "bigip.preview.changed",
            "the group writer did not report a new revision for the committed inverse",
        )
        .device(&authority)
    };
    if group.expected.is_none() {
        let read = adaptor
            .device(&authority)?
            .config_sync_group(call, &group.before.group)
            .map_err(|error| hold(error.problem().clone()))?;
        let expected = group
            .before
            .peers
            .get(&authority)
            .filter(|name| **name == read.local)
            .and_then(|name| read.members.get(name))
            .and_then(Option::as_ref)
            .filter(|revision| {
                **revision != group.before.expected && revision.originator == read.local
            })
            .ok_or_else(|| hold(stale()))?;
        // The revision can also hold a later change of another writer. The
        // push must not carry that change as the revert.
        check_inverse_stays(adaptor, &record.participants[index], call).map_err(hold)?;
        group.expected = Some(expected.clone());
        record.participants[index].revert_sync = Some(group.clone());
        adaptor.0.store.put_estate(record)?;
    }
    let mut target = group.before.clone();
    target.expected = group.expected.clone().ok_or_else(|| hold(stale()))?;
    let estate = Estate::new(adaptor.clone(), vec![]);
    let intent = GroupSync {
        writer: authority,
        previous: group.before.expected.clone(),
        target,
    };
    estate
        .apply_config_sync_reserved(
            call,
            &sync_request(request),
            &intent,
            true,
            Some(&record.id),
        )
        .map_err(|error| hold(error.problem().clone()))?;
    observe_group_verification(adaptor, call, group, &intent.target)
        .map_err(|error| hold(error.problem().clone()))
}

fn check_retry_group(
    adaptor: &Adaptor,
    call: &Call,
    authority: &str,
    run: &RunRef,
    group: Option<&SyncParticipant>,
) -> Result<(), Error> {
    if let Some(group) = group {
        let estate = Estate::new(adaptor.clone(), vec![]);
        review_group_start(&estate, call, authority, group)
            .map_err(|error| Error::in_doubt(run.clone(), "", error.problem().clone()))?;
    }
    Ok(())
}

fn review_group_start(
    estate: &Estate,
    call: &Call,
    authority: &str,
    group: &SyncParticipant,
) -> Result<Convergence, Error> {
    let evidence = estate.audit_config_sync(call, &group.before)?;
    let kind = evidence.peers.get(authority).and_then(|peer| peer.kind);
    if !evidence.converged
        || kind.is_none()
        || evidence.peers.values().any(|peer| {
            peer.auto_sync != Some(false)
                || peer.full_load_on_sync != Some(false)
                || peer.kind != kind
        })
    {
        return Err(Problem::new(
            Class::Stale,
            "bigip.preview.changed",
            "the group does not share the reviewed prior revision and manual ConfigSync policy",
        )
        .device(authority)
        .into());
    }
    if (kind == Some(GroupKind::SyncFailover)) != group.traffic_group.is_some() {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.estate.violations",
            "a sync-failover participant requires its traffic group",
        )
        .into());
    }
    check_serving(&estate.adaptor, call, group)?;
    Ok(evidence)
}

fn check_serving(
    adaptor: &Adaptor,
    call: &Call,
    group: &SyncParticipant,
) -> Result<Option<String>, Error> {
    let Some(traffic) = &group.traffic_group else {
        return Ok(None);
    };
    let expected_devices: BTreeSet<_> = group.before.peers.values().map(String::as_str).collect();
    let incomplete = || {
        Problem::new(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            "the traffic group's peers did not agree on a single active member",
        )
    };
    let mut serving = None;
    for authority in group.before.peers.keys() {
        let appliance = adaptor.appliance(authority)?;
        let status = appliance.traffic_group(call, traffic)?;
        if status.group != *traffic
            || !status
                .members
                .keys()
                .map(String::as_str)
                .eq(expected_devices.iter().copied())
        {
            return Err(incomplete().into());
        }
        let active = status.active().ok_or_else(incomplete)?;
        if serving.as_deref().is_some_and(|earlier| earlier != active) {
            return Err(incomplete().into());
        }
        serving = Some(active.to_owned());
    }
    let serving = serving.ok_or_else(incomplete)?;
    let authority = group
        .before
        .peers
        .iter()
        .find(|(_, device)| **device == serving)
        .map(|(authority, _)| authority)
        .ok_or_else(incomplete)?;
    if !adaptor
        .appliance(authority)?
        .config_sync_readiness(call)?
        .configuration_ready()
    {
        return Err(Problem::new(
            Class::Stale,
            "bigip.baseline.readiness",
            "the serving ConfigSync peer did not report configuration readiness",
        )
        .device(authority)
        .into());
    }
    Ok(Some(authority.clone()))
}

fn verify_group(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    index: usize,
    call: &Call,
) -> Result<(), Error> {
    let participant = &mut record.participants[index];
    let group = participant.sync.as_mut().expect("group reservation");
    let mut target = group.before.clone();
    target.expected = group.expected.clone().ok_or_else(|| {
        Problem::new(
            Class::Integrity,
            "bigip.estate.run",
            "the group writer revision was not captured",
        )
    })?;
    let hold = |cause: Problem| {
        Error::in_doubt(
            RunRef(config_sync_id(&participant.request_id)),
            String::new(),
            cause,
        )
    };
    observe_group_verification(adaptor, call, group, &target)
        .map_err(|error| hold(error.problem().clone()))
}

fn observe_group_verification(
    adaptor: &Adaptor,
    call: &Call,
    group: &mut SyncParticipant,
    target: &GroupAudit,
) -> Result<(), Error> {
    let estate = Estate::new(adaptor.clone(), vec![]);
    let active = check_serving(adaptor, call, group)?;
    let evidence = estate.audit_config_sync(call, target)?;
    if !evidence.converged {
        return Err(Problem::new(
            Class::Stale,
            "bigip.preview.changed",
            "the reviewed ConfigSync revision is no longer present on every peer",
        )
        .into());
    }
    // A failover during the evidence reads invalidates that observation.
    if check_serving(adaptor, call, group)? != active {
        return Err(Problem::new(
            Class::Stale,
            "bigip.preview.changed",
            "the active ConfigSync peer changed during the release check",
        )
        .into());
    }
    group.evidence = Some(evidence);
    group.serving = active;
    Ok(())
}

fn config_sync_id(request: &str) -> String {
    bigip_execution::config_sync::id_for(&sync_request(request))
}

fn refresh_group_gates(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    traffic_index: usize,
    call: &Call,
) -> Result<(), Error> {
    for index in 0..traffic_index {
        if record.participants[index].sync.is_some() {
            if let Err(error) = verify_group(adaptor, record, index, call) {
                record.participants[index].phase = Phase::InDoubt;
                adaptor.0.store.put_estate(record)?;
                return Err(error);
            }
            adaptor.0.store.put_estate(record)?;
        }
    }
    Ok(())
}

/// Prepares a refused participant again, with its edits, and switches it.
fn retry(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    index: usize,
    call: &Call,
) -> Result<CommitOutcome, Error> {
    let participant = &record.participants[index];
    let authority = participant.authority.clone();
    let group = participant.sync.clone();
    let check_group = || {
        if let Some(group) = &group {
            let estate = Estate::new(adaptor.clone(), vec![]);
            review_group_start(&estate, call, &authority, group)?;
        }
        Ok::<(), Error>(())
    };
    check_group()?;
    let intent = participant.retry_intent.as_ref().ok_or_else(|| {
        Problem::new(
            Class::Unsupported,
            "bigip.estate.run",
            "the journal has no reviewed retry intent for this participant",
        )
        .device(&authority)
    })?;
    let request_id = format!("{}/retry", participant.request_id);
    if intent.draft["request_id"].as_str() != Some(&request_id) {
        return Err(Problem::new(
            Class::Integrity,
            "bigip.estate.run",
            "the reviewed retry belongs to another request",
        )
        .device(&authority)
        .into());
    }
    let mut tx = adaptor.device(&authority)?.restore(&intent.draft)?;
    tx.ordered = intent.ordered;
    tx.irreversible = if intent.forbid_irreversible {
        Irreversible::Forbid
    } else if intent.accept_irreversible {
        Irreversible::Accept
    } else {
        Irreversible::Refuse
    };
    tx.hold_limit = intent.hold_limit;
    let estate_id = record.id.clone();
    let first = match &participant.run {
        Some(run) => adaptor.0.store.get(run)?,
        None => None,
    };
    let deferred = first
        .as_ref()
        .is_some_and(|run| run.deferred_estate.is_some());
    if group.is_none() && !deferred {
        replan(&mut tx, intent, first.as_ref(), call)?;
    }
    let result = if deferred {
        let run = admit_deferred(&mut tx, call, &estate_id)?;
        record.participants[index].retries.push(run.0.clone());
        adaptor.0.store.put_estate(record)?;
        switch_participant(
            adaptor,
            &estate_id,
            &record.participants[index],
            &run.0,
            call,
        )
        .and_then(|status| outcome_of(adaptor, &authority, &status))
    } else {
        tx.prepare_with_admission(call, Some(&estate_id), |run| {
            record.participants[index].retries.push(run.0.clone());
            adaptor.0.store.put_estate(record)?;
            Ok(())
        })
        .and_then(|prepared| {
            check_group()?;
            prepared.commit(call)
        })
    };

    if let Err(error) = &result
        && !matches!(error, Error::InDoubt(_))
        && let Some(id) = record.participants[index].retries.last()
    {
        let run = RunRef(id.clone());
        let status = adaptor.with_executor(&authority, |e| Ok(e.status(&run)?));
        if !status.is_ok_and(|status| status.state.is_final()) {
            return Err(Error::in_doubt(run, "", error.problem().clone()));
        }
    }
    result
}

/// After a refusal at `index`: stops each participant that has not switched,
/// switches back the others for `revert`, and gives the outcome of each. A
/// switch back in doubt leaves the stage decided, so that recovery goes on
/// from it.
fn refuse(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    call: &Call,
    index: usize,
    done: &[(String, CommitOutcome)],
    error: &Error,
    revert: bool,
) -> Result<Vec<(String, CommitOutcome)>, Error> {
    let store = Arc::clone(&adaptor.0.store);
    // The participants after the refusal never switch.
    let mut stopped = Vec::new();
    for position in index + 1..record.participants.len() {
        let participant = record.participants[position].clone();
        if let Some(id) = participant.retries.last().or(participant.run.as_ref()) {
            let _ = adaptor.with_executor(&participant.authority, |e| {
                let e = e.for_estate(Some(&record.id));
                let run = RunRef(id.clone());
                if e.status(&run)?.state == RunState::Prepared {
                    e.stop(&run)?;
                }
                Ok(())
            });
        }
        record.participants[position].phase = Phase::Aborted;
        stopped.push((
            participant.label(),
            Some(
                Problem::new(
                    Class::Cancelled,
                    "bigip.estate.not-switched",
                    "an earlier participant refused, so this one did not switch",
                )
                .into(),
            ),
        ));
    }
    store.put_estate(record)?;
    let mut errors = vec![None; record.participants.len()];
    if revert {
        let mut sources: Vec<_> = done
            .iter()
            .map(|(_, outcome)| outcome.is_committed().then(|| outcome.clone()))
            .collect();
        sources.extend(sources_before_switch(
            adaptor,
            &record.participants[done.len()..],
        )?);
        switch_back(adaptor, record, call, &sources, done.len(), &mut errors)?;
    }
    let left = left_changed(store.as_ref(), record, done, &errors)?;
    let mut outcomes: Vec<(String, Option<Error>)> = done
        .iter()
        .zip(errors)
        .map(|((label, _), error)| (label.clone(), error))
        .collect();
    outcomes.push((record.participants[index].label(), Some(error.clone())));
    outcomes.extend(stopped);
    record.state = EstateState::Partial;
    note_left(record, left.as_deref());
    store.put_estate(record)?;
    let left = left.unwrap_or_else(|| NOTHING_LEFT.into());
    let problem = error.problem();
    Err(Error::Partial(Box::new(bigip_call::Partial {
        problem: Problem::new(
            problem.class,
            STAGE_PARTIAL,
            format!(
                "{} refused after the decision; policy {}; {left}",
                record.participants[index].label(),
                record.policy.as_str()
            ),
        ),
        outcomes,
    })))
}

/// Names each participant that keeps a change, and gives the reason of each
/// switch back that failed or did not stay. A participant that did not switch
/// can keep what its run changed in place before the switch. None when no device
/// keeps anything and nothing failed.
fn left_changed(
    store: &dyn bigip_execution::Store,
    record: &EstateRecord,
    done: &[(String, CommitOutcome)],
    errors: &[Option<Error>],
) -> Result<Option<String>, Error> {
    let mut kept = Vec::new();
    let mut before = Vec::new();
    let mut reasons = String::new();
    for (index, (participant, error)) in record.participants.iter().zip(errors).enumerate() {
        let label = participant.label();
        let is_back = participant.phase == Phase::Reverted;
        let unknown = not_known(store, participant)?;
        if is_back {
            // It keeps nothing.
        } else if let Some((_, outcome)) = done.get(index) {
            if outcome.is_committed() {
                kept.push(label.clone());
            }
        } else {
            let objects = changed_before_switch(store, participant)?;
            let objects: Vec<_> = objects.difference(&unknown).cloned().collect();
            if !objects.is_empty() {
                before.push(format!(
                    "{label} keeps the changes from before its switch: {}",
                    objects.join(", ")
                ));
            }
        }
        if !unknown.is_empty() {
            let unknown: Vec<_> = unknown.into_iter().collect();
            before.push(format!(
                "the result on {label} is not known: {}",
                unknown.join(", ")
            ));
        }
        let problem = error.as_ref().map(Error::problem);
        if let Some(problem) = problem.filter(|problem| problem.code != STAGE_PARTIAL) {
            let what = if is_back {
                "changed after it went back"
            } else {
                "did not go back"
            };
            let _ = write!(
                reasons,
                "; {label} {what}: {}: {}",
                problem.code,
                problem.explained()
            );
        }
    }
    let mut left = Vec::new();
    if !kept.is_empty() {
        left.push(format!("not switched back: {}", kept.join(", ")));
    }
    left.append(&mut before);
    if left.is_empty() {
        if reasons.is_empty() {
            return Ok(None);
        }
        left.push(NOTHING_LEFT.into());
    }
    Ok(Some(left.join("; ") + &reasons))
}

/// The objects of a participant whose state is not known, because a change of
/// its run or of the undo has no result yet.
fn not_known(
    store: &dyn bigip_execution::Store,
    participant: &bigip_execution::estate::Participant,
) -> Result<BTreeSet<String>, Error> {
    let mut objects = BTreeSet::new();
    for id in participant.run.iter().chain(&participant.retries) {
        let inverse = bigip_execution::run_id(&format!("revert-{id}"));
        for id in [id, &inverse] {
            let Some(run) = store.get(id)? else { continue };
            let Some(unit) = run.in_question()? else {
                continue;
            };
            let targets = unit.each().flat_map(|unit| &unit.operations);
            objects.extend(targets.map(|op| op.target.to_string()));
        }
    }
    Ok(objects)
}

/// The objects that the runs of a participant changed and that stay changed
/// without its switch.
fn changed_before_switch(
    store: &dyn bigip_execution::Store,
    participant: &bigip_execution::estate::Participant,
) -> Result<BTreeSet<String>, Error> {
    let mut objects = BTreeSet::new();
    for id in participant.run.iter().chain(&participant.retries) {
        let Some(run) = store.get(id)? else { continue };
        for op in run
            .in_effect()?
            .iter()
            .flat_map(Unit::each)
            .flat_map(|unit| &unit.operations)
        {
            objects.insert(op.target.to_string());
        }
    }
    Ok(objects)
}

/// Reverts what each participant of a stage changed, the last one first, and
/// gives the error of each in the order of the stage. The first `switched`
/// participants go back from their switch, and the others from what they changed
/// before it. A participant can need what an earlier one gives, so the first one
/// that does not go back, or that another writer changes after it, stops the
/// rest.
fn switch_back(
    adaptor: &Adaptor,
    record: &mut EstateRecord,
    call: &Call,
    sources: &[Option<CommitOutcome>],
    switched: usize,
    errors: &mut [Option<Error>],
) -> Result<(), Error> {
    let store = Arc::clone(&adaptor.0.store);
    for position in (0..sources.len()).rev() {
        let changed = (position + 1..sources.len()).find_map(|later| {
            check_inverse_stays(adaptor, &record.participants[later], call)
                .err()
                .map(|problem| (later, Error::from(problem)))
        });
        let failed = if let Some((later, error)) = changed {
            errors[later] = Some(error);
            Some(later)
        } else if let Some(source) = &sources[position] {
            let inverse = bigip_execution::run_id(&format!("revert-{}", source.run().id()));
            record.participants[position].revert = Some(inverse.clone());
            match go_back(adaptor, source, &inverse, call) {
                Ok(()) => None,
                Err(error @ Error::InDoubt(_)) => {
                    record.participants[position].phase = Phase::InDoubt;
                    store.put_estate(record)?;
                    return Err(error);
                }
                Err(error) => {
                    record.participants[position].revert = None;
                    // A step without a way back stays, and its undo sent
                    // nothing. When no device switched, the others go back.
                    let one_way = switched == 0
                        && matches!(
                            error.problem().code.as_str(),
                            "bigip.qualify.irreversible" | "bigip.revert.irreversible"
                        );
                    errors[position] = Some(error);
                    if one_way {
                        continue;
                    }
                    Some(position)
                }
            }
        } else if position < switched {
            // It was in the desired state before the stage, so it owns nothing.
            None
        } else {
            continue;
        };
        let Some(failed) = failed else {
            record.participants[position].phase = Phase::Reverted;
            store.put_estate(record)?;
            continue;
        };
        let label = record.participants[failed].label();
        for (error, kept) in errors
            .iter_mut()
            .zip(&record.participants)
            .take(position + 1)
        {
            if error.is_none() {
                let kept = kept.label();
                let text = format!("{label} did not go back, so {kept} keeps its new state");
                *error = Some(Problem::new(Class::Cancelled, STAGE_PARTIAL, text).into());
            }
        }
        break;
    }
    Ok(())
}

/// Reverts one switch. After a restart, it goes on with the inverse that the
/// journal has, because the state of the device can already show its effect.
fn go_back(
    adaptor: &Adaptor,
    done: &CommitOutcome,
    inverse: &str,
    call: &Call,
) -> Result<(), Error> {
    let Some(run) = adaptor.0.store.get(inverse)? else {
        return done.revert(call).map(drop);
    };
    let run = if run.state.is_final() {
        run
    } else {
        adaptor.with_executor(&run.authority, |executor| {
            Ok(executor.drive(call, &RunRef(inverse.into()))?)
        })?
    };
    outcome_of(adaptor, &run.authority, &run).map(drop)
}

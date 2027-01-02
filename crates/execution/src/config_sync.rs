// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Group-wide admission and readback for manual `ConfigSync`.

use bigip_adaptor::baseline::ha::{Convergence, GroupStatus, GroupSync, SyncPreview};
pub use bigip_adaptor::baseline::ha::{Delta, DeltaEntry};
use bigip_call::{Call, Class, Delivery, Error, InDoubt, Problem, RunRef};
use serde::{Deserialize, Serialize};

use crate::{Store, run_id, unsettled_effect};

/// Where a manual push stands. Convergence does not attribute the effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// A push may have been submitted, including after process interruption.
    Attempted,
    /// The device acknowledged the command.
    Acknowledged,
    /// The push was conclusively not sent.
    NotSent,
    /// Every peer has reported the intended revision.
    Satisfied,
}

impl State {
    /// Whether this record still reserves its peers.
    #[must_use]
    pub fn unsettled(self) -> bool {
        matches!(self, Self::Attempted | Self::Acknowledged)
    }
}

/// The durable intent and progress of one manual push.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    /// The journal ID derived from the caller's request ID.
    pub id: String,
    /// The reviewed intent and the scope of the reservation.
    pub intent: GroupSync,
    /// The approved whole-group delta when exact delivery was requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<Delta>,
    /// The most recent durable state.
    pub state: State,
    /// Whether the command was acknowledged, independent of convergence.
    pub acknowledged: bool,
    /// The verified readback of a satisfied request.
    pub evidence: Option<Convergence>,
}

impl Record {
    /// Whether this push is unsettled and can still change the peer.
    #[must_use]
    pub fn reserves(&self, authority: &str) -> bool {
        self.state.unsettled() && self.intent.target.peers.contains_key(authority)
    }
}

/// The connections used while executing a group. A qualified writer must
/// be the same endpoint used by its subsequent observations and push.
pub trait Backend {
    /// Read one management authority's own group evidence.
    ///
    /// # Errors
    /// The problem of reading the peer.
    fn observe(&mut self, call: &Call, authority: &str, group: &str) -> Result<GroupStatus, Error>;

    /// Bind a qualified writer to this request without sending a change.
    ///
    /// # Errors
    /// The writer cannot be qualified.
    fn qualify(&mut self, call: &Call, authority: &str) -> Result<(), Error>;

    /// Read the whole pending delta using the same qualified connection used
    /// for the final peer precondition and push. A route that cannot account
    /// for every synchronisable change returns a gap.
    ///
    /// # Errors
    /// An unsupported route, incomplete evidence or the problem of reading.
    fn observe_delta(&mut self, _call: &Call, _intent: &GroupSync) -> Result<Delta, Error> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.qualify.capability",
            "the qualified ConfigSync route cannot read the complete pending group delta",
        )
        .into())
    }

    /// Send the manual push through the qualified writer.
    ///
    /// # Errors
    /// The problem of the driver, with delivery evidence.
    fn push(&mut self, call: &Call, group: &str) -> Result<(), Problem>;
}

/// The request's stable ID in the execution journal.
#[must_use]
pub fn id_for(request_id: &str) -> String {
    format!("sync-{}", &run_id(request_id)[4..])
}

fn held(run: &str) -> Problem {
    Problem::new(
        Class::Conflict,
        "bigip.lock.held",
        format!("run {run} still holds a conflicting footprint"),
    )
    .operation("execution.gate")
}

/// Rejects an authority reserved by an unresolved group push.
///
/// # Errors
/// The journal could not be read or a group holds the authority.
pub fn check_pending(store: &dyn Store, authority: &str) -> Result<(), Problem> {
    for record in store.config_sync_records()? {
        if record.reserves(authority) {
            return Err(held(&record.id));
        }
    }
    Ok(())
}

fn in_doubt(record: &Record, cause: Problem) -> Error {
    Error::InDoubt(Box::new(InDoubt {
        run: RunRef(record.id.clone()),
        attempt: record.id.clone(),
        last_attempt: cause.delivered(Delivery::MaybeDelivered),
    }))
}

fn settle(
    store: &dyn Store,
    backend: &mut impl Backend,
    call: &Call,
    mut record: Record,
    cause: Option<Problem>,
) -> Result<Record, Error> {
    let read = record
        .intent
        .target
        .inspect(|authority, group| backend.observe(call, authority, group));
    let evidence = read.map_err(|error| {
        let cause = cause.clone().unwrap_or_else(|| error.problem().clone());
        in_doubt(&record, cause)
    })?;
    if !evidence.converged {
        return Err(in_doubt(
            &record,
            cause.unwrap_or_else(|| {
                Problem::new(
                    Class::Unavailable,
                    "bigip.commit.unknown",
                    "the ConfigSync revision has not converged on every peer",
                )
            }),
        ));
    }
    record.evidence = Some(evidence);
    record.state = State::Satisfied;
    store
        .put_config_sync(&record)
        .map_err(|error| in_doubt(&record, error))?;
    Ok(record)
}

/// Submits a reviewed push at most once and resolves existing attempts by
/// observation. Execution locks cover the participating authorities in
/// this journal while admission and submission are in progress.
///
/// # Errors
/// Invalid or changed intent, missing durable exclusion, blocked preview,
/// failed qualification, or an uncertain submitted push.
pub fn apply(
    store: &dyn Store,
    backend: &mut impl Backend,
    call: &Call,
    request_id: &str,
    intent: &GroupSync,
    accept_receiving_save: bool,
) -> Result<Record, Error> {
    apply_reserved(
        store,
        backend,
        call,
        request_id,
        intent,
        Scope::Group(accept_receiving_save),
    )
}

/// Applies the exact handoff of a decided estate while its group reservation
/// excludes independent writes.
///
/// # Errors
/// A mismatched handoff or the problem of [`apply`].
pub fn apply_for_estate(
    store: &dyn Store,
    backend: &mut impl Backend,
    call: &Call,
    request_id: &str,
    intent: &GroupSync,
    estate: &str,
) -> Result<Record, Error> {
    crate::estate::check_handoff(store, estate, request_id, intent)?;
    apply_reserved(
        store,
        backend,
        call,
        request_id,
        intent,
        Scope::Estate(estate),
    )
}

/// Pushes only the complete reviewed group delta. The journal stores the exact
/// intent and delta before sending. The caller accepts the receiving peers'
/// save. A resumed attempt inspects the original revision without another send.
/// All participating writers must share this journal's exclusion or be
/// independently fenced until the push is sent.
///
/// # Errors
/// As [`apply`], or if delta coverage or the native changes differ from the
/// reviewed predecessor, writer, revision or scope.
pub fn apply_reviewed_delta(
    store: &dyn Store,
    backend: &mut impl Backend,
    call: &Call,
    request_id: &str,
    intent: &GroupSync,
    approved: &Delta,
) -> Result<Record, Error> {
    if !approved.matches(intent) {
        return Err(delta_changed().into());
    }
    apply_reserved(
        store,
        backend,
        call,
        request_id,
        intent,
        Scope::Exact(approved),
    )
}

/// Qualify the exact pending writer delta and peer precondition using only
/// reads. The sender must qualify again under its execution locks.
///
/// # Errors
/// Invalid or changed review, unsupported writer, or incomplete peer evidence.
pub fn qualify_reviewed_delta(
    backend: &mut impl Backend,
    call: &Call,
    intent: &GroupSync,
    approved: &Delta,
) -> Result<SyncPreview, Error> {
    if !approved.matches(intent) {
        return Err(delta_changed().into());
    }
    if call.forbids_irreversible() {
        return Err(receiving_save().into());
    }
    call.check()?;
    // Validate the target before handing any declared authority to the carrier.
    let before = intent.preview_for_delta(approved, |authority, group| {
        backend.observe(call, authority, group)
    })?;
    check_preview(before.ready())?;
    backend.qualify(call, &intent.writer)?;
    let preview = intent.preview_for_delta(approved, |authority, group| {
        backend.observe(call, authority, group)
    })?;
    check_preview(preview.ready())?;
    check_delta(backend, call, intent, approved)?;
    Ok(preview)
}

/// Reconcile a recorded exact push using only independent peer reads. A
/// request without an execution record remains unproved and sends nothing.
///
/// # Errors
/// Invalid or changed review, missing durable exclusion, journal failure, or
/// a possibly delivered push whose convergence is still unknown.
pub fn inspect_reviewed_delta(
    store: &dyn Store,
    backend: &mut impl Backend,
    call: &Call,
    request_id: &str,
    intent: &GroupSync,
    approved: &Delta,
) -> Result<Option<Record>, Error> {
    if !approved.matches(intent) {
        return Err(delta_changed().into());
    }
    let id = request_key(store, request_id)?;
    let _request = store.config_sync_lock(call, &id)?.ok_or_else(no_lock)?;
    let Some(record) = recorded(store, &id, intent, Some(approved))? else {
        return Ok(None);
    };
    if !record.state.unsettled() {
        return Ok(Some(record));
    }
    let _peers = lock_peers(store, call, intent)?;
    settle(store, backend, call, record, None).map(Some)
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Group(bool),
    Estate(&'a str),
    Exact(&'a Delta),
}

impl<'a> Scope<'a> {
    fn preview(
        self,
        backend: &mut impl Backend,
        call: &Call,
        intent: &GroupSync,
    ) -> Result<SyncPreview, Error> {
        let read = |authority: &str, group: &str| backend.observe(call, authority, group);
        match self {
            Self::Exact(delta) => intent.preview_for_delta(delta, read),
            Self::Group(_) | Self::Estate(_) => intent.preview(read),
        }
    }

    fn estate(self) -> Option<&'a str> {
        match self {
            Self::Estate(estate) => Some(estate),
            _ => None,
        }
    }

    fn delta(self) -> Option<&'a Delta> {
        match self {
            Self::Exact(delta) => Some(delta),
            _ => None,
        }
    }
}

fn apply_reserved(
    store: &dyn Store,
    backend: &mut impl Backend,
    call: &Call,
    request_id: &str,
    intent: &GroupSync,
    scope: Scope<'_>,
) -> Result<Record, Error> {
    let id = request_key(store, request_id)?;
    let _request = store.config_sync_lock(call, &id)?.ok_or_else(no_lock)?;
    let existing = recorded(store, &id, intent, scope.delta())?;
    if let Some(record) = &existing {
        match record.state {
            State::Satisfied => return Ok(record.clone()),
            // The estate may retry a conclusively unsent command after
            // checking the same journalled revision and peer baseline again.
            State::NotSent if scope.estate().is_some() => {}
            State::NotSent => {
                return Err(Problem::new(
                    Class::Stale,
                    "bigip.preview.changed",
                    "the previous push was not sent",
                )
                .into());
            }
            State::Attempted | State::Acknowledged => {}
        }
    }
    // All runs take peers in the same order, irrespective of the writer.
    let _peers = lock_peers(store, call, intent)?;
    for authority in intent.target.peers.keys() {
        crate::estate::check_sync_reserved(store, authority, scope.estate())?;
    }
    if let Some(record) = existing.filter(|record| record.state != State::NotSent) {
        return settle(store, backend, call, record, None);
    }
    for authority in intent.target.peers.keys() {
        check_pending(store, authority)?;
    }
    for run in store.all()? {
        if intent.target.peers.contains_key(&run.authority) && unsettled_effect(&run) {
            return Err(held(&run.id).into());
        }
    }

    submit(store, backend, call, id, intent, scope)
}

fn request_key(store: &dyn Store, request_id: &str) -> Result<String, Problem> {
    if request_id.is_empty() || !store.durable() {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.preview.requirements",
            "a ConfigSync push requires a request ID and a durable journal",
        ));
    }
    Ok(id_for(request_id))
}

fn recorded(
    store: &dyn Store,
    id: &str,
    intent: &GroupSync,
    approved: Option<&Delta>,
) -> Result<Option<Record>, Problem> {
    let record = store.get_config_sync(id)?;
    if record
        .as_ref()
        .is_some_and(|record| &record.intent != intent || record.delta.as_ref() != approved)
    {
        return Err(Problem::new(
            Class::Conflict,
            "bigip.request.reused",
            "the ConfigSync request ID is bound to another reviewed intent",
        ));
    }
    Ok(record)
}

fn lock_peers(
    store: &dyn Store,
    call: &Call,
    intent: &GroupSync,
) -> Result<Vec<Box<dyn Send>>, Problem> {
    intent
        .target
        .peers
        .keys()
        .map(|authority| {
            store
                .execution_lock(call, authority, None)?
                .ok_or_else(no_lock)
        })
        .collect()
}

fn no_lock() -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.journal.estate",
        "the journal cannot exclude other ConfigSync participants",
    )
}

fn submit(
    store: &dyn Store,
    backend: &mut impl Backend,
    call: &Call,
    id: String,
    intent: &GroupSync,
    scope: Scope<'_>,
) -> Result<Record, Error> {
    let preview = scope.preview(backend, call, intent)?;
    let mut record = Record {
        id,
        intent: intent.clone(),
        delta: scope.delta().cloned(),
        state: State::Satisfied,
        acknowledged: false,
        evidence: None,
    };
    if preview.evidence.converged {
        if scope.delta().is_some() {
            return Err(delta_changed().into());
        }
        record.evidence = Some(preview.evidence);
        store.put_config_sync(&record)?;
        return Ok(record);
    }
    check_preview(preview.ready())?;
    if matches!(scope, Scope::Group(false)) || call.forbids_irreversible() {
        return Err(receiving_save().into());
    }
    backend.qualify(call, &intent.writer)?;
    let preview = scope.preview(backend, call, intent)?;
    if preview.evidence.converged {
        if scope.delta().is_some() {
            return Err(delta_changed().into());
        }
        record.evidence = Some(preview.evidence);
        store.put_config_sync(&record)?;
        return Ok(record);
    }
    check_preview(preview.ready())?;
    if let Some(approved) = scope.delta() {
        check_delta(backend, call, intent, approved)?;
    }
    call.check()?;

    record.state = State::Attempted;
    store.put_config_sync(&record)?;
    match backend.push(call, &intent.target.group) {
        Ok(()) => {
            record.state = State::Acknowledged;
            record.acknowledged = true;
            store
                .put_config_sync(&record)
                .map_err(|error| in_doubt(&record, error))?;
            settle(store, backend, call, record, None)
        }
        Err(error) if error.delivery == Delivery::NotSent => {
            record.state = State::NotSent;
            store
                .put_config_sync(&record)
                .map_err(|error| in_doubt(&record, error))?;
            Err(error.into())
        }
        Err(error) => settle(store, backend, call, record, Some(error)),
    }
}

fn receiving_save() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.irreversible",
        "the receiving ConfigSync peers can save their configuration",
    )
}

fn check_delta(
    backend: &mut impl Backend,
    call: &Call,
    intent: &GroupSync,
    approved: &Delta,
) -> Result<(), Error> {
    if &backend.observe_delta(call, intent)? != approved {
        return Err(delta_changed().into());
    }
    Ok(())
}

fn check_preview(ready: bool) -> Result<(), Problem> {
    if !ready {
        return Err(Problem::new(
            Class::Stale,
            "bigip.preview.changed",
            "one or more peers no longer match the reviewed ConfigSync precondition",
        ));
    }
    Ok(())
}

fn delta_changed() -> Problem {
    Problem::new(
        Class::Stale,
        "bigip.preview.changed",
        "the complete pending ConfigSync delta does not match the reviewed changes",
    )
}

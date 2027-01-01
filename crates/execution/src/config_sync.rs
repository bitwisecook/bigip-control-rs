// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Group-wide admission and readback for manual `ConfigSync`.

use std::collections::BTreeSet;

use bigip_adaptor::baseline::ha::{Convergence, GroupStatus, GroupSync, Revision};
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

/// One change to a sync-visible object, field or entry. `None` represents an
/// absent value. Values are digests of the canonical native state.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct DeltaEntry {
    /// Catalogue kind of the root object.
    pub kind: String,
    /// The full native name of the root object.
    pub object: String,
    /// Native field path, empty for an entire object, including entry keys.
    pub path: Vec<String>,
    /// The effective value before staging.
    pub before: Option<[u8; 32]>,
    /// The effective pending value.
    pub after: Option<[u8; 32]>,
}

/// The delta read under the selected writer's protection, associated with
/// the same predecessor and pending commit as the reviewed push.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Delta {
    /// Full device group path.
    pub group: String,
    /// Management authority of the staged commit.
    pub writer: String,
    /// The common predecessor of the pending revision.
    pub previous: Revision,
    /// The actual pending revision read with the delta.
    pub pending: Revision,
    /// Whether all synchronisable configuration was covered.
    pub complete: bool,
    /// All changes the push would send to the receiving peers.
    pub entries: BTreeSet<DeltaEntry>,
}

impl Delta {
    fn matches(&self, intent: &GroupSync) -> bool {
        let mut keys = BTreeSet::new();
        self.complete
            && self.group == intent.target.group
            && self.writer == intent.writer
            && self.previous == intent.previous
            && self.pending == intent.target.expected
            && !self.entries.is_empty()
            && self.entries.iter().all(|change| {
                !change.kind.is_empty()
                    && change.object.starts_with('/')
                    && change.before != change.after
                    && change.path.iter().all(|part| !part.is_empty())
                    && keys.insert((&change.kind, &change.object, &change.path))
            })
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

#[derive(Clone, Copy)]
enum Scope<'a> {
    Group(bool),
    Estate(&'a str),
    Exact(&'a Delta),
}

impl<'a> Scope<'a> {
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
    if request_id.is_empty() || !store.durable() {
        return Err(Problem::new(
            Class::Invalid,
            "bigip.preview.requirements",
            "a ConfigSync push requires a request ID and a durable journal",
        )
        .into());
    }
    let id = id_for(request_id);
    let _request = store.config_sync_lock(call, &id)?.ok_or_else(no_lock)?;
    // All runs take peers in the same order, irrespective of the writer.
    let existing = store.get_config_sync(&id)?;
    if let Some(record) = &existing {
        if &record.intent != intent || record.delta.as_ref() != scope.delta() {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.request.reused",
                "the ConfigSync request ID is bound to another reviewed intent",
            )
            .into());
        }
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
    let _peers = intent
        .target
        .peers
        .keys()
        .map(|authority| {
            store
                .execution_lock(call, authority, None)?
                .ok_or_else(no_lock)
        })
        .collect::<Result<Vec<_>, _>>()?;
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
    let preview = intent.preview(|authority, group| backend.observe(call, authority, group))?;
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
        return Err(Problem::new(
            Class::Invalid,
            "bigip.preview.irreversible",
            "the receiving ConfigSync peers can save their configuration",
        )
        .into());
    }
    backend.qualify(call, &intent.writer)?;
    let preview = intent.preview(|authority, group| backend.observe(call, authority, group))?;
    if preview.evidence.converged {
        if scope.delta().is_some() {
            return Err(delta_changed().into());
        }
        record.evidence = Some(preview.evidence);
        store.put_config_sync(&record)?;
        return Ok(record);
    }
    check_preview(preview.ready())?;
    if let Some(approved) = scope.delta()
        && &backend.observe_delta(call, intent)? != approved
    {
        return Err(delta_changed().into());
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

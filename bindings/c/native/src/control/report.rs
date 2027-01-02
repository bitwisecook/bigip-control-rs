// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The reports of `bigip/report.h` as structs. The reads of an estate, of
//! `ConfigSync`, of Declarative Onboarding, of a workload and of statistics give
//! JSON, which the bindings over this ABI also use. A C program gives that JSON
//! to the parser of the report, and reads its members.

use std::any::Any;
use std::ffi::{CString, c_char};
use std::ptr;

use bigip_adaptor::port::json_key;
use bigip_control::baseline::ha::{Convergence, GroupAudit, GroupStatus, GroupSync, Revision};
use bigip_control::baseline::network::Settings as NetworkSettings;
use bigip_control::baseline::software::{Inventory, Release};
use bigip_control::blocking::{EstateGuarantee, EstatePreview};
use serde::de::DeserializeOwned;
use serde_json::{Value as Json, json};

use crate::ffi::{Out, array};

use super::error::{ErrorOut, Outcome, done, invalid, json_out, status, text};
use super::key::KeyHandle;
use super::preview::{PreviewHandle, copy};
use super::value::{CValue, OwnedValue, text_in};
use super::view::{FIELD_KNOWN, FIELD_NULL, FIELD_OPAQUE, FIELD_UNREAD, FIELD_UNSET};

/// What a report lends. Each part is on the heap, and only grows, so a pointer
/// to it is valid as long as the report.
#[derive(Default)]
pub(super) struct Arena {
    texts: Vec<CString>,
    parts: Vec<Box<dyn Any>>,
}

/// An array that the report lends. In C these are two members of its struct.
#[repr(C)]
pub struct Items<T> {
    first: *const T,
    count: usize,
}

impl Arena {
    pub(super) fn text(&mut self, value: &str) -> *const c_char {
        let value = text(value);
        let lent = value.as_ptr();
        self.texts.push(value);
        lent
    }

    fn maybe(&mut self, value: Option<&str>) -> *const c_char {
        value.map_or(ptr::null(), |value| self.text(value))
    }

    pub(super) fn one<T: 'static>(&mut self, value: T) -> *const T {
        let value = Box::new(value);
        let lent = &raw const *value;
        self.parts.push(value);
        lent
    }

    pub(super) fn items<T: 'static>(&mut self, items: Vec<T>) -> Items<T> {
        if items.is_empty() {
            return Items {
                first: ptr::null(),
                count: 0,
            };
        }
        let lent = Items {
            first: items.as_ptr(),
            count: items.len(),
        };
        self.parts.push(Box::new(items));
        lent
    }

    fn texts<'t>(&mut self, items: impl IntoIterator<Item = &'t str>) -> Items<*const c_char> {
        let items = items.into_iter().map(|item| self.text(item)).collect();
        self.items(items)
    }

    fn value(&mut self, value: &Json) -> CValue {
        let value = OwnedValue::of_json(value);
        let lent = copy(&value.view);
        self.parts.push(Box::new(value));
        lent
    }

    fn key(&mut self, stored: &Json) -> Outcome<*const KeyHandle> {
        if stored.is_null() {
            return Ok(ptr::null());
        }
        let key = json_key(stored).ok_or_else(|| wrong("key"))?;
        Ok(self.one(KeyHandle::new(key)))
    }
}

/// A report: what C reads, and after it what the report lends.
#[repr(C)]
pub struct Report<T> {
    view: T,
    arena: Arena,
}

impl<T> Report<T> {
    pub(super) fn make(make: impl FnOnce(&mut Arena) -> Outcome<T>) -> Outcome<Self> {
        let mut arena = Arena::default();
        Ok(Self {
            view: make(&mut arena)?,
            arena,
        })
    }
}

fn wrong(member: &str) -> bigip_control::Error {
    invalid(format!("the JSON is not this report: see its `{member}`"))
}

/// The members of a JSON object, with the type that the report needs.
trait Member {
    fn word(&self, name: &str) -> Outcome<&str>;
    fn maybe_word(&self, name: &str) -> Outcome<Option<&str>>;
    fn flag(&self, name: &str) -> Outcome<bool>;
    fn maybe_flag(&self, name: &str) -> Outcome<Option<bool>>;
    fn number(&self, name: &str) -> Outcome<u64>;
    fn maybe_number(&self, name: &str) -> Outcome<Option<u64>>;
    fn list(&self, name: &str) -> Outcome<&Vec<Json>>;
    fn words(&self, name: &str) -> Outcome<Vec<&str>>;
    fn map(&self, name: &str) -> Outcome<&serde_json::Map<String, Json>>;
}

impl Member for Json {
    fn word(&self, name: &str) -> Outcome<&str> {
        self[name].as_str().ok_or_else(|| wrong(name))
    }
    fn maybe_word(&self, name: &str) -> Outcome<Option<&str>> {
        match &self[name] {
            Self::Null => Ok(None),
            value => value.as_str().map(Some).ok_or_else(|| wrong(name)),
        }
    }
    fn flag(&self, name: &str) -> Outcome<bool> {
        self[name].as_bool().ok_or_else(|| wrong(name))
    }
    fn maybe_flag(&self, name: &str) -> Outcome<Option<bool>> {
        match &self[name] {
            Self::Null => Ok(None),
            value => value.as_bool().map(Some).ok_or_else(|| wrong(name)),
        }
    }
    fn number(&self, name: &str) -> Outcome<u64> {
        self[name].as_u64().ok_or_else(|| wrong(name))
    }
    fn maybe_number(&self, name: &str) -> Outcome<Option<u64>> {
        match &self[name] {
            Self::Null => Ok(None),
            value => value.as_u64().map(Some).ok_or_else(|| wrong(name)),
        }
    }
    fn list(&self, name: &str) -> Outcome<&Vec<Json>> {
        self[name].as_array().ok_or_else(|| wrong(name))
    }
    fn words(&self, name: &str) -> Outcome<Vec<&str>> {
        let items = self.list(name)?.iter();
        items
            .map(|item| item.as_str().ok_or_else(|| wrong(name)))
            .collect()
    }
    fn map(&self, name: &str) -> Outcome<&serde_json::Map<String, Json>> {
        self[name].as_object().ok_or_else(|| wrong(name))
    }
}

/// A typed part of a report that the SDK also reads back from its journal.
fn typed<T: DeserializeOwned>(json: &Json, member: &str) -> Outcome<T> {
    serde_json::from_value(json.clone()).map_err(|_| wrong(member))
}

/// # Safety
/// The text is NULL or a readable C string.
unsafe fn read(text: *const c_char) -> Outcome<Json> {
    // SAFETY: the caller promises it.
    let text = unsafe { text_in(text, "JSON report") }?;
    // The error of the parser can show a value of the report.
    serde_json::from_str(text).map_err(|_| invalid("expected the JSON of a report"))
}

/// The functions of one report: the parser and the release.
macro_rules! report {
    ($(#[$text:meta])* $parse:ident, $free:ident, $view:ty, $make:expr) => {
        $(#[$text])*
        ///
        /// # Safety
        /// The JSON is NULL or a readable C string.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $parse(
            json: *const c_char,
            out: Out<'_, Option<Box<Report<$view>>>>,
            error: ErrorOut<'_>,
        ) -> u32 {
            status(out, error, || {
                // SAFETY: the caller promises it.
                let json = unsafe { read(json) }?;
                Report::make(|arena| $make(arena, &json))
            })
        }

        /// Frees the report. NULL is safe.
        #[unsafe(no_mangle)]
        pub extern "C" fn $free(_: Option<Box<Report<$view>>>) {}
    };
}

// ConfigSync

/// The commit of a device group.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct CRevision {
    originator: *const c_char,
    id: u64,
    device_data_id: u64,
    timestamp: u64,
}

/// A device of a group, and its commit.
#[repr(C)]
pub struct CMember {
    name: *const c_char,
    revision: *const CRevision,
}

/// A device group, as one of its devices sees it.
#[repr(C)]
pub struct CGroup {
    group: *const c_char,
    local: *const c_char,
    has_auto_sync: bool,
    auto_sync: bool,
    has_full_load_on_sync: bool,
    full_load_on_sync: bool,
    kind: *const c_char,
    members: Items<CMember>,
}

/// An authority, and the full name of the device behind it.
#[repr(C)]
pub struct CPeer {
    authority: *const c_char,
    device: *const c_char,
}

/// A device group with all its peers, and the commit that each must have.
#[repr(C)]
pub struct CTarget {
    group: *const c_char,
    peers: Items<CPeer>,
    expected: CRevision,
}

/// A push of the commit of one device to its group.
#[repr(C)]
pub struct CIntent {
    writer: *const c_char,
    previous: CRevision,
    target: CTarget,
}

/// The answer of one peer.
#[repr(C)]
pub struct CAnswer {
    authority: *const c_char,
    status: CGroup,
}

/// What each peer reports.
#[repr(C)]
pub struct CEvidence {
    expected: CRevision,
    answers: Items<CAnswer>,
    converged: bool,
}

/// An authority that stops a push, and the reason.
#[repr(C)]
pub struct CBlocked {
    authority: *const c_char,
    reason: *const c_char,
}

/// Whether a push can start.
#[repr(C)]
pub struct CSyncPreview {
    intent: CIntent,
    evidence: CEvidence,
    blocked: Items<CBlocked>,
    receiving_peers_can_save: bool,
    ready: bool,
}

/// A push in the journal.
#[repr(C)]
pub struct CSyncRecord {
    id: *const c_char,
    intent: CIntent,
    state: *const c_char,
    acknowledged: bool,
    evidence: *const CEvidence,
}

/// The evidence that a stage read through one writer.
#[repr(C)]
pub struct CWriterEvidence {
    writer: *const c_char,
    evidence: CEvidence,
}

fn revision(arena: &mut Arena, revision: &Revision) -> CRevision {
    CRevision {
        originator: arena.text(&revision.originator),
        id: revision.id,
        device_data_id: revision.device_data_id,
        timestamp: revision.timestamp,
    }
}

fn group(arena: &mut Arena, group: &GroupStatus) -> CGroup {
    let members = group
        .members
        .iter()
        .map(|(name, commit)| CMember {
            name: arena.text(name),
            revision: commit.as_ref().map_or(ptr::null(), |commit| {
                let commit = revision(arena, commit);
                arena.one(commit)
            }),
        })
        .collect();
    let kind = json!(group.kind);
    CGroup {
        group: arena.text(&group.group),
        local: arena.text(&group.local),
        has_auto_sync: group.auto_sync.is_some(),
        auto_sync: group.auto_sync.unwrap_or_default(),
        has_full_load_on_sync: group.full_load_on_sync.is_some(),
        full_load_on_sync: group.full_load_on_sync.unwrap_or_default(),
        kind: arena.maybe(kind.as_str()),
        members: arena.items(members),
    }
}

fn target(arena: &mut Arena, target: &GroupAudit) -> CTarget {
    let peers = target
        .peers
        .iter()
        .map(|(authority, device)| CPeer {
            authority: arena.text(authority),
            device: arena.text(device),
        })
        .collect();
    CTarget {
        group: arena.text(&target.group),
        peers: arena.items(peers),
        expected: revision(arena, &target.expected),
    }
}

fn intent(arena: &mut Arena, json: &Json) -> Outcome<CIntent> {
    let intent: GroupSync = typed(json, "intent")?;
    Ok(CIntent {
        writer: arena.text(&intent.writer),
        previous: revision(arena, &intent.previous),
        target: target(arena, &intent.target),
    })
}

fn evidence(arena: &mut Arena, evidence: &Convergence) -> CEvidence {
    let answers = evidence
        .peers
        .iter()
        .map(|(authority, status)| CAnswer {
            authority: arena.text(authority),
            status: group(arena, status),
        })
        .collect();
    CEvidence {
        expected: revision(arena, &evidence.expected),
        answers: arena.items(answers),
        converged: evidence.converged,
    }
}

fn stored_evidence(arena: &mut Arena, json: &Json) -> Outcome<CEvidence> {
    Ok(evidence(arena, &typed(json, "evidence")?))
}

fn maybe_evidence(arena: &mut Arena, json: &Json) -> Outcome<*const CEvidence> {
    if json.is_null() {
        return Ok(ptr::null());
    }
    let evidence = stored_evidence(arena, json)?;
    Ok(arena.one(evidence))
}

fn sync_preview(arena: &mut Arena, json: &Json) -> Outcome<CSyncPreview> {
    let mut blocked = Vec::new();
    for (authority, reason) in json.map("blocked")? {
        blocked.push(CBlocked {
            authority: arena.text(authority),
            reason: arena.text(reason.as_str().ok_or_else(|| wrong("blocked"))?),
        });
    }
    Ok(CSyncPreview {
        intent: intent(arena, &json["intent"])?,
        evidence: stored_evidence(arena, &json["evidence"])?,
        blocked: arena.items(blocked),
        receiving_peers_can_save: json.flag("receiving_peers_can_save")?,
        ready: json.flag("ready")?,
    })
}

fn sync_record(arena: &mut Arena, json: &Json) -> Outcome<CSyncRecord> {
    Ok(CSyncRecord {
        id: arena.text(json.word("id")?),
        intent: intent(arena, &json["intent"])?,
        state: arena.text(json.word("state")?),
        acknowledged: json.flag("acknowledged")?,
        evidence: maybe_evidence(arena, &json["evidence"])?,
    })
}

/// The evidence of each group that a stage writes.
#[repr(C)]
pub struct CWriters {
    writers: Items<CWriterEvidence>,
}

fn writers(arena: &mut Arena, json: &Json) -> Outcome<CWriters> {
    let mut writers = Vec::new();
    for (writer, stored) in json.as_object().ok_or_else(|| wrong("writer"))? {
        writers.push(CWriterEvidence {
            writer: arena.text(writer),
            evidence: stored_evidence(arena, stored)?,
        });
    }
    Ok(CWriters {
        writers: arena.items(writers),
    })
}

report!(
    /// Reads the JSON of `bigip_device_config_sync_group`.
    bigip_config_sync_group_parse,
    bigip_config_sync_group_free,
    CGroup,
    |arena: &mut Arena, json: &Json| Ok(group(arena, &typed(json, "group")?))
);
report!(
    /// Reads the JSON of `bigip_estate_config_sync_preview`.
    bigip_config_sync_preview_parse,
    bigip_config_sync_preview_free,
    CSyncPreview,
    sync_preview
);
report!(
    /// Reads the JSON of `bigip_estate_transaction_sync_preview`.
    bigip_config_sync_writers_parse,
    bigip_config_sync_writers_free,
    CWriters,
    writers
);

/// Reads the JSON of `bigip_estate_config_sync_apply` or
/// `bigip_estate_config_sync_status`. JSON null gives NULL.
///
/// # Safety
/// The JSON is NULL or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_config_sync_record_parse(
    json: *const c_char,
    out: Out<'_, Option<Box<Report<CSyncRecord>>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut record = None;
    let result = done(error, || {
        // SAFETY: the caller promises it.
        let json = unsafe { read(json) }?;
        if !json.is_null() {
            record = Some(Box::new(Report::make(|arena| sync_record(arena, &json))?));
        }
        Ok(())
    });
    if let Some(out) = out {
        out.write(record);
    }
    result
}

/// Frees the record. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_config_sync_record_free(_: Option<Box<Report<CSyncRecord>>>) {}

/// # Safety
/// The texts of the revision are readable.
unsafe fn revision_in(revision: &CRevision) -> Outcome<Json> {
    // SAFETY: the caller promises it.
    let originator = unsafe { text_in(revision.originator, "originator") }?;
    Ok(json!({
        "originator": originator, "id": revision.id,
        "device_data_id": revision.device_data_id, "timestamp": revision.timestamp,
    }))
}

/// # Safety
/// The texts and the peers of the target are readable.
unsafe fn target_in(target: &CTarget) -> Outcome<Json> {
    // SAFETY: the caller promises readable peers.
    let peers = unsafe { array(target.peers.first, target.peers.count, "invalid peers") }
        .map_err(|error| invalid(error.to_string()))?;
    let mut names = serde_json::Map::new();
    for peer in peers {
        // SAFETY: the caller promises readable texts.
        let (authority, device) = unsafe {
            (
                text_in(peer.authority, "authority")?,
                text_in(peer.device, "device")?,
            )
        };
        if names.insert(authority.to_owned(), device.into()).is_some() {
            return Err(invalid(format!("the authority {authority} is there twice")));
        }
    }
    Ok(json!({
        // SAFETY: the caller promises readable texts.
        "group": unsafe { text_in(target.group, "group") }?,
        "peers": names,
        // SAFETY: as above.
        "expected": unsafe { revision_in(&target.expected) }?,
    }))
}

/// The JSON of an intent, for the preview and the push. The caller frees it.
///
/// # Safety
/// Each text and the peers of the intent are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_config_sync_intent_json(
    intent: Option<&CIntent>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let intent = intent.ok_or_else(|| invalid("missing ConfigSync intent"))?;
        // SAFETY: the caller promises readable members.
        unsafe {
            Ok(json!({
                "writer": text_in(intent.writer, "writer")?,
                "previous": revision_in(&intent.previous)?,
                "target": target_in(&intent.target)?,
            }))
        }
    })
}

/// The JSON of a target, for the writer of a stage. The caller frees it.
///
/// # Safety
/// Each text and the peers of the target are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_config_sync_target_json(
    target: Option<&CTarget>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let target = target.ok_or_else(|| invalid("missing ConfigSync target"))?;
        // SAFETY: the caller promises readable members.
        unsafe { target_in(target) }
    })
}

// Stages of an estate

/// One device of a stage.
#[repr(C)]
pub struct CParticipant {
    name: *const c_char,
    phase: *const c_char,
}

/// The first failure of a stage.
#[repr(C)]
pub struct CFailure {
    name: *const c_char,
    code: *const c_char,
    message: *const c_char,
}

/// A device group that the stage keeps for itself.
#[repr(C)]
pub struct CReservation {
    writer: *const c_char,
    before: CTarget,
    traffic_group: *const c_char,
    expected: *const CRevision,
    evidence: *const CEvidence,
    serving: *const c_char,
}

/// The decision of a person to end a stage.
#[repr(C)]
pub struct CClosure {
    actor: *const c_char,
    reason: *const c_char,
    at: i64,
}

/// What the journal knows about a stage.
#[repr(C)]
pub struct CStage {
    id: *const c_char,
    state: *const c_char,
    epoch: u64,
    decided: bool,
    participants: Items<CParticipant>,
    first_failure: *const CFailure,
    workload_approval: *const c_char,
    reservations: Items<CReservation>,
    closed: *const CClosure,
}

/// The stages of one answer.
#[repr(C)]
pub struct CStages {
    stages: Items<CStage>,
}

fn reservations(arena: &mut Arena, json: &Json) -> Outcome<Items<CReservation>> {
    let mut groups = Vec::new();
    for (writer, stored) in json.as_object().into_iter().flatten() {
        let before: GroupAudit = typed(&stored["before"], "before")?;
        let expected: Option<Revision> = typed(&stored["expected"], "expected")?;
        groups.push(CReservation {
            writer: arena.text(writer),
            before: target(arena, &before),
            traffic_group: arena.maybe(stored.maybe_word("traffic_group")?),
            expected: expected.map_or(ptr::null(), |expected| {
                let expected = revision(arena, &expected);
                arena.one(expected)
            }),
            evidence: maybe_evidence(arena, &stored["evidence"])?,
            serving: arena.maybe(stored.maybe_word("serving")?),
        });
    }
    Ok(arena.items(groups))
}

fn stage(arena: &mut Arena, json: &Json) -> Outcome<CStage> {
    let mut participants = Vec::new();
    for one in json.list("participants")? {
        participants.push(CParticipant {
            name: arena.text(one.word("name")?),
            phase: arena.text(one.word("phase")?),
        });
    }
    let first_failure = match &json["first_failure"] {
        Json::Null => ptr::null(),
        failure => {
            let failure = CFailure {
                name: arena.text(failure.word("name")?),
                code: arena.text(failure.word("code")?),
                message: arena.text(failure.word("message")?),
            };
            arena.one(failure)
        }
    };
    let closed = match &json["closed"] {
        Json::Null => ptr::null(),
        closed => {
            let closed = CClosure {
                actor: arena.text(closed.word("actor")?),
                reason: arena.text(closed.word("reason")?),
                at: seconds(closed, "at")?,
            };
            arena.one(closed)
        }
    };
    Ok(CStage {
        id: arena.text(json.word("id")?),
        state: arena.text(json.word("state")?),
        epoch: json.number("epoch")?,
        decided: json.flag("decided")?,
        participants: arena.items(participants),
        first_failure,
        workload_approval: arena.maybe(json.maybe_word("workload_approval")?),
        reservations: reservations(arena, &json["config_sync"])?,
        closed,
    })
}

fn stages(arena: &mut Arena, json: &Json) -> Outcome<CStages> {
    let stored = match json {
        Json::Null => &[],
        Json::Array(stages) => stages.as_slice(),
        one => std::slice::from_ref(one),
    };
    let stages: Outcome<Vec<_>> = stored.iter().map(|json| stage(arena, json)).collect();
    let stages = arena.items(stages?);
    Ok(CStages { stages })
}

/// One field of an audit.
#[repr(C)]
pub struct CAuditedField {
    path: *const c_char,
    baseline: *const c_char,
    after: *const c_char,
    current: *const c_char,
    standing: *const c_char,
}

/// The readback of a commit.
#[repr(C)]
pub struct CAudit {
    key: *const KeyHandle,
    attempt: *const c_char,
    verdict: *const c_char,
    source: *const c_char,
    has_revision: bool,
    revision: u64,
    has_fence_generation: bool,
    fence_generation: u64,
    fields: Items<CAuditedField>,
}

/// The result of one device of a stage.
#[repr(C)]
pub struct COutcome {
    name: *const c_char,
    run: *const c_char,
    committed: bool,
    attempt: *const c_char,
    audit: *const CAudit,
}

/// The result of each device, in the order of the switches.
#[repr(C)]
pub struct COutcomes {
    outcomes: Items<COutcome>,
}

fn audit(arena: &mut Arena, json: &Json) -> Outcome<CAudit> {
    let mut fields = Vec::new();
    for field in json.list("fields")? {
        fields.push(CAuditedField {
            path: arena.text(field.word("path")?),
            baseline: arena.text(field.word("baseline")?),
            after: arena.text(field.word("after")?),
            current: arena.text(field.word("current")?),
            standing: arena.text(field.word("standing")?),
        });
    }
    let revision = json.maybe_number("revision")?;
    let fence = json.maybe_number("fence_generation")?;
    Ok(CAudit {
        key: arena.key(&json["key"])?,
        attempt: arena.text(json.word("attempt")?),
        verdict: arena.text(json.word("verdict")?),
        source: arena.text(json.word("source")?),
        has_revision: revision.is_some(),
        revision: revision.unwrap_or_default(),
        has_fence_generation: fence.is_some(),
        fence_generation: fence.unwrap_or_default(),
        fields: arena.items(fields),
    })
}

fn outcomes(arena: &mut Arena, json: &Json) -> Outcome<COutcomes> {
    let mut outcomes = Vec::new();
    for one in json.as_array().ok_or_else(|| wrong("outcomes"))? {
        let read = match &one["audit"] {
            Json::Null => ptr::null(),
            stored => {
                let read = audit(arena, stored)?;
                arena.one(read)
            }
        };
        outcomes.push(COutcome {
            name: arena.text(one.word("name")?),
            run: arena.text(one.word("run")?),
            committed: one.flag("committed")?,
            attempt: arena.maybe(one.maybe_word("attempt")?),
            audit: read,
        });
    }
    Ok(COutcomes {
        outcomes: arena.items(outcomes),
    })
}

/// A virtual server on one device.
#[repr(C)]
pub struct CListener {
    authority: *const c_char,
    virtual_server: *const c_char,
}

/// A DNS pool and its virtual servers.
#[repr(C)]
pub struct CCohort {
    pool: *const c_char,
    listeners: Items<CListener>,
}

/// A serving path, with the cohort that has the traffic and the other one.
#[repr(C)]
pub struct CPath {
    path: *const c_char,
    dns: *const c_char,
    live: CCohort,
    idle: CCohort,
}

/// The serving paths of a stage.
#[repr(C)]
pub struct CPaths {
    paths: Items<CPath>,
}

fn cohort(arena: &mut Arena, json: &Json) -> Outcome<CCohort> {
    let mut listeners = Vec::new();
    for one in json.list("listeners")? {
        listeners.push(CListener {
            authority: arena.text(one.word("authority")?),
            virtual_server: arena.text(one.word("virtual_server")?),
        });
    }
    Ok(CCohort {
        pool: arena.text(json.word("pool")?),
        listeners: arena.items(listeners),
    })
}

fn paths(arena: &mut Arena, json: &Json) -> Outcome<CPaths> {
    let mut paths = Vec::new();
    for one in json.as_array().ok_or_else(|| wrong("paths"))? {
        paths.push(CPath {
            path: arena.text(one.word("path")?),
            dns: arena.text(one.word("dns")?),
            live: cohort(arena, &one["live"])?,
            idle: cohort(arena, &one["idle"])?,
        });
    }
    Ok(CPaths {
        paths: arena.items(paths),
    })
}

/// The preview of one device of a stage.
#[repr(C)]
pub struct CParticipantPreview {
    name: *const c_char,
    preview: *const PreviewHandle,
}

/// The preview of a stage.
#[repr(C)]
pub struct CStagePreview {
    guarantee: *const c_char,
    names: Items<*const c_char>,
    participants: Items<CParticipantPreview>,
    approval: *const c_char,
    writers: Items<CWriterEvidence>,
}

/// The preview of a stage, with everything that the preview of a device has.
pub(super) fn stage_preview(
    guarantee: &EstateGuarantee,
    preview: &EstatePreview,
    approval: Option<&str>,
) -> Outcome<Report<CStagePreview>> {
    Report::make(|arena| {
        let (kind, names) = match guarantee {
            EstateGuarantee::MixedVersions { order } => ("mixed-versions", order),
            EstateGuarantee::AtomicForTraffic { paths } => ("atomic-for-traffic", paths),
        };
        let participants = preview
            .participants
            .iter()
            .map(|(name, preview)| CParticipantPreview {
                name: arena.text(name),
                preview: arena.one(PreviewHandle::new(preview)),
            })
            .collect();
        let mut writers = Vec::new();
        for (writer, found) in &preview.config_sync {
            writers.push(CWriterEvidence {
                writer: arena.text(writer),
                evidence: evidence(arena, found),
            });
        }
        Ok(CStagePreview {
            guarantee: arena.text(kind),
            names: arena.texts(names.iter().map(String::as_str)),
            participants: arena.items(participants),
            approval: arena.maybe(approval),
            writers: arena.items(writers),
        })
    })
}

/// Frees the preview of a stage. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_stage_preview_free(_: Option<Box<Report<CStagePreview>>>) {}

report!(
    /// Reads the JSON of each function that gives the status of a stage, or
    /// of more than one. JSON null gives no stage.
    bigip_stages_parse,
    bigip_stages_free,
    CStages,
    stages
);
report!(
    /// Reads the JSON of each function that commits a stage.
    bigip_stage_outcomes_parse,
    bigip_stage_outcomes_free,
    COutcomes,
    outcomes
);
report!(
    /// Reads the JSON of `bigip_estate_transaction_cohorts`.
    bigip_stage_paths_parse,
    bigip_stage_paths_free,
    CPaths,
    paths
);

// Declarative Onboarding

/// An entry of a document, and the properties that it sets.
#[repr(C)]
pub struct CEntry {
    class_id: *const c_char,
    name: *const c_char,
    properties: Items<*const c_char>,
}

/// A change outside the document.
#[repr(C)]
pub struct CSideEffect {
    kind: *const c_char,
    text: *const c_char,
    class_id: *const c_char,
    name: *const c_char,
    count: u64,
    device: u64,
    document: u64,
    module: *const c_char,
    from: *const c_char,
    to: *const c_char,
}

/// A database variable with a value that the device does not permit.
#[repr(C)]
pub struct CWrongVariable {
    name: *const c_char,
    reason: *const c_char,
}

/// What a deployment of a document would change.
#[repr(C)]
pub struct COnboardingPreview {
    requested: Items<CEntry>,
    previous_state: *const c_char,
    previous: Items<CEntry>,
    observed_state: *const c_char,
    observed: Items<CEntry>,
    refusal_code: *const c_char,
    refusal_reasons: Items<*const c_char>,
    known_classes: Items<*const c_char>,
    possible_restores_known: bool,
    possible_restores: Items<CEntry>,
    side_effects: Items<CSideEffect>,
    side_effects_known: bool,
    unknown_variables: Items<*const c_char>,
    wrong_variables: Items<CWrongVariable>,
}

fn entries(arena: &mut Arena, json: &Json, member: &str) -> Outcome<Items<CEntry>> {
    let mut entries = Vec::new();
    if !json[member].is_null() {
        for one in json.list(member)? {
            entries.push(CEntry {
                class_id: arena.text(one.word("class")?),
                name: arena.maybe(one.maybe_word("name")?),
                properties: arena.texts(one.words("properties")?),
            });
        }
    }
    Ok(arena.items(entries))
}

fn side_effect(arena: &mut Arena, json: &Json) -> Outcome<CSideEffect> {
    Ok(CSideEffect {
        kind: arena.text(json.word("kind")?),
        text: arena.text(json.word("text")?),
        class_id: arena.maybe(json.maybe_word("class")?),
        name: arena.maybe(json.maybe_word("name")?),
        count: json.maybe_number("count")?.unwrap_or_default(),
        device: json.maybe_number("device")?.unwrap_or_default(),
        document: json.maybe_number("document")?.unwrap_or_default(),
        module: arena.maybe(json.maybe_word("module")?),
        from: arena.maybe(json.maybe_word("from")?),
        to: arena.maybe(json.maybe_word("to")?),
    })
}

fn onboarding_preview(arena: &mut Arena, json: &Json) -> Outcome<COnboardingPreview> {
    let (previous, observed) = (&json["previous"], &json["observed"]);
    let reasons = match &observed["reasons"] {
        Json::Null => Vec::new(),
        _ => observed.words("reasons")?,
    };
    let side_effects: Outcome<Vec<_>> = json
        .list("side_effects")?
        .iter()
        .map(|one| side_effect(arena, one))
        .collect();
    let mut wrong_variables = Vec::new();
    for (name, reason) in json.map("wrong_variables")? {
        wrong_variables.push(CWrongVariable {
            name: arena.text(name),
            reason: arena.text(reason.as_str().ok_or_else(|| wrong("wrong_variables"))?),
        });
    }
    Ok(COnboardingPreview {
        requested: entries(arena, json, "requested")?,
        previous_state: arena.text(previous.word("state")?),
        previous: entries(arena, previous, "entries")?,
        observed_state: arena.text(observed.word("state")?),
        observed: entries(arena, observed, "entries")?,
        refusal_code: arena.maybe(observed.maybe_word("code")?),
        refusal_reasons: arena.texts(reasons),
        known_classes: arena.texts(json.words("known_classes")?),
        possible_restores_known: !json["possible_restores"].is_null(),
        possible_restores: entries(arena, json, "possible_restores")?,
        side_effects: arena.items(side_effects?),
        side_effects_known: json.flag("side_effects_known")?,
        unknown_variables: arena.texts(json.words("unknown_variables")?),
        wrong_variables: arena.items(wrong_variables),
    })
}

/// A value on the device or in the document.
#[repr(C)]
pub struct COnboardingValue {
    state: u32,
    value: CValue,
}

/// A native field that the document sets.
#[repr(C)]
pub struct COnboardingField {
    paths: Items<*const c_char>,
    key: *const KeyHandle,
    field: *const c_char,
    effect: *const c_char,
    reason: *const c_char,
    now: *const COnboardingValue,
    after: *const COnboardingValue,
}

/// A property that the library knows no native field for.
#[repr(C)]
pub struct CUnmapped {
    class_id: *const c_char,
    path: *const c_char,
}

/// Each native field that a document sets.
#[repr(C)]
pub struct COnboardingChanges {
    fields: Items<COnboardingField>,
    unmapped: Items<CUnmapped>,
}

fn onboarding_value(arena: &mut Arena, json: &Json) -> Outcome<*const COnboardingValue> {
    if json.is_null() {
        return Ok(ptr::null());
    }
    let state = match json.word("state")? {
        "known" => FIELD_KNOWN,
        "null" => FIELD_NULL,
        "unset" => FIELD_UNSET,
        "unread" => FIELD_UNREAD,
        "opaque" => FIELD_OPAQUE,
        _ => return Err(wrong("state")),
    };
    let value = arena.value(&json["value"]);
    Ok(arena.one(COnboardingValue { state, value }))
}

fn onboarding_changes(arena: &mut Arena, json: &Json) -> Outcome<COnboardingChanges> {
    let mut fields = Vec::new();
    for one in json.list("fields")? {
        fields.push(COnboardingField {
            paths: arena.texts(one.words("paths")?),
            key: arena.key(&one["key"])?,
            field: arena.text(one.word("field")?),
            effect: arena.text(one.word("effect")?),
            reason: arena.maybe(one.maybe_word("reason")?),
            now: onboarding_value(arena, &one["now"])?,
            after: onboarding_value(arena, &one["after"])?,
        });
    }
    let mut unmapped = Vec::new();
    for one in json.list("unmapped")? {
        unmapped.push(CUnmapped {
            class_id: arena.text(one.word("class")?),
            path: arena.text(one.word("path")?),
        });
    }
    Ok(COnboardingChanges {
        fields: arena.items(fields),
        unmapped: arena.items(unmapped),
    })
}

report!(
    /// Reads the JSON of `bigip_device_onboarding_preview`.
    bigip_onboarding_preview_parse,
    bigip_onboarding_preview_free,
    COnboardingPreview,
    onboarding_preview
);
report!(
    /// Reads the JSON of `bigip_device_onboarding_changes`.
    bigip_onboarding_changes_parse,
    bigip_onboarding_changes_free,
    COnboardingChanges,
    onboarding_changes
);

// Workloads and statistics

/// The state of one object of a workload.
#[repr(C)]
pub struct CObjectStatus {
    key: *const KeyHandle,
    state: *const c_char,
    no_status: *const c_char,
    availability: *const c_char,
    enabled: *const c_char,
    reason: *const c_char,
}

/// The state of each object that a workload writes.
#[repr(C)]
pub struct CWorkloadStatus {
    objects: Items<CObjectStatus>,
}

fn workload_status(arena: &mut Arena, json: &Json) -> Outcome<CWorkloadStatus> {
    let mut objects = Vec::new();
    for one in json.as_array().ok_or_else(|| wrong("objects"))? {
        objects.push(CObjectStatus {
            key: arena.key(&one["object"])?,
            state: arena.text(one.word("state")?),
            no_status: arena.maybe(one.maybe_word("no_status")?),
            availability: arena.maybe(one.maybe_word("availability")?),
            enabled: arena.maybe(one.maybe_word("enabled")?),
            reason: arena.maybe(one.maybe_word("reason")?),
        });
    }
    Ok(CWorkloadStatus {
        objects: arena.items(objects),
    })
}

/// A statistic and its value.
#[repr(C)]
pub struct CStatistic {
    id: *const c_char,
    value: CValue,
}

/// The statistics of one object at one time.
#[repr(C)]
pub struct CSample {
    key: *const KeyHandle,
    source: *const c_char,
    epoch: *const c_char,
    has_time: bool,
    time_unix_ns: i64,
    values: Items<CStatistic>,
}

/// The native name of a key, and its text.
#[repr(C)]
pub struct CNativeKey {
    name: *const c_char,
    text: *const c_char,
}

/// A native row that does not belong to one object of the view.
#[repr(C)]
pub struct CUnjoined {
    kind: *const c_char,
    keys: Items<CNativeKey>,
    matches: Items<*const KeyHandle>,
}

/// A value that does not fit its statistic.
#[repr(C)]
pub struct CRefused {
    key: *const KeyHandle,
    statistic: *const c_char,
    text: *const c_char,
}

/// The statistics of one kind.
#[repr(C)]
pub struct CStatistics {
    authority: *const c_char,
    samples: Items<CSample>,
    unjoined: Items<CUnjoined>,
    refused: Items<CRefused>,
}

fn sample(arena: &mut Arena, json: &Json) -> Outcome<CSample> {
    let time: Option<i64> = json
        .maybe_word("time_unix_ns")?
        .map(|time| time.parse().map_err(|_| wrong("time_unix_ns")))
        .transpose()?;
    let values = json
        .map("values")?
        .iter()
        .map(|(id, value)| CStatistic {
            id: arena.text(id),
            value: arena.value(value),
        })
        .collect();
    Ok(CSample {
        key: arena.key(&json["object"])?,
        source: arena.text(json.word("source")?),
        epoch: arena.maybe(json.maybe_word("epoch")?),
        has_time: time.is_some(),
        time_unix_ns: time.unwrap_or_default(),
        values: arena.items(values),
    })
}

fn statistics(arena: &mut Arena, json: &Json) -> Outcome<CStatistics> {
    let samples: Outcome<Vec<_>> = json
        .list("samples")?
        .iter()
        .map(|one| sample(arena, one))
        .collect();
    let mut unjoined = Vec::new();
    for row in json.list("unjoined")? {
        let mut keys = Vec::new();
        for (name, text) in row.map("keys")? {
            keys.push(CNativeKey {
                name: arena.text(name),
                text: arena.text(text.as_str().ok_or_else(|| wrong("keys"))?),
            });
        }
        let matches: Outcome<Vec<_>> = row
            .list("matches")?
            .iter()
            .map(|key| arena.key(key))
            .collect();
        unjoined.push(CUnjoined {
            kind: arena.text(row.word("kind")?),
            keys: arena.items(keys),
            matches: arena.items(matches?),
        });
    }
    let mut refused = Vec::new();
    for field in json.list("refused")? {
        refused.push(CRefused {
            key: arena.key(&field["object"])?,
            statistic: arena.text(field.word("statistic")?),
            text: arena.text(field.word("text")?),
        });
    }
    Ok(CStatistics {
        authority: arena.text(json.word("authority")?),
        samples: arena.items(samples?),
        unjoined: arena.items(unjoined),
        refused: arena.items(refused),
    })
}

report!(
    /// Reads the JSON of `bigip_device_workload_status`.
    bigip_workload_status_parse,
    bigip_workload_status_free,
    CWorkloadStatus,
    workload_status
);
report!(
    /// Reads the JSON of `bigip_device_statistics`.
    bigip_statistics_parse,
    bigip_statistics_free,
    CStatistics,
    statistics
);

// The state of a device

/// The answer to the first password.
#[repr(C)]
pub struct CFirstContact {
    state: *const c_char,
    http_status: u16,
}

/// What the device says about its own start.
#[repr(C)]
pub struct CReadiness {
    mcp_phase: *const c_char,
    has_config: bool,
    config: bool,
    has_license: bool,
    license: bool,
    has_provision: bool,
    provision: bool,
    configuration_ready: bool,
}

/// The licence of a device.
#[repr(C)]
pub struct CLicence {
    licensed_version: *const c_char,
    platform_id: *const c_char,
    license_end_date: *const c_char,
    service_check_date: *const c_char,
}

/// The management DNS or NTP lists.
#[repr(C)]
pub struct CNetworkSettings {
    service: *const c_char,
    has_name_servers: bool,
    name_servers: Items<*const c_char>,
    has_search: bool,
    search: Items<*const c_char>,
    has_servers: bool,
    servers: Items<*const c_char>,
}

/// A product with its version and build.
#[repr(C)]
pub struct CRelease {
    product: *const c_char,
    version: *const c_char,
    build: *const c_char,
}

/// A software image on a device.
#[repr(C)]
pub struct CImage {
    name: *const c_char,
    release: *const CRelease,
    has_verified: bool,
    verified: bool,
}

/// A boot volume.
#[repr(C)]
pub struct CVolume {
    name: *const c_char,
    has_active: bool,
    active: bool,
    release: *const CRelease,
    empty: bool,
    status: *const c_char,
}

/// The images and the boot volumes of a device.
#[repr(C)]
pub struct CInventory {
    images: Items<CImage>,
    volumes: Items<CVolume>,
}

fn first_contact(arena: &mut Arena, json: &Json) -> Outcome<CFirstContact> {
    let status = json.number("http_status")?;
    Ok(CFirstContact {
        state: arena.text(json.word("state")?),
        http_status: u16::try_from(status).map_err(|_| wrong("http_status"))?,
    })
}

fn readiness(arena: &mut Arena, json: &Json) -> Outcome<CReadiness> {
    let config = json.maybe_flag("config")?;
    let license = json.maybe_flag("license")?;
    let provision = json.maybe_flag("provision")?;
    Ok(CReadiness {
        mcp_phase: arena.maybe(json.maybe_word("mcp_phase")?),
        has_config: config.is_some(),
        config: config.unwrap_or_default(),
        has_license: license.is_some(),
        license: license.unwrap_or_default(),
        has_provision: provision.is_some(),
        provision: provision.unwrap_or_default(),
        configuration_ready: json.flag("configuration_ready")?,
    })
}

fn licence(arena: &mut Arena, json: &Json) -> Outcome<CLicence> {
    // Each member can be null, so only its name shows that this is the report.
    let mut member = |name| {
        let value = json.get(name).ok_or_else(|| wrong(name))?;
        if !value.is_null() && !value.is_string() {
            return Err(wrong(name));
        }
        Ok(arena.maybe(value.as_str()))
    };
    Ok(CLicence {
        licensed_version: member("licensed_version")?,
        platform_id: member("platform_id")?,
        license_end_date: member("license_end_date")?,
        service_check_date: member("service_check_date")?,
    })
}

fn network_settings(arena: &mut Arena, json: &Json) -> Outcome<CNetworkSettings> {
    let mut made = CNetworkSettings {
        service: ptr::null(),
        has_name_servers: false,
        name_servers: arena.items(Vec::new()),
        has_search: false,
        search: arena.items(Vec::new()),
        has_servers: false,
        servers: arena.items(Vec::new()),
    };
    let mut list = |items: Option<Vec<String>>| {
        let given = items.is_some();
        let items = items.unwrap_or_default();
        (given, arena.texts(items.iter().map(String::as_str)))
    };
    let service = match typed(json, "service")? {
        NetworkSettings::Dns {
            name_servers,
            search,
        } => {
            (made.has_name_servers, made.name_servers) = list(name_servers);
            (made.has_search, made.search) = list(search);
            "dns"
        }
        NetworkSettings::Ntp { servers } => {
            (made.has_servers, made.servers) = list(servers);
            "ntp"
        }
    };
    made.service = arena.text(service);
    Ok(made)
}

/// # Safety
/// The list is readable.
unsafe fn words_in(given: bool, items: &Items<*const c_char>, name: &str) -> Outcome<Json> {
    if !given {
        return Ok(Json::Null);
    }
    // SAFETY: the caller promises a readable list.
    let items = unsafe { array(items.first, items.count, "invalid list") }
        .map_err(|error| invalid(error.to_string()))?;
    let words: Outcome<Vec<_>> = items
        .iter()
        // SAFETY: as above.
        .map(|item| unsafe { text_in(*item, name) }.map(Json::from))
        .collect();
    Ok(words?.into())
}

/// The JSON of network lists, for a change of them. The caller frees it.
///
/// # Safety
/// Each text and list of the settings is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_network_settings_json(
    settings: Option<&CNetworkSettings>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let settings = settings.ok_or_else(|| invalid("missing network settings"))?;
        // SAFETY: the caller promises readable members.
        unsafe {
            match text_in(settings.service, "service")? {
                "dns" if !settings.has_servers => Ok(json!({
                    "service": "dns",
                    "name_servers":
                        words_in(settings.has_name_servers, &settings.name_servers, "name server")?,
                    "search": words_in(settings.has_search, &settings.search, "search domain")?,
                })),
                "ntp" if !settings.has_name_servers && !settings.has_search => Ok(json!({
                    "service": "ntp",
                    "servers": words_in(settings.has_servers, &settings.servers, "server")?,
                })),
                _ => Err(invalid(
                    "the service is dns with name_servers and search, or ntp with servers",
                )),
            }
        }
    })
}

fn inventory(arena: &mut Arena, json: &Json) -> Outcome<CInventory> {
    fn release(arena: &mut Arena, release: Option<&Release>) -> *const CRelease {
        release.map_or(ptr::null(), |release| {
            let release = CRelease {
                product: arena.text(&release.product),
                version: arena.text(&release.version),
                build: arena.text(&release.build),
            };
            arena.one(release)
        })
    }
    let found: Inventory = typed(json, "images")?;
    let images = found
        .images
        .iter()
        .map(|image| CImage {
            name: arena.text(&image.name),
            release: release(arena, image.release.as_ref()),
            has_verified: image.verified.is_some(),
            verified: image.verified.unwrap_or_default(),
        })
        .collect();
    let volumes = found
        .volumes
        .iter()
        .map(|volume| CVolume {
            name: arena.text(&volume.name),
            has_active: volume.active.is_some(),
            active: volume.active.unwrap_or_default(),
            release: release(arena, volume.release.as_ref()),
            empty: volume.empty,
            status: arena.maybe(volume.status.as_deref()),
        })
        .collect();
    Ok(CInventory {
        images: arena.items(images),
        volumes: arena.items(volumes),
    })
}

report!(
    /// Reads the JSON of `bigip_device_first_contact`.
    bigip_first_contact_parse,
    bigip_first_contact_free,
    CFirstContact,
    first_contact
);
report!(
    /// Reads the JSON of `bigip_device_baseline_readiness`.
    bigip_baseline_readiness_parse,
    bigip_baseline_readiness_free,
    CReadiness,
    readiness
);
report!(
    /// Reads the JSON of `bigip_device_license_status`.
    bigip_license_status_parse,
    bigip_license_status_free,
    CLicence,
    licence
);
report!(
    /// Reads the JSON of `bigip_device_network_settings`.
    bigip_network_settings_parse,
    bigip_network_settings_free,
    CNetworkSettings,
    network_settings
);
report!(
    /// Reads the JSON of `bigip_device_software_inventory`.
    bigip_software_inventory_parse,
    bigip_software_inventory_free,
    CInventory,
    inventory
);

// Runs

/// An object that the change of a run in doubt can have made.
#[repr(C)]
pub struct CPresent {
    key: *const KeyHandle,
    has_generation: bool,
    generation: u64,
}

/// What the device shows for a run in doubt.
#[repr(C)]
pub struct CRunEvidence {
    run: *const c_char,
    target: *const KeyHandle,
    present: Items<CPresent>,
    close_after: i64,
    digest: *const c_char,
}

/// The decision of a person to end a run.
#[repr(C)]
pub struct CRunClosure {
    actor: *const c_char,
    reason: *const c_char,
    at: i64,
    digest: *const c_char,
}

fn seconds(json: &Json, name: &str) -> Outcome<i64> {
    i64::try_from(json.number(name)?).map_err(|_| wrong(name))
}

fn run_evidence(arena: &mut Arena, json: &Json) -> Outcome<CRunEvidence> {
    let mut present = Vec::new();
    for one in json.list("present")? {
        let generation = one.maybe_number("generation")?;
        present.push(CPresent {
            key: arena.key(&one["object"])?,
            has_generation: generation.is_some(),
            generation: generation.unwrap_or_default(),
        });
    }
    Ok(CRunEvidence {
        run: arena.text(json.word("run")?),
        target: arena.key(&json["target"])?,
        present: arena.items(present),
        close_after: seconds(json, "close_after")?,
        digest: arena.text(json.word("digest")?),
    })
}

fn run_closure(arena: &mut Arena, json: &Json) -> Outcome<CRunClosure> {
    Ok(CRunClosure {
        actor: arena.text(json.word("actor")?),
        reason: arena.text(json.word("reason")?),
        at: seconds(json, "at")?,
        digest: arena.text(json.word("digest")?),
    })
}

report!(
    /// Reads the JSON of `bigip_run_review`.
    bigip_run_evidence_parse,
    bigip_run_evidence_free,
    CRunEvidence,
    run_evidence
);
report!(
    /// Reads the JSON of `bigip_run_status_closed`.
    bigip_run_closure_parse,
    bigip_run_closure_free,
    CRunClosure,
    run_closure
);
report!(
    /// Reads the JSON of `bigip_outcome_audit`.
    bigip_commit_audit_parse,
    bigip_commit_audit_free,
    CAudit,
    audit
);

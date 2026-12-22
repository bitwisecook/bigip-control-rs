// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_control::ObjectId;
use bigip_control::{
    Report,
    estate::{
        BlockReason, DeployError, Manifest, Mode, ObservationSource, Plan, PreviewAction,
        PreviewStep, ReadDiagnostic,
        fixture::{ObservedObject, Rehearsal, RehearsalResult, preview_observed},
        lifecycle::Observation,
    },
};

use bigip_control_protocol::adaptor::preview_estate;

use crate::{
    archive::{Archive, ReadState},
    control::{CallHandle, Drivers, ErrorOut, ProvidersHandle, raw},
    ffi::{Bytes, Out, OwnedText, Result, array, reply, write_view},
    object::PlanObject,
    session::Session,
};

struct Blocker {
    object: Option<Box<ObjectId>>,
    reason: String,
}

pub struct FixtureCheck(Vec<Blocker>);

pub struct FixtureOutcome {
    result: RehearsalResult,
    observed_json: Vec<Vec<u8>>,
}

impl TryFrom<RehearsalResult> for FixtureOutcome {
    type Error = serde_json::Error;

    fn try_from(result: RehearsalResult) -> serde_json::Result<Self> {
        let observed_json = result
            .observed
            .iter()
            .map(|record| match &record.observation {
                Observation::Present { value, .. } => serde_json::to_vec(value),
                _ => Ok(Vec::new()),
            })
            .collect::<serde_json::Result<_>>()?;
        Ok(Self {
            result,
            observed_json,
        })
    }
}

#[repr(C)]
pub struct FixtureBlocker {
    object: PlanObject,
    has_object: bool,
    reason: Bytes,
}

#[derive(Clone, Copy)]
#[repr(u32)]
enum FixtureMode {
    Apply = 1,
    Rollback,
    Complete,
    RolledBack,
}

impl From<Mode> for FixtureMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Apply => Self::Apply,
            Mode::Rollback => Self::Rollback,
            Mode::Complete => Self::Complete,
            Mode::RolledBack => Self::RolledBack,
        }
    }
}

#[repr(C)]
pub struct FixtureInfo {
    mode: FixtureMode,
    failure: Bytes,
    write_count: usize,
    pending_count: usize,
    observation_count: usize,
}

#[repr(C)]
pub struct Receipt {
    object: PlanObject,
    restoring: bool,
    applied: bool,
}

#[repr(C)]
pub struct FixtureObservation {
    object: PlanObject,
    state: ReadState,
    revision: Bytes,
    owner: Bytes,
    has_owner: bool,
    restorable: bool,
    configuration_json: Bytes,
}

/// # Safety
/// The document must be readable for its length.
unsafe fn rehearsal(document: &Bytes) -> Result<Rehearsal> {
    // SAFETY: the caller has the same obligation.
    Ok(serde_json::from_slice(unsafe { document.readable() }?)?)
}

/// # Safety
/// The document must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_preflight(
    document: Bytes,
    error: Out<'_, OwnedText>,
) -> Option<Box<FixtureCheck>> {
    reply(error, "fixture preflight failed", || {
        // SAFETY: the caller has the same obligation.
        let fixture = unsafe { rehearsal(&document) }?;
        let blockers = fixture
            .check()?
            .into_iter()
            .map(|error| match error {
                DeployError::Blocked { object, reason } => Blocker {
                    object: Some(object),
                    reason: Report::new(&*reason).to_string(),
                },
                other => Blocker {
                    object: None,
                    reason: Report::new(&other).to_string(),
                },
            })
            .collect();
        Ok(FixtureCheck(blockers))
    })
}

/// Releases a check. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_check_free(_: Option<Box<FixtureCheck>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_blocker_count(
    check: Option<&FixtureCheck>,
    output: Out<'_, usize>,
) -> bool {
    write_view(output, check.map(|check| check.0.len()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_blocker_at(
    check: Option<&FixtureCheck>,
    index: usize,
    output: Out<'_, FixtureBlocker>,
) -> bool {
    let blocker = check.and_then(|check| check.0.get(index));
    write_view(
        output,
        blocker.map(|blocker| FixtureBlocker {
            object: blocker.object.as_deref().map_or_default(PlanObject::from),
            has_object: blocker.object.is_some(),
            reason: blocker.reason.as_bytes().into(),
        }),
    )
}

/// # Safety
/// The document must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_rehearse(
    document: Bytes,
    error: Out<'_, OwnedText>,
) -> Option<Box<FixtureOutcome>> {
    reply(error, "fixture transaction failed", || {
        // SAFETY: the caller has the same obligation.
        let fixture = unsafe { rehearsal(&document) }?;
        Ok(fixture.run()?.try_into()?)
    })
}

/// Releases an outcome. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_outcome_free(_: Option<Box<FixtureOutcome>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_outcome_info(
    outcome: Option<&FixtureOutcome>,
    output: Out<'_, FixtureInfo>,
) -> bool {
    write_view(
        output,
        outcome.map(|FixtureOutcome { result, .. }| FixtureInfo {
            mode: result.mode.into(),
            failure: result.failure.as_deref().into(),
            write_count: result.writes.len(),
            pending_count: result.pending.len(),
            observation_count: result.observed.len(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_write_at(
    outcome: Option<&FixtureOutcome>,
    index: usize,
    output: Out<'_, Receipt>,
) -> bool {
    let write = outcome.and_then(|outcome| outcome.result.writes.get(index));
    write_view(
        output,
        write.map(|write| Receipt {
            object: (&write.object).into(),
            restoring: write.restoring,
            applied: write.applied,
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_pending_at(
    outcome: Option<&FixtureOutcome>,
    index: usize,
    output: Out<'_, PlanObject>,
) -> bool {
    let object = outcome.and_then(|outcome| outcome.result.pending.get(index));
    write_view(output, object.map(PlanObject::from))
}

impl FixtureObservation {
    fn new(observed: &ObservedObject, configuration_json: &[u8]) -> Self {
        let (state, revision, owner, restorable) = match &observed.observation {
            Observation::Unknown => (ReadState::Unknown, None, None, false),
            Observation::Absent => (ReadState::Absent, None, None, false),
            Observation::VersionedAbsent { revision } => (
                ReadState::VersionedAbsent,
                Some(revision.as_str()),
                None,
                false,
            ),
            Observation::Present {
                revision,
                owner,
                restorable,
                ..
            } => (
                ReadState::Present,
                Some(revision.as_str()),
                owner.as_deref(),
                *restorable,
            ),
        };
        Self {
            object: (&observed.id).into(),
            state,
            revision: revision.into(),
            owner: owner.into(),
            has_owner: owner.is_some(),
            restorable,
            configuration_json: configuration_json.into(),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_observation_at(
    outcome: Option<&FixtureOutcome>,
    index: usize,
    output: Out<'_, FixtureObservation>,
) -> bool {
    let observation = outcome.and_then(|outcome| {
        let observed = outcome.result.observed.get(index)?;
        let json = outcome.observed_json.get(index)?;
        Some(FixtureObservation::new(observed, json))
    });
    write_view(output, observation)
}

pub struct FixturePreview {
    steps: Vec<PreviewEntry>,
    diagnostics: Vec<ReadDiagnostic>,
}

impl FixturePreview {
    fn new(steps: Vec<PreviewStep>, diagnostics: Vec<ReadDiagnostic>) -> Self {
        Self {
            steps: steps
                .into_iter()
                .map(|step| PreviewEntry {
                    id: step.id,
                    requires: step.requires.into_iter().collect(),
                    activation: step.activation,
                    action: step.action.into(),
                    reason: step.action.reason(),
                })
                .collect(),
            diagnostics,
        }
    }
}

struct PreviewEntry {
    id: ObjectId,
    requires: Vec<ObjectId>,
    activation: bool,
    action: StepAction,
    reason: Option<BlockReason>,
}

#[repr(u32)]
#[derive(Clone, Copy)]
enum StepAction {
    Create = 1,
    Update,
    AlreadySatisfied,
    Blocked,
}

impl From<PreviewAction> for StepAction {
    fn from(action: PreviewAction) -> Self {
        match action {
            PreviewAction::Create => Self::Create,
            PreviewAction::Update => Self::Update,
            PreviewAction::AlreadySatisfied => Self::AlreadySatisfied,
            PreviewAction::Blocked(_) => Self::Blocked,
        }
    }
}

#[repr(C)]
pub struct PreviewInfo {
    object: PlanObject,
    action: StepAction,
    activation: bool,
    requires_count: usize,
    reason: Bytes,
}

/// # Safety
/// The document must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_preview(
    document: Bytes,
    error: Out<'_, OwnedText>,
) -> Option<Box<FixturePreview>> {
    reply(error, "fixture preview failed", || {
        // SAFETY: the caller has the same obligation.
        let fixture = unsafe { rehearsal(&document) }?;
        let steps = preview_observed(fixture.manifest, fixture.observed)?;
        Ok(FixturePreview::new(steps, Vec::new()))
    })
}

/// Releases a preview. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_preview_free(_: Option<Box<FixturePreview>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_preview_count(
    preview: Option<&FixturePreview>,
    output: Out<'_, usize>,
) -> bool {
    write_view(output, preview.map(|preview| preview.steps.len()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_preview_at(
    preview: Option<&FixturePreview>,
    index: usize,
    output: Out<'_, PreviewInfo>,
) -> bool {
    let step = preview.and_then(|preview| preview.steps.get(index));
    write_view(
        output,
        step.map(|step| PreviewInfo {
            object: (&step.id).into(),
            action: step.action,
            activation: step.activation,
            requires_count: step.requires.len(),
            reason: step.reason.map(BlockReason::as_str).into(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_preview_dependency_at(
    preview: Option<&FixturePreview>,
    index: usize,
    dependency: usize,
    output: Out<'_, PlanObject>,
) -> bool {
    let object = preview
        .and_then(|preview| preview.steps.get(index))
        .and_then(|step| step.requires.get(dependency));
    write_view(output, object.map(PlanObject::from))
}

#[repr(C)]
pub struct EstateReader<'a> {
    authority: Bytes,
    session: Option<&'a Session>,
    archive: Option<&'a Archive>,
}

#[repr(C)]
pub struct PreviewDiagnostic {
    object: PlanObject,
    message: Bytes,
    classification: Bytes,
    delivery: Bytes,
}

/// # Safety
/// The manifest must be readable for its length. Non-null readers must have
/// `count` entries with live handles and readable authority bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_preview_readers(
    manifest: Bytes,
    readers: *const EstateReader<'_>,
    count: usize,
    error: Out<'_, OwnedText>,
) -> Option<Box<FixturePreview>> {
    reply(error, "estate reader preview failed", || {
        // SAFETY: the caller passes a readable manifest.
        let manifest: Manifest = serde_json::from_slice(unsafe { manifest.readable() }?)?;
        // SAFETY: the caller passes null or `count` entries.
        let readers = unsafe { array(readers, count, "invalid estate reader array") }?;
        let mut sources = BTreeMap::new();
        for reader in readers {
            // SAFETY: the authority bytes of each entry are readable.
            let authority = std::str::from_utf8(unsafe { reader.authority.readable() }?)?;
            let source: &dyn ObservationSource = match (reader.session, reader.archive) {
                (Some(session), None) => &session.reader,
                (None, Some(archive)) => archive.reader(),
                _ => return Err("each authority must have one session or archive".into()),
            };
            if sources.insert(authority, source).is_some() {
                return Err(format!("duplicate estate reader for {authority}").into());
            }
        }
        let preview = Plan::build(manifest)?.preview_readers(&sources)?;
        Ok(FixturePreview::new(preview.steps, preview.diagnostics))
    })
}

/// Compares a manifest with the devices and archives of its authorities.
///
/// # Safety
/// The manifest must be readable for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_drivers_preview(
    drivers: Option<&Drivers>,
    providers: Option<&ProvidersHandle>,
    manifest: Bytes,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<FixturePreview>>>,
    error: ErrorOut<'_>,
) -> u32 {
    raw::estate(drivers, providers, call, out, error, || {
        // SAFETY: the caller passes a readable manifest.
        let manifest = unsafe { manifest.readable() }.map_err(raw::argument)?;
        let manifest: Manifest = serde_json::from_slice(manifest).map_err(raw::argument)?;
        Ok(move |drivers, providers: &_| {
            let preview = preview_estate(manifest, drivers, providers)?;
            Ok(FixturePreview::new(preview.steps, preview.diagnostics))
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_preview_diagnostic_count(
    preview: Option<&FixturePreview>,
    output: Out<'_, usize>,
) -> bool {
    write_view(output, preview.map(|preview| preview.diagnostics.len()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_preview_diagnostic_at(
    preview: Option<&FixturePreview>,
    index: usize,
    output: Out<'_, PreviewDiagnostic>,
) -> bool {
    let diagnostic = preview.and_then(|preview| preview.diagnostics.get(index));
    write_view(
        output,
        diagnostic.map(|diagnostic| PreviewDiagnostic {
            object: (&diagnostic.id).into(),
            message: diagnostic.problem.message.as_bytes().into(),
            classification: Some(diagnostic.problem.class.as_str()).into(),
            delivery: Some(diagnostic.problem.delivery.as_str()).into(),
        }),
    )
}

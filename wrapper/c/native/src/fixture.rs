// SPDX-License-Identifier: MIT

use std::{ffi::c_char, panic::catch_unwind};

use tcl_bigip_rest::{
    estate::{
        Error, Mode, PreviewAction,
        fixture::{ObservedObject, Rehearsal, RehearsalResult, preview_observed},
    },
    lifecycle::{ObjectId, Observation},
};

use crate::{Bytes, application::PlanObject, archive::ReadState, boxed_reply, write_view};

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

    fn try_from(result: RehearsalResult) -> Result<Self, Self::Error> {
        let observed_json = result
            .observed
            .iter()
            .map(|record| match &record.observation {
                Observation::Present { value, .. } => serde_json::to_vec(value),
                _ => Ok(Vec::new()),
            })
            .collect::<Result<_, _>>()?;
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
/// A nonempty document must be readable for its length. Error, if supplied, is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_preflight(
    document: Bytes,
    error: *mut *mut c_char,
) -> *mut FixtureCheck {
    let result = catch_unwind(|| {
        let fixture: Rehearsal = serde_json::from_slice(unsafe { document.readable() }?)?;
        let blockers = fixture
            .check()?
            .into_iter()
            .map(|error| match error {
                Error::Blocked { object, reason } => Blocker {
                    object: Some(object),
                    reason,
                },
                other => Blocker {
                    object: None,
                    reason: other.to_string(),
                },
            })
            .collect();
        Ok(FixtureCheck(blockers))
    });
    unsafe { boxed_reply(result, "fixture preflight failed", error) }
}

/// # Safety
/// Check is null or an owned live check allocated by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_check_free(check: *const FixtureCheck) {
    if !check.is_null() {
        drop(unsafe { Box::from_raw(check.cast_mut()) });
    }
}

/// # Safety
/// Check is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_blocker_count(
    check: *const FixtureCheck,
    output: *mut usize,
) -> bool {
    let Some(check) = (unsafe { check.as_ref() }) else {
        return false;
    };
    unsafe { write_view(output, check.0.len()) }
}

/// # Safety
/// Check is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_blocker_at(
    check: *const FixtureCheck,
    index: usize,
    output: *mut FixtureBlocker,
) -> bool {
    let Some(blocker) = (unsafe { check.as_ref() }).and_then(|check| check.0.get(index)) else {
        return false;
    };
    unsafe {
        write_view(
            output,
            FixtureBlocker {
                object: blocker
                    .object
                    .as_deref()
                    .map_or_else(PlanObject::default, PlanObject::from),
                has_object: blocker.object.is_some(),
                reason: blocker.reason.as_bytes().into(),
            },
        )
    }
}

/// # Safety
/// A nonempty document must be readable for its length. Error, if supplied, is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_rehearse(
    document: Bytes,
    error: *mut *mut c_char,
) -> *mut FixtureOutcome {
    let result = catch_unwind(|| {
        let fixture: Rehearsal = serde_json::from_slice(unsafe { document.readable() }?)?;
        Ok(FixtureOutcome::try_from(fixture.run()?)?)
    });
    unsafe { boxed_reply(result, "fixture transaction failed", error) }
}

/// # Safety
/// Outcome is null or an owned live outcome allocated by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_outcome_free(outcome: *const FixtureOutcome) {
    if !outcome.is_null() {
        drop(unsafe { Box::from_raw(outcome.cast_mut()) });
    }
}

/// # Safety
/// Outcome is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_outcome_info(
    outcome: *const FixtureOutcome,
    output: *mut FixtureInfo,
) -> bool {
    let Some(outcome) = (unsafe { outcome.as_ref() }) else {
        return false;
    };
    let result = &outcome.result;
    unsafe {
        write_view(
            output,
            FixtureInfo {
                mode: result.mode.into(),
                failure: text(result.failure.as_deref()),
                write_count: result.writes.len(),
                pending_count: result.pending.len(),
                observation_count: result.observed.len(),
            },
        )
    }
}

/// # Safety
/// Outcome is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_write_at(
    outcome: *const FixtureOutcome,
    index: usize,
    output: *mut Receipt,
) -> bool {
    let Some(write) =
        (unsafe { outcome.as_ref() }).and_then(|outcome| outcome.result.writes.get(index))
    else {
        return false;
    };
    unsafe {
        write_view(
            output,
            Receipt {
                object: (&write.object).into(),
                restoring: write.restoring,
                applied: write.applied,
            },
        )
    }
}

/// # Safety
/// Outcome is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_pending_at(
    outcome: *const FixtureOutcome,
    index: usize,
    output: *mut PlanObject,
) -> bool {
    let Some(object) =
        (unsafe { outcome.as_ref() }).and_then(|outcome| outcome.result.pending.get(index))
    else {
        return false;
    };
    unsafe { write_view(output, object.into()) }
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
            revision: text(revision),
            owner: text(owner),
            has_owner: owner.is_some(),
            restorable,
            configuration_json: configuration_json.into(),
        }
    }
}

fn text(value: Option<&str>) -> Bytes {
    value.map_or_else(Bytes::default, |value| value.as_bytes().into())
}

/// # Safety
/// Outcome is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_observation_at(
    outcome: *const FixtureOutcome,
    index: usize,
    output: *mut FixtureObservation,
) -> bool {
    let Some(outcome) = (unsafe { outcome.as_ref() }) else {
        return false;
    };
    let Some(observed) = outcome.result.observed.get(index) else {
        return false;
    };
    let Some(json) = outcome.observed_json.get(index) else {
        return false;
    };
    unsafe { write_view(output, FixtureObservation::new(observed, json)) }
}

pub struct FixturePreview(Vec<PreviewEntry>);

struct PreviewEntry {
    id: ObjectId,
    requires: Vec<ObjectId>,
    activation: bool,
    action: StepAction,
    reason: Option<&'static str>,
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
            PreviewAction::Blocked => Self::Blocked,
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
/// A nonempty document must be readable for its length. Error, if supplied, is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_preview(
    document: Bytes,
    error: *mut *mut c_char,
) -> *mut FixturePreview {
    let result = catch_unwind(|| {
        let fixture: Rehearsal = serde_json::from_slice(unsafe { document.readable() }?)?;
        let steps = preview_observed(fixture.manifest, fixture.observed)?
            .into_iter()
            .map(|step| PreviewEntry {
                id: step.id,
                requires: step.requires.into_iter().collect(),
                activation: step.activation,
                action: step.action.into(),
                reason: step.reason,
            })
            .collect();
        Ok(FixturePreview(steps))
    });
    unsafe { boxed_reply(result, "fixture preview failed", error) }
}

/// # Safety
/// Preview is null or an owned live preview allocated by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_preview_free(preview: *const FixturePreview) {
    if !preview.is_null() {
        drop(unsafe { Box::from_raw(preview.cast_mut()) });
    }
}

/// # Safety
/// Preview is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_preview_count(
    preview: *const FixturePreview,
    output: *mut usize,
) -> bool {
    let Some(preview) = (unsafe { preview.as_ref() }) else {
        return false;
    };
    unsafe { write_view(output, preview.0.len()) }
}

/// # Safety
/// Preview is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_preview_at(
    preview: *const FixturePreview,
    index: usize,
    output: *mut PreviewInfo,
) -> bool {
    let Some(step) = (unsafe { preview.as_ref() }).and_then(|preview| preview.0.get(index)) else {
        return false;
    };
    unsafe {
        write_view(
            output,
            PreviewInfo {
                object: (&step.id).into(),
                action: step.action,
                activation: step.activation,
                requires_count: step.requires.len(),
                reason: text(step.reason),
            },
        )
    }
}

/// # Safety
/// Preview is null or live. A non-null output is writable and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_preview_dependency_at(
    preview: *const FixturePreview,
    index: usize,
    dependency: usize,
    output: *mut PlanObject,
) -> bool {
    let Some(object) = (unsafe { preview.as_ref() })
        .and_then(|preview| preview.0.get(index))
        .and_then(|step| step.requires.get(dependency))
    else {
        return false;
    };
    unsafe { write_view(output, object.into()) }
}

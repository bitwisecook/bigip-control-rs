// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Journal-only admission for a directly fenced `ConfigSync` writer switch.

use bigip_adaptor::port::{Fence, Guarantee};
use bigip_adaptor::{Preview, appliance};
use bigip_call::{Call, Class, Problem, RunRef};
use bigip_planner::Edit;

use crate::estate::{
    EstateState, ReleasePolicy, approved_inverse, group_compensation_at,
    independent_compensation_at,
};
use crate::{Executor, RunRecord};

const FORWARD: &str = "config-sync-deferred-switch";
const INVERSE: &str = "config-sync-deferred-inverse";
const INDEPENDENT_INVERSE: &str = "estate-deferred-independent-inverse";

impl Executor<'_> {
    /// Checks the exact-build forward and inverse capability of a group revert
    /// before an independent participant can prepare.
    ///
    /// # Errors
    /// The build, route, or forward preview cannot support compensation.
    pub fn qualify_deferred_group_revert(
        &self,
        call: &Call,
        preview: &Preview,
    ) -> Result<(), Problem> {
        let unit = deferred_unit(preview)
            .filter(|_| self.store.durable())
            .ok_or_else(|| unqualified(self.appliance.authority()))?;
        preview.admit_irreversible(false, call)?;
        self.qualify_deferred_route(call, unit, FORWARD)?;
        self.qualify_deferred_route(call, unit, INVERSE)
    }

    /// Journals one direct group switch without staging anything on the device.
    /// The owning coordinator may drive it only after its durable decision.
    ///
    /// # Errors
    /// The draft is not exactly one qualified direct fenced unit, its build
    /// has no reviewed capability for deferred dispatch, or the journal fails.
    pub fn admit_deferred_group_switch(
        &self,
        call: &Call,
        request_id: &str,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<RunRef, Problem> {
        let unsupported = || unqualified(self.appliance.authority());
        let estate = self
            .estate
            .filter(|id| !id.is_empty())
            .ok_or_else(unsupported)?;
        let unit = deferred_unit(preview)
            .filter(|_| self.store.durable())
            .ok_or_else(unsupported)?;
        self.qualify_deferred_route(call, unit, FORWARD)?;
        let denied = || {
            Problem::new(
                Class::Conflict,
                "bigip.run.prepared",
                "the deferred switch is not an authorized participant of this ConfigSync retry stage",
            )
            .device(self.appliance.authority())
        };
        let record = self.store.get_estate(estate)?.ok_or_else(denied)?;
        if record.compensation.is_some()
            || !matches!(record.policy, ReleasePolicy::Retry | ReleasePolicy::Revert)
        {
            return Err(denied());
        }
        if record.policy == ReleasePolicy::Revert {
            preview.admit_irreversible(false, call)?;
            self.qualify_deferred_route(call, unit, INVERSE)?;
        }
        let mut allowed = false;
        for participant in &record.participants {
            if participant.authority != self.appliance.authority() || participant.sync.is_none() {
                continue;
            }
            if matches!(record.state, EstateState::Preparing | EstateState::Prepared)
                && record.decision.is_none()
                && participant.request_id == request_id
            {
                allowed = true;
                break;
            }
            if record.policy == ReleasePolicy::Retry
                && record.state == EstateState::Decided
                && record.decision.is_some()
                && participant.retries.is_empty()
                && participant.retry_intent.is_some()
                && request_id == format!("{}/retry", participant.request_id)
                && let Some(original) = &participant.run
                && let Some(original) = self.store.get(original)?
                && original.deferred_estate.as_deref() == Some(estate)
                && original.request_id == participant.request_id
                && original.authority == participant.authority
                && matches!(
                    original.state,
                    crate::RunState::Refused | crate::RunState::NotCommitted
                )
            {
                allowed = true;
                break;
            }
        }
        if !allowed {
            return Err(denied());
        }
        self.admit_with(request_id, preview, edits, None, Some(estate))
    }

    /// Journals a direct group inverse on its separately qualified route.
    ///
    /// The caller must bind the returned run to the compensation record
    /// before it can dispatch.
    ///
    /// # Errors
    /// The build, inverse draft or compensation decision does not qualify.
    pub fn admit_deferred_group_inverse(
        &self,
        call: &Call,
        index: usize,
        request_id: &str,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<RunRef, Problem> {
        let unsupported = || unqualified(self.appliance.authority());
        let estate = self.estate.ok_or_else(unsupported)?;
        let unit = deferred_unit(preview)
            .filter(|_| self.store.durable())
            .ok_or_else(unsupported)?;
        self.qualify_deferred_route(call, unit, INVERSE)?;
        let denied = || deferred_denied(self.appliance.authority());
        let record = self.store.get_estate(estate)?.ok_or_else(denied)?;
        let participant = group_compensation_at(&record, index).ok_or_else(denied)?;
        if participant.authority != self.appliance.authority()
            || participant.revert.is_some()
            || participant
                .run
                .as_ref()
                .is_none_or(|run| request_id != format!("revert-{run}"))
        {
            return Err(denied());
        }
        self.admit_with(request_id, preview, edits, None, Some(estate))
    }

    /// Journals one independent inverse whose forward after-image still matches.
    ///
    /// Dispatch requires a separate exact-build capability and a durable estate binding.
    ///
    /// # Errors
    /// The current revision, inverse, ownership, or appliance is unqualified.
    pub fn admit_deferred_independent_inverse(
        &self,
        call: &Call,
        index: usize,
        request_id: &str,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<RunRef, Problem> {
        let unsupported = || unqualified(self.appliance.authority());
        let estate = self.estate.ok_or_else(unsupported)?;
        let unit = deferred_unit(preview)
            .filter(|_| self.store.durable())
            .ok_or_else(unsupported)?;
        self.qualify_deferred_route(call, unit, INDEPENDENT_INVERSE)?;
        let denied = || deferred_denied(self.appliance.authority());
        let record = self.store.get_estate(estate)?.ok_or_else(denied)?;
        let participant = independent_compensation_at(&record, index).ok_or_else(denied)?;
        let source_id = participant.run.as_deref().ok_or_else(denied)?;
        let source = self.store.get(source_id)?.ok_or_else(denied)?;
        if participant.authority != self.appliance.authority()
            || participant.revert.is_some()
            || request_id != format!("revert-{source_id}")
            || source.authority != participant.authority
            || source.request_id != participant.request_id
            || source.owner.as_deref() != self.owner
            || source.state != crate::RunState::Committed
            || source.winner.is_none()
            || source.cause.is_some()
            || source.creation_claims.is_some()
        {
            return Err(denied());
        }
        let [forward] = source.units.as_slice() else {
            return Err(unsupported());
        };
        let forward = bigip_adaptor::port::Unit::from_json(forward)?;
        let matches_forward = self.appliance.writes().is_some_and(|writes| {
            matches!(
                bigip_adaptor::port::verify(
                    writes.source.as_ref(), call, &forward, source.winner.as_deref().unwrap_or_default()
                ),
                bigip_adaptor::port::Outcome::Committed { readback, .. }
                    if readback.drift.is_empty() && readback.clear.is_empty()
                        && readback.digest.is_some() && readback.digest == source.readback
                        && readback.revision.is_some() && readback.revision == unit.baseline
            )
        });
        if !forward.joined.is_empty()
            || forward.key != unit.key
            || forward.route != unit.route
            || forward.inverse() != unit.operations
            || !matches_forward
        {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the independent inverse does not match the owned forward after-image",
            )
            .device(self.appliance.authority()));
        }
        preview.admit_irreversible(false, call)?;
        self.admit_with(request_id, preview, edits, None, Some(estate))
    }

    pub(crate) fn check_deferred_dispatch(
        &self,
        call: &Call,
        run: &RunRecord,
    ) -> Result<(), Problem> {
        let Some(id) = run.deferred_estate.as_deref() else {
            return Ok(());
        };
        let denied = || deferred_denied(&run.authority);
        if self.estate != Some(id) {
            return Err(denied());
        }
        let estate = self
            .store
            .get_estate(id)?
            .filter(|estate| estate.state == EstateState::Decided && estate.decision.is_some())
            .ok_or_else(denied)?;
        let operation = if estate.compensation.is_some() {
            estate
                .participants
                .iter()
                .enumerate()
                .find_map(|(index, participant)| {
                    (participant.authority == run.authority
                        && approved_inverse(&estate, index) == Some(run.id.as_str()))
                    .then_some(if participant.sync.is_some() {
                        INVERSE
                    } else {
                        INDEPENDENT_INVERSE
                    })
                })
        } else {
            estate
                .participants
                .iter()
                .any(|participant| {
                    participant.authority == run.authority
                        && participant.sync.is_some()
                        && if participant.retries.is_empty() {
                            participant.run.as_deref() == Some(&run.id)
                                && participant.request_id == run.request_id
                        } else {
                            participant.retry_intent.is_some()
                                && participant.retries.last() == Some(&run.id)
                                && run.request_id == format!("{}/retry", participant.request_id)
                        }
                })
                .then_some(FORWARD)
        }
        .ok_or_else(denied)?;
        if run.attempts.iter().all(|attempt| attempt.receipt.is_none()) {
            let [stored] = run.units.as_slice() else {
                return Err(unqualified(&run.authority));
            };
            self.qualify_deferred_route(
                call,
                &bigip_adaptor::port::Unit::from_json(stored)?,
                operation,
            )?;
        }
        Ok(())
    }

    fn qualify_deferred_route(
        &self,
        call: &Call,
        unit: &bigip_adaptor::port::Unit,
        operation: &str,
    ) -> Result<(), Problem> {
        let unsupported = || unqualified(self.appliance.authority());
        let source = &self.appliance.writes().ok_or_else(unsupported)?.source;
        let identity = source.identity(call)?;
        if !appliance::capabilities().iter().any(|capability| {
            matches_route(capability, unit, operation)
                && capability.version == identity.version
                && capability.build.as_deref() == Some(&identity.build)
        }) {
            return Err(unsupported());
        }
        Ok(())
    }
}

/// Whether there is a reviewed deferred capability for the preview's unit
/// on some build. Admission still checks the connected device's exact build.
#[must_use]
pub fn has_deferred_group_route(preview: &Preview) -> bool {
    deferred_unit(preview).is_some_and(|unit| {
        appliance::capabilities()
            .iter()
            .any(|capability| matches_route(capability, unit, FORWARD))
    })
}

fn deferred_unit(preview: &Preview) -> Option<&bigip_adaptor::port::Unit> {
    let [unit] = preview.units_for_execution() else {
        return None;
    };
    (preview.is_ready()
        && preview.creation_claims.is_none()
        && unit.guarantee == Guarantee::AtomicFenced
        && !matches!(unit.fence_form(), Fence::None)
        && unit.guard.is_empty()
        && unit.joined.is_empty()
        && !unit.device_wide()
        && bigip_adaptor::cycle::cycle_of(&unit.key.kind).is_none())
    .then_some(unit)
}

fn matches_route(
    capability: &appliance::Capability,
    unit: &bigip_adaptor::port::Unit,
    operation: &str,
) -> bool {
    capability.operation == operation
        && capability.kind == unit.key.kind.path()
        && capability.route == unit.route
        && capability.build.is_some()
}

fn unqualified(authority: &str) -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.qualify.capability",
        "a deferred group switch needs an exact-build direct fenced route",
    )
    .device(authority)
}

fn deferred_denied(authority: &str) -> Problem {
    Problem::new(
        Class::Conflict,
        "bigip.run.prepared",
        "the owning ConfigSync coordinator has not authorized this deferred switch",
    )
    .device(authority)
}

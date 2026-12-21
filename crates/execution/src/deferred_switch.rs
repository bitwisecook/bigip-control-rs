// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Journal-only admission for a directly fenced `ConfigSync` writer switch.

use bigip_adaptor::port::{Fence, Guarantee};
use bigip_adaptor::{Preview, appliance};
use bigip_call::{Call, Class, Problem, RunRef};
use bigip_planner::Edit;

use crate::estate::{EstateState, ReleasePolicy};
use crate::{Executor, RunRecord};

impl Executor<'_> {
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
        self.qualify_deferred_route(call, unit)?;
        let denied = || {
            Problem::new(
                Class::Conflict,
                "bigip.run.prepared",
                "the deferred switch is not an authorized participant of this ConfigSync retry stage",
            )
            .device(self.appliance.authority())
        };
        let record = self.store.get_estate(estate)?.ok_or_else(denied)?;
        if record.compensation.is_some() || record.policy != ReleasePolicy::Retry {
            return Err(denied());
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
            if record.state == EstateState::Decided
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

    pub(crate) fn check_deferred_dispatch(
        &self,
        call: &Call,
        run: &RunRecord,
    ) -> Result<(), Problem> {
        let Some(id) = run.deferred_estate.as_deref() else {
            return Ok(());
        };
        if self.estate == Some(id)
            && self.store.get_estate(id)?.is_some_and(|estate| {
                estate.state == EstateState::Decided
                    && estate.decision.is_some()
                    && estate.compensation.is_none()
                    && estate.participants.iter().any(|participant| {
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
            })
        {
            if run.attempts.iter().all(|attempt| attempt.receipt.is_none()) {
                let [stored] = run.units.as_slice() else {
                    return Err(unqualified(&run.authority));
                };
                self.qualify_deferred_route(call, &bigip_adaptor::port::Unit::from_json(stored)?)?;
            }
            return Ok(());
        }
        Err(Problem::new(
            Class::Conflict,
            "bigip.run.prepared",
            "the owning ConfigSync coordinator has not authorized this deferred switch",
        )
        .device(&run.authority))
    }
    fn qualify_deferred_route(
        &self,
        call: &Call,
        unit: &bigip_adaptor::port::Unit,
    ) -> Result<(), Problem> {
        let unsupported = || unqualified(self.appliance.authority());
        let source = &self.appliance.writes().ok_or_else(unsupported)?.source;
        let identity = source.identity(call)?;
        if !appliance::capabilities().iter().any(|capability| {
            matches_route(capability, unit)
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
            .any(|capability| matches_route(capability, unit))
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

fn matches_route(capability: &appliance::Capability, unit: &bigip_adaptor::port::Unit) -> bool {
    capability.operation == "config-sync-deferred-switch"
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

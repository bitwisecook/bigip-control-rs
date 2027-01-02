// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The name of one real driver of a device.
//!
//! The name is in the provenance of each object that the driver gave, in its
//! errors, and in each unit that it carries. The journal keeps the unit, so a
//! later process sends the end of a run through the same driver, whatever
//! caches and lists are around it then.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::{Kind, ObjectRef, Observation};

use crate::port::{ChangeSet, Outcome, Proof, Receipt, Recorder, Step, Transactions, Unit};
use crate::{Batch, DeviceIdentity, ReadPlan, Source, View};

/// The reads of one driver, with its name.
pub struct NamedSource {
    name: String,
    source: Arc<dyn Source>,
}

impl std::fmt::Debug for NamedSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("NamedSource").field(&self.name).finish()
    }
}

impl NamedSource {
    /// The source with this name in its answers.
    #[must_use]
    pub fn new(name: &str, source: Arc<dyn Source>) -> Self {
        Self {
            name: name.into(),
            source,
        }
    }
}

/// The writes of one driver, with its name.
pub struct NamedWrites {
    name: String,
    inner: Arc<dyn Transactions>,
}

impl std::fmt::Debug for NamedWrites {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("NamedWrites").field(&self.name).finish()
    }
}

impl NamedWrites {
    /// The writes with this name in each unit.
    #[must_use]
    pub fn new(name: &str, inner: Arc<dyn Transactions>) -> Self {
        Self {
            name: name.into(),
            inner,
        }
    }

    fn check(&self, unit: &Unit) -> Result<(), Problem> {
        match &unit.driver {
            Some(driver) if *driver != self.name => {
                Err(missing(driver, std::slice::from_ref(&self.name)))
            }
            _ => Ok(()),
        }
    }

    fn named(&self, mut units: Vec<Unit>) -> Vec<Unit> {
        for unit in &mut units {
            unit.carried_by(&self.name);
        }
        units
    }
}

/// The problem of a unit whose driver the device does not have now. Another
/// driver must not finish it.
pub(crate) fn missing(driver: &str, has: &[String]) -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.recovery.driver",
        format!(
            "the {driver} driver carries this change, and the device has only: {}",
            has.join(", ")
        ),
    )
}

/// The outcome of a submit through a driver that is not there.
pub(crate) fn not_submitted(cause: Problem) -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::NotSent,
        cause,
    }
}

/// The outcome of a recovery through a driver that is not there.
pub(crate) fn unresolved(receipt: Option<&Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        receipt: receipt.cloned(),
        next_check: crate::port::next_check(),
        cause: cause.delivered(Delivery::MaybeDelivered),
    }
}

impl Source for NamedSource {
    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let mut batch = self.source.read(call, plan)?;
        batch.source.clone_from(&self.name);
        Ok(batch)
    }

    fn settled(&self) -> bool {
        self.source.settled()
    }

    fn names(&self, call: &Call, kind: &Kind) -> Result<Option<Vec<ObjectRef>>, Problem> {
        self.source.names(call, kind)
    }

    fn sees_partition(&self, call: &Call, partition: &str) -> Result<bool, Problem> {
        self.source.sees_partition(call, partition)
    }

    fn folder_owner(&self, call: &Call, folder: &str) -> Result<Option<Box<str>>, Problem> {
        self.source.folder_owner(call, folder)
    }

    fn as3_partition_owner(&self, call: &Call, partition: &str) -> Result<Option<bool>, Problem> {
        self.source.as3_partition_owner(call, partition)
    }

    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        self.source.identity(call)
    }

    fn hardware(&self, call: &Call) -> Result<Option<String>, Problem> {
        self.source.hardware(call)
    }

    fn baseline_readiness(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::Readiness>, Problem> {
        self.source.baseline_readiness(call)
    }

    fn own_fields(
        &self,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Option<BTreeSet<Box<str>>>, Problem> {
        self.source.own_fields(call, key)
    }

    fn service_states(
        &self,
        call: &Call,
        services: &[crate::baseline::services::Service],
    ) -> Result<Option<crate::baseline::services::Report>, Problem> {
        self.source.service_states(call, services)
    }

    fn license_status(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::LicenseStatus>, Problem> {
        self.source.license_status(call)
    }

    fn config_sync_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::GroupStatus>, Problem> {
        self.source.config_sync_group(call, group)
    }

    fn waf_sync_groups(&self, call: &Call) -> Result<Option<BTreeSet<String>>, Problem> {
        self.source.waf_sync_groups(call)
    }

    fn traffic_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::TrafficStatus>, Problem> {
        self.source.traffic_group(call, group)
    }

    fn persistence_count(
        &self,
        call: &Call,
        query: &crate::stats::persistence::PersistenceQuery,
    ) -> Result<Option<crate::stats::persistence::PersistenceCount>, Problem> {
        self.source.persistence_count(call, query)
    }

    fn config_sync_writer(&self) -> Option<&dyn crate::baseline::ha::GroupWriter> {
        self.source.config_sync_writer()
    }

    fn onboarding(&self) -> Option<&dyn crate::baseline::onboarding::OnboardingSource> {
        self.source.onboarding()
    }

    fn read_statistics(
        &self,
        call: &Call,
        view: &View,
        kind: &Kind,
    ) -> Result<Option<crate::stats::Joined>, Problem> {
        self.source.read_statistics(call, view, kind)
    }
}

impl Transactions for NamedWrites {
    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        Ok(self.named(self.inner.units(change)?))
    }

    fn arrange(
        &self,
        baselines: &BTreeMap<ObjectRef, Observation>,
        change: &ChangeSet,
        choices: &crate::cycle::Choices,
    ) -> Result<Vec<Unit>, Problem> {
        Ok(self.named(self.inner.arrange(baselines, change, choices)?))
    }

    fn owns(&self, unit: &Unit) -> bool {
        self.check(unit).is_ok() && self.inner.owns(unit)
    }

    fn driver_name(&self, _unit: &Unit) -> Option<String> {
        Some(self.name.clone())
    }

    fn drivers(&self) -> Vec<String> {
        vec![self.name.clone()]
    }

    fn engines(&self) -> bool {
        self.inner.engines()
    }

    fn shell(&self) -> bool {
        self.inner.shell()
    }

    fn tmsh(&self) -> bool {
        self.inner.tmsh()
    }

    fn carries_secrets(&self) -> Result<(), Problem> {
        self.inner.carries_secrets()
    }

    fn carries_secrets_for(&self, unit: &Unit) -> Result<(), Problem> {
        self.check(unit)?;
        self.inner.carries_secrets_for(unit)
    }

    fn lock(
        &self,
        call: &Call,
        op: crate::lock::LockOp<'_>,
        key: &ObjectRef,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        self.inner.lock(call, op, key, token, expiry)
    }

    fn renew(&self, call: &Call, key: &ObjectRef, token: &str, expiry: u64) -> Result<(), Problem> {
        self.inner.renew(call, key, token, expiry)
    }

    fn steal(
        &self,
        call: &Call,
        key: &ObjectRef,
        old: &str,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        self.inner.steal(call, key, old, token, expiry)
    }

    fn unlock(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<(), Problem> {
        self.inner.unlock(call, key, token)
    }

    fn holds(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<bool, Problem> {
        self.inner.holds(call, key, token)
    }

    fn holder(&self, call: &Call, key: &ObjectRef) -> Result<Option<crate::lock::Holder>, Problem> {
        self.inner.holder(call, key)
    }

    fn release_steps(&self, held: &[(ObjectRef, String)]) -> Result<Vec<Step>, Problem> {
        self.inner.release_steps(held)
    }

    fn release_steps_for(
        &self,
        unit: &Unit,
        held: &[(ObjectRef, String)],
    ) -> Result<Vec<Step>, Problem> {
        self.check(unit)?;
        self.inner.release_steps_for(unit, held)
    }

    fn compare_tenant(
        &self,
        call: &Call,
        key: &ObjectRef,
        action: &bigip_planner::as3::Action,
    ) -> Result<bigip_planner::as3::Review, Problem> {
        self.inner.compare_tenant(call, key, action)
    }

    #[cfg(feature = "document-types")]
    fn render_fast(
        &self,
        call: &Call,
        request: &bigip_application::fast::deployment::RenderRequest,
    ) -> Result<bigip_application::fast::deployment::Rendered, Problem> {
        self.inner.render_fast(call, request)
    }

    fn tidy(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: &Receipt,
        outcome: &Outcome,
    ) -> Option<Receipt> {
        self.check(unit).ok()?;
        self.inner.tidy(call, unit, attempt, receipt, outcome)
    }

    fn stage(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.check(unit)?;
        self.inner.stage(call, unit)
    }

    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        match self.check(unit) {
            Ok(()) => self.inner.submit(call, unit, run, attempt, recorder),
            Err(cause) => not_submitted(cause),
        }
    }

    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        match self.check(unit) {
            Ok(()) => self.inner.resolve(call, unit, run, attempt, receipt),
            Err(cause) => unresolved(receipt, cause),
        }
    }

    fn revoke(&self, call: &Call, unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem> {
        self.check(unit)?;
        self.inner.revoke(call, unit, receipt)
    }

    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.check(unit)?;
        self.inner.release(call, unit)
    }

    fn unstage(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.check(unit)?;
        self.inner.unstage(call, unit)
    }

    fn fence_epoch(&self, call: &Call, key: &ObjectRef) -> Result<Option<u64>, Problem> {
        self.inner.fence_epoch(call, key)
    }
}

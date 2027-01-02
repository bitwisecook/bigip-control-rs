// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The async surface of the durable estate coordinator.

use std::collections::BTreeMap;
#[cfg(not(target_family = "wasm"))]
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bigip_adaptor::{Preview, Read, View};
#[cfg(not(target_family = "wasm"))]
use bigip_application::association::Resolver;
use bigip_application::association::{self, AsyncResolver, Lookup, Report};
use bigip_call::{Call, Class, Error, Problem};

use crate::blocking::{
    self, CommitOutcome, EstateGuarantee, EstateStatus, ReleasePolicy, Rule, ServingPath, Stage,
    TrafficPlan,
};
use crate::pool;

use super::Adaptor;

/// An estate over the async adaptor.
#[derive(Clone, Debug)]
pub struct Estate {
    adaptor: Adaptor,
    inner: blocking::Estate,
}

impl Estate {
    /// Makes an estate with rules that run on each participant's preview.
    #[must_use]
    pub fn new(adaptor: Adaptor, rules: Vec<(String, Rule)>) -> Self {
        Self {
            inner: blocking::Estate::new(adaptor.0.clone(), rules),
            adaptor,
        }
    }

    /// The serving paths whose traffic switches run after the other participants.
    #[must_use]
    pub fn serving(mut self, paths: Vec<ServingPath>) -> Self {
        self.inner = self.inner.serving(paths);
        self
    }

    /// The largest number of devices of a stage that prepare at the same time.
    /// See [`blocking::Estate::parallel`].
    #[must_use]
    pub fn parallel(mut self, limit: usize) -> Self {
        self.inner = self.inner.parallel(limit);
        self
    }

    /// The serving paths of the estate.
    #[must_use]
    pub fn paths(&self) -> &[ServingPath] {
        self.inner.paths()
    }

    /// The adaptor of the estate.
    #[must_use]
    pub fn adaptor(&self) -> &Adaptor {
        &self.adaptor
    }

    /// Looks up workload associations using a blocking resolver on the SDK worker pool.
    ///
    /// # Errors
    /// As in the blocking estate lookup.
    #[cfg(not(target_family = "wasm"))]
    pub async fn workload_associations(
        &self,
        call: &Call,
        lookup: Lookup,
        resolver: Arc<dyn Resolver>,
    ) -> Result<Report, Error> {
        let (estate, call) = (self.inner.clone(), call.clone());
        let result = pool::run(move || {
            catch_unwind(AssertUnwindSafe(|| {
                estate.workload_associations(&call, lookup, resolver.as_ref())
            }))
        })
        .await;
        match result {
            Ok(answer) => answer,
            Err(panic) => resume_unwind(panic),
        }
    }

    /// Looks up workload associations through a resolver with its own async I/O.
    ///
    /// # Errors
    /// As in the blocking estate lookup.
    pub async fn workload_associations_async(
        &self,
        call: &Call,
        lookup: Lookup,
        resolver: &dyn AsyncResolver,
    ) -> Result<Report, Error> {
        call.check()?;
        self.inner.check_association_target(&lookup)?;
        let report = association::lookup_async(call, resolver, lookup).await?;
        self.inner.check_association_report(call, &report)?;
        Ok(report)
    }

    /// Loads the same read from every device of the estate. A view can have an
    /// answer that a cache kept.
    ///
    /// # Errors
    /// The work could not start. The problem of a device is in its own result.
    pub async fn load(
        &self,
        call: &Call,
        read: impl Into<Read>,
    ) -> Result<BTreeMap<String, Result<View, Error>>, Error> {
        self.load_kept(call, read, Duration::MAX).await
    }

    /// As [`Self::load`], and each device answers.
    ///
    /// # Errors
    /// As [`Self::load`].
    pub async fn load_fresh(
        &self,
        call: &Call,
        read: impl Into<Read>,
    ) -> Result<BTreeMap<String, Result<View, Error>>, Error> {
        self.load_kept(call, read, Duration::ZERO).await
    }

    /// As [`Self::load`], with answers that are less than `max_age` old.
    ///
    /// # Errors
    /// As [`Self::load`].
    pub async fn load_kept(
        &self,
        call: &Call,
        read: impl Into<Read>,
        max_age: Duration,
    ) -> Result<BTreeMap<String, Result<View, Error>>, Error> {
        let read = read.into();
        if self.adaptor.0.has_caller_sources() {
            return Ok(self.inner.load_kept(call, read, max_age));
        }
        let (estate, call) = (self.inner.clone(), call.clone());
        pool::run(move || Ok(estate.load_kept(&call, read, max_age))).await
    }

    /// Audits one expected `ConfigSync` commit against every named peer.
    ///
    /// # Errors
    /// As [`blocking::Estate::audit_config_sync`].
    pub async fn audit_config_sync(
        &self,
        call: &Call,
        audit: &crate::baseline::ha::GroupAudit,
    ) -> Result<crate::baseline::ha::Convergence, Error> {
        if self.adaptor.0.has_caller_sources() {
            return self.inner.audit_config_sync(call, audit);
        }
        let (estate, call, audit) = (self.inner.clone(), call.clone(), audit.clone());
        pool::run(move || estate.audit_config_sync(&call, &audit)).await
    }

    /// Previews one manual `ConfigSync` push from an explicitly named writer.
    ///
    /// # Errors
    /// As [`blocking::Estate::preview_config_sync`].
    pub async fn preview_config_sync(
        &self,
        call: &Call,
        intent: &crate::baseline::ha::GroupSync,
    ) -> Result<crate::baseline::ha::SyncPreview, Error> {
        if self.adaptor.0.has_caller_sources() {
            return self.inner.preview_config_sync(call, intent);
        }
        let (estate, call, intent) = (self.inner.clone(), call.clone(), intent.clone());
        pool::run(move || estate.preview_config_sync(&call, &intent)).await
    }

    /// Reads the selected writer's native cache headers for the pending revision.
    ///
    /// # Errors
    /// As [`blocking::Estate::preview_config_sync_cache`].
    pub async fn preview_config_sync_cache(
        &self,
        call: &Call,
        intent: &crate::baseline::ha::GroupSync,
    ) -> Result<crate::baseline::ha::CacheStatus, Error> {
        if self.adaptor.0.has_caller_sources() {
            return self.inner.preview_config_sync_cache(call, intent);
        }
        let (estate, call, intent) = (self.inner.clone(), call.clone(), intent.clone());
        pool::run(move || estate.preview_config_sync_cache(&call, &intent)).await
    }

    /// Applies or resumes a reviewed manual `ConfigSync` push.
    ///
    /// # Errors
    /// As [`blocking::Estate::apply_config_sync`].
    pub async fn apply_config_sync(
        &self,
        call: &Call,
        request_id: &str,
        intent: &crate::baseline::ha::GroupSync,
        accept_receiving_save: bool,
    ) -> Result<bigip_execution::config_sync::Record, Error> {
        if self.adaptor.0.has_caller_sources() {
            return self
                .inner
                .apply_config_sync(call, request_id, intent, accept_receiving_save);
        }
        let (estate, call, request_id, intent) = (
            self.inner.clone(),
            call.clone(),
            request_id.to_owned(),
            intent.clone(),
        );
        pool::run(move || {
            estate.apply_config_sync(&call, &request_id, &intent, accept_receiving_save)
        })
        .await
    }

    /// Apply or resume the fully reviewed `ConfigSync` delta.
    ///
    /// # Errors
    /// As [`blocking::Estate::apply_reviewed_config_sync`].
    pub async fn apply_reviewed_config_sync(
        &self,
        call: &Call,
        request_id: &str,
        intent: &crate::baseline::ha::GroupSync,
        approved: &crate::baseline::ha::Delta,
    ) -> Result<bigip_execution::config_sync::Record, Error> {
        if self.adaptor.0.has_caller_sources() {
            return self
                .inner
                .apply_reviewed_config_sync(call, request_id, intent, approved);
        }
        let (estate, call, request_id, intent, approved) = (
            self.inner.clone(),
            call.clone(),
            request_id.to_owned(),
            intent.clone(),
            approved.clone(),
        );
        pool::run(move || estate.apply_reviewed_config_sync(&call, &request_id, &intent, &approved))
            .await
    }

    /// Reconcile an existing exact push using peer reads. A missing request
    /// remains unknown and sends nothing.
    ///
    /// # Errors
    /// As [blocking inspection](blocking::Estate::inspect_reviewed_config_sync).
    pub async fn inspect_reviewed_config_sync(
        &self,
        call: &Call,
        request_id: &str,
        intent: &crate::baseline::ha::GroupSync,
        approved: &crate::baseline::ha::Delta,
    ) -> Result<Option<bigip_execution::config_sync::Record>, Error> {
        if self.adaptor.0.has_caller_sources() {
            return self
                .inner
                .inspect_reviewed_config_sync(call, request_id, intent, approved);
        }
        let (estate, call, request_id, intent, approved) = (
            self.inner.clone(),
            call.clone(),
            request_id.to_owned(),
            intent.clone(),
            approved.clone(),
        );
        pool::run(move || {
            estate.inspect_reviewed_config_sync(&call, &request_id, &intent, &approved)
        })
        .await
    }

    /// Reads the durable execution record for a `ConfigSync` request.
    ///
    /// # Errors
    /// As [`blocking::Estate::config_sync_status`].
    pub async fn config_sync_status(
        &self,
        request_id: &str,
    ) -> Result<Option<bigip_execution::config_sync::Record>, Error> {
        let (estate, request_id) = (self.inner.clone(), request_id.to_owned());
        pool::run(move || estate.config_sync_status(&request_id)).await
    }

    /// Drafts one stage of a release.
    #[must_use]
    pub fn transaction(&self, release: &str, stage: &Stage) -> EstateTransaction {
        EstateTransaction {
            inner: Arc::new(Mutex::new(self.inner.transaction(release, stage))),
        }
    }

    /// Reads the journalled status of an estate transaction.
    ///
    /// # Errors
    /// As [`blocking::Estate::status`].
    pub async fn status(&self, id: &str) -> Result<EstateStatus, Error> {
        let (estate, id) = (self.inner.clone(), id.to_owned());
        pool::run(move || estate.status(&id)).await
    }

    /// Continues unfinished estate transactions from the journal. The decision
    /// determines whether each transaction aborts or continues its switches.
    ///
    /// # Errors
    /// As [`blocking::Estate::recover`].
    pub async fn recover(&self, call: &Call) -> Result<Vec<EstateStatus>, Error> {
        if self.adaptor.0.has_caller_sources() {
            return self.inner.recover(call);
        }
        let (estate, call) = (self.inner.clone(), call.clone());
        pool::run(move || estate.recover(&call)).await
    }

    /// Ends a stage that no recovery can finish.
    ///
    /// # Errors
    /// As [`blocking::Estate::close`].
    pub async fn close(
        &self,
        call: &Call,
        id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<EstateStatus, Error> {
        if self.adaptor.0.has_caller_sources() {
            return self.inner.close(call, id, actor, reason);
        }
        let (estate, call) = (self.inner.clone(), call.clone());
        let (id, actor, reason) = (id.to_owned(), actor.to_owned(), reason.to_owned());
        pool::run(move || estate.close(&call, &id, &actor, &reason)).await
    }
}

/// The draft of one estate stage.
#[derive(Debug)]
pub struct EstateTransaction {
    inner: Arc<Mutex<blocking::EstateTransaction>>,
}

fn poisoned<T>(_: std::sync::PoisonError<T>) -> Error {
    Problem::new(
        Class::Internal,
        "bigip.estate.panic",
        "an estate transaction panicked while it held the draft",
    )
    .into()
}

impl EstateTransaction {
    /// Edits each participant's draft, synchronously and without I/O.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::edit_each`].
    pub fn edit_each(
        &mut self,
        edit: impl FnMut(&str, &mut blocking::Transaction),
    ) -> Result<(), Error> {
        self.inner.lock().map_err(poisoned)?.edit_each(edit)
    }

    /// Drafts the native workload for each authority selected by this stage.
    ///
    /// # Errors
    /// The stage has no valid binding for one or more participants.
    pub fn use_workload(
        &mut self,
        workloads: &std::collections::BTreeMap<String, crate::application::native::Workload>,
    ) -> Result<(), Error> {
        self.inner.lock().map_err(poisoned)?.use_workload(workloads)
    }

    /// Attaches a reviewed configuration-sync group to its writer draft.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::sync_group`].
    pub fn sync_group(
        &mut self,
        writer: &str,
        before: crate::baseline::ha::GroupAudit,
        traffic_group: Option<String>,
        accept_receiving_save: bool,
    ) -> Result<(), Error> {
        self.inner.lock().map_err(poisoned)?.sync_group(
            writer,
            before,
            traffic_group,
            accept_receiving_save,
        )
    }

    /// Drafts one stage of a release.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::use_traffic_stage`].
    pub fn use_traffic_stage(
        &mut self,
        stage: &crate::application::TrafficStage,
        scopes: &blocking::TrafficScopes,
        control: Arc<dyn blocking::TrafficControl>,
    ) -> Result<(), Error> {
        self.inner
            .lock()
            .map_err(poisoned)?
            .use_traffic_stage(stage, scopes, control)
    }

    /// Uses a reservation in this stage, for the objects that get its address.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::use_allocation`].
    pub fn use_allocation(
        &mut self,
        id: &str,
        binding: crate::allocation::Binding,
    ) -> Result<(), Error> {
        self.inner
            .lock()
            .map_err(poisoned)?
            .use_allocation(id, binding)
    }

    /// Reads the prior revision of every group in the stage.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::preview_sync_groups`].
    pub async fn preview_sync_groups(
        &self,
        call: &Call,
    ) -> Result<Vec<(String, crate::baseline::ha::Convergence)>, Error> {
        self.with(call, |tx, call| tx.preview_sync_groups(call))
            .await
    }

    /// Sets the policy for a participant refusal after the decision.
    ///
    /// # Errors
    /// The draft was poisoned by a panic.
    pub fn policy(&mut self, policy: ReleasePolicy) -> Result<&mut Self, Error> {
        self.inner.lock().map_err(poisoned)?.policy(policy);
        Ok(self)
    }

    /// The policy for a participant refusal after the decision.
    ///
    /// # Errors
    /// The draft was poisoned by a panic.
    pub fn release_policy(&self) -> Result<ReleasePolicy, Error> {
        Ok(self.inner.lock().map_err(poisoned)?.release_policy())
    }

    /// The traffic guarantee shown by the draft.
    ///
    /// # Errors
    /// The draft was poisoned by a panic.
    pub fn guarantee(&self) -> Result<EstateGuarantee, Error> {
        Ok(self.inner.lock().map_err(poisoned)?.guarantee())
    }

    async fn with<T: Send + 'static>(
        &self,
        call: &Call,
        work: impl FnOnce(&mut blocking::EstateTransaction, &Call) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let caller = self.inner.lock().map_err(poisoned)?.runs_on_caller();
        if caller {
            return work(&mut *self.inner.lock().map_err(poisoned)?, call);
        }
        let (inner, call) = (Arc::clone(&self.inner), call.clone());
        pool::run(move || work(&mut *inner.lock().map_err(poisoned)?, &call)).await
    }

    /// Reads which cohort of each serving path currently receives traffic.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::cohorts`].
    pub async fn cohorts(&self, call: &Call) -> Result<Vec<TrafficPlan>, Error> {
        self.with(call, |tx, call| tx.cohorts(call)).await
    }

    /// Loads and previews each participant and checks the estate rules.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::preview`].
    pub async fn preview(&mut self, call: &Call) -> Result<Vec<(String, Preview)>, Error> {
        self.with(call, blocking::EstateTransaction::preview).await
    }

    /// Prepares the stage and returns its handle before the commit decision.
    /// If the wait is dropped, worker preparation continues and recovery
    /// aborts any prepared stage whose decision was never recorded.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::prepare`].
    pub async fn prepare(&mut self, call: &Call) -> Result<PreparedEstate, Error> {
        self.with(call, blocking::EstateTransaction::prepare)
            .await
            .map(PreparedEstate)
    }

    /// Prepares, decides and switches every participant in release order.
    ///
    /// # Errors
    /// As [`blocking::EstateTransaction::commit`].
    pub async fn commit(&mut self, call: &Call) -> Result<Vec<(String, CommitOutcome)>, Error> {
        self.with(call, blocking::EstateTransaction::commit).await
    }
}

/// A stage whose participants have prepared and which has no decision yet.
#[derive(Debug)]
pub struct PreparedEstate(blocking::PreparedEstate);

impl PreparedEstate {
    /// The durable ID of the stage.
    #[must_use]
    pub fn id(&self) -> &str {
        self.0.id()
    }

    /// The status recorded during prepare. For fresh journal state use [`Estate::status`].
    #[must_use]
    pub fn status(&self) -> EstateStatus {
        self.0.status()
    }

    /// Checks the locks, records the decision and switches in release order.
    /// A dropped wait leaves the worker to finish or record its recoverable state.
    ///
    /// # Errors
    /// As [`blocking::PreparedEstate::commit`].
    pub async fn commit(self, call: &Call) -> Result<Vec<(String, CommitOutcome)>, Error> {
        if self.0.runs_on_caller() {
            return self.0.commit(call);
        }
        let (inner, call) = (self.0, call.clone());
        pool::run(move || inner.commit(&call)).await
    }

    /// Aborts all participants before the decision.
    ///
    /// # Errors
    /// As [`blocking::PreparedEstate::stop`].
    pub async fn stop(self) -> Result<EstateStatus, Error> {
        if self.0.runs_on_caller() {
            return self.0.stop();
        }
        let inner = self.0;
        pool::run(move || inner.stop()).await
    }
}

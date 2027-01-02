// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The estate: one transaction across the devices of a stage.

pub(crate) mod extension;
mod release;

use std::sync::{Arc, Mutex, PoisonError};

use bigip_control::application::native::{Document, Placement, compile_estate};
use bigip_control::baseline::ha::{GroupAudit, GroupSync};

use bigip_control::blocking::{
    self, Cohort, Estate, EstateStatus, EstateTransaction, Place, PreparedEstate, ReleasePolicy,
    Rule, ServingPath, Stage, TrafficPlan,
};
use bigip_control::{Call, Error};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::adaptor::PyAdaptor;
use crate::call::wait;
use crate::device::read_of_kinds;
use crate::error::{core, raise};
use crate::key::{Kinds, PyKey};
use crate::preview::PyPreview;
use crate::report::{config_sync, input, made};
use crate::run::PyCommitOutcome;
use crate::transaction::{PyTransaction, shared};
use crate::view::PyView;

/// The devices of one stage of a release, in the order of their commits.
#[pyclass(frozen, module = "bigip_control._native", name = "Stage")]
pub(crate) struct PyStage(Stage);

#[pymethods]
impl PyStage {
    #[new]
    fn new(name: String, devices: Vec<String>) -> Self {
        Self(Stage { name, devices })
    }

    #[getter]
    fn name(&self) -> &str {
        &self.0.name
    }

    #[getter]
    fn devices(&self) -> Vec<String> {
        self.0.devices.clone()
    }
}

/// A rule of the program: `rule(authority, preview)` returns `None`, or the
/// reason of a violation.
fn rule_of(name: String, rule: Py<PyAny>) -> (String, Rule) {
    let check: Rule = Arc::new(move |authority, preview| {
        Python::attach(|py| {
            let answer = rule
                .bind(py)
                .call1((authority, PyPreview(preview.clone())))
                .map_err(|error| error.to_string())?;
            if answer.is_none() {
                Ok(())
            } else {
                Err(answer
                    .str()
                    .map_or_else(|e| e.to_string(), |s| s.to_string()))
            }
        })
    });
    (name, check)
}

/// One cohort of a serving path: a pool of type A on the DNS device, and
/// each listener as (authority, virtual server).
#[pyclass(frozen, module = "bigip_control._native", name = "Cohort")]
pub(crate) struct PyCohort(Cohort);

#[pymethods]
impl PyCohort {
    #[new]
    fn new(pool: String, listeners: Vec<(String, String)>) -> Self {
        Self(Cohort { pool, listeners })
    }

    #[getter]
    fn pool(&self) -> &str {
        &self.0.pool
    }

    #[getter]
    fn listeners(&self) -> Vec<(String, String)> {
        self.0.listeners.clone()
    }

    fn __repr__(&self) -> String {
        format!("Cohort({})", self.0.pool)
    }
}

/// A path of the estate definition that DNS selects: the DNS device, a
/// wide IP of type A, and two cohorts.
#[pyclass(frozen, module = "bigip_control._native", name = "ServingPath")]
pub(crate) struct PyServingPath(ServingPath);

#[pymethods]
impl PyServingPath {
    #[new]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "pyo3 extracts a tuple by value"
    )]
    fn new(
        name: String,
        dns: String,
        wide_ip: String,
        cohorts: (PyRef<'_, PyCohort>, PyRef<'_, PyCohort>),
    ) -> Self {
        Self(ServingPath {
            name,
            dns,
            wide_ip,
            cohorts: [cohorts.0.0.clone(), cohorts.1.0.clone()],
        })
    }

    #[getter]
    fn name(&self) -> &str {
        &self.0.name
    }

    #[getter]
    fn dns(&self) -> &str {
        &self.0.dns
    }

    #[getter]
    fn wide_ip(&self) -> &str {
        &self.0.wide_ip
    }
}

/// Which cohort of a serving path gets the traffic now.
#[pyclass(frozen, module = "bigip_control._native", name = "TrafficPlan")]
pub(crate) struct PyTrafficPlan(TrafficPlan);

#[pymethods]
impl PyTrafficPlan {
    #[getter]
    fn path(&self) -> &str {
        &self.0.path
    }

    #[getter]
    fn dns(&self) -> &str {
        &self.0.dns
    }

    /// The cohort that gets the traffic.
    #[getter]
    fn live(&self) -> PyCohort {
        PyCohort(self.0.live.clone())
    }

    /// The cohort that gets no traffic: the devices change this one.
    #[getter]
    fn idle(&self) -> PyCohort {
        PyCohort(self.0.idle.clone())
    }
}

/// Many devices with one transaction surface, and the rules of the estate.
///
/// Each method that reads or changes devices waits on the thread of the caller, and
/// raises `RuntimeError` in a thread with a running event loop. In asyncio, call it
/// with `asyncio.to_thread()`: a cancellation then ends the wait and not the work.
/// `AsyncEstate` has only the lookup of workloads. `timeout` is a limit in seconds
/// on the wait. At the limit the method raises `TimeoutError`.
#[pyclass(frozen, module = "bigip_control._native", name = "Estate")]
pub(crate) struct PyEstate(Estate);

#[pymethods]
impl PyEstate {
    #[new]
    #[pyo3(signature = (adaptor, rules = None, *, serving = None))]
    fn new(
        adaptor: &PyAdaptor,
        rules: Option<&Bound<'_, PyDict>>,
        serving: Option<Vec<PyRef<'_, PyServingPath>>>,
    ) -> PyResult<Self> {
        let mut checks = Vec::new();
        if let Some(rules) = rules {
            for (name, rule) in rules {
                checks.push(rule_of(name.extract()?, rule.unbind()));
            }
        }
        let paths = serving
            .unwrap_or_default()
            .iter()
            .map(|path| path.0.clone())
            .collect();
        Ok(Self(Estate::new(adaptor.0.clone(), checks).serving(paths)))
    }

    /// Looks up a workload or object with an attributed, read-only resolver.
    #[pyo3(signature = (lookup, resolver, *, timeout=None))]
    fn workload_associations(
        &self,
        py: Python<'_>,
        lookup: &Bound<'_, PyAny>,
        resolver: &Bound<'_, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<Py<PyAny>> {
        let lookup = crate::association::lookup(lookup)?;
        let is_async: bool = py
            .import("bigip_control._calls")?
            .call_method1("is_async", (resolver,))?
            .extract()?;
        if is_async {
            return Err(crate::call::async_in_sync(py));
        }
        let resolver = resolver.clone().unbind();
        let estate = self.0.clone();
        let outcome = wait(
            py,
            timeout,
            false,
            || None,
            move |call| Ok(crate::association::resolve(&estate, call, lookup, resolver)),
        )?;
        crate::association::result(py, outcome)
    }

    /// The transaction of one stage of a release. Each participant has the
    /// request ID `release/stage/authority`. No I/O.
    fn transaction(&self, release: &str, stage: &PyStage) -> PyEstateTransaction {
        let tx = self.0.transaction(release, &stage.0);
        PyEstateTransaction {
            adaptor: self.0.adaptor().clone(),
            id: tx.id(),
            tx: Arc::new(Mutex::new(tx)),
        }
    }

    /// Audits one expected `ConfigSync` commit against every named peer.
    #[pyo3(signature = (target, *, timeout = None))]
    fn audit_config_sync<'py>(
        &self,
        py: Python<'py>,
        target: &Bound<'_, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let audit: GroupAudit = sync_input(target)?;
        let estate = self.0.clone();
        let caller = sync_uses_caller(&estate, &audit);
        let result = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| estate.audit_config_sync(call, &audit),
        )?;
        config_sync(py, "ConfigSyncEvidence", &result)
    }

    /// Previews one manual `ConfigSync` push from an explicitly named writer.
    #[pyo3(signature = (intent, *, timeout = None))]
    fn preview_config_sync<'py>(
        &self,
        py: Python<'py>,
        intent: &Bound<'_, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let intent: GroupSync = sync_input(intent)?;
        let estate = self.0.clone();
        let caller = sync_uses_caller(&estate, &intent.target);
        let result = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| estate.preview_config_sync(call, &intent),
        )?;
        let mut report = serde_json::json!(result);
        report["ready"] = result.ready().into();
        config_sync(py, "ConfigSyncPreview", &report)
    }

    /// Applies or resumes a reviewed manual `ConfigSync` push.
    #[pyo3(signature = (request_id, intent, *, accept_receiving_save = false, timeout = None))]
    fn apply_config_sync<'py>(
        &self,
        py: Python<'py>,
        request_id: String,
        intent: &Bound<'_, PyAny>,
        accept_receiving_save: bool,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let intent: GroupSync = sync_input(intent)?;
        let estate = self.0.clone();
        let caller = sync_uses_caller(&estate, &intent.target);
        let result = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| estate.apply_config_sync(call, &request_id, &intent, accept_receiving_save),
        )?;
        config_sync(py, "ConfigSyncRecord", &result)
    }

    /// Reads this request's durable execution record.
    fn config_sync_status<'py>(
        &self,
        py: Python<'py>,
        request_id: &str,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        let result = core(py, self.0.config_sync_status(request_id))?;
        result
            .map(|record| config_sync(py, "ConfigSyncRecord", &record))
            .transpose()
    }

    /// Takes each estate transaction of the journal that has no final state:
    /// without a decision it aborts every participant; with one it resolves
    /// each switch and continues. So it can change the devices. Call it after a
    /// restart, and after a `TimeoutError` of `prepare` or `commit`. If this call
    /// reaches its own limit, call it again.
    #[pyo3(signature = (*, timeout = None))]
    fn recover(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<Vec<PyEstateStatus>> {
        let estate = self.0.clone();
        let statuses = wait(
            py,
            timeout,
            false,
            || None,
            move |call| estate.recover(call),
        )?;
        Ok(statuses.into_iter().map(PyEstateStatus).collect())
    }

    /// Loads the same objects from each device, some at the same time. A device
    /// that fails has its error in place of its view. It reads the source even
    /// with cached drivers.
    #[pyo3(signature = (kind = None, *, keys = None, follow = Vec::new(), whole = false, partial = false, timeout = None))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn load<'py>(
        &self,
        py: Python<'py>,
        kind: Option<Kinds>,
        keys: Option<Vec<PyKey>>,
        follow: Vec<String>,
        whole: bool,
        partial: bool,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyDict>> {
        self.load_kept(py, kind, 0.0, keys, follow, whole, partial, timeout)
    }

    /// Loads the same objects from each device, allowing kept answers as
    /// `Device.load_kept` does.
    #[pyo3(signature = (kind = None, *, max_age, keys = None, follow = Vec::new(), whole = false, partial = false, timeout = None))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn load_kept<'py>(
        &self,
        py: Python<'py>,
        kind: Option<Kinds>,
        max_age: f64,
        keys: Option<Vec<PyKey>>,
        follow: Vec<String>,
        whole: bool,
        partial: bool,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let max_age = crate::connection::cache_age(max_age)?;
        let read = read_of_kinds(kind, keys, follow, whole, partial);
        if read.kinds.is_empty() && read.names.is_empty() {
            return Err(PyValueError::new_err("give a kind or keys"));
        }
        let estate = self.0.clone();
        let caller = self
            .0
            .adaptor()
            .devices()
            .iter()
            .any(|device| device.place() == Place::Caller);
        let work = move |call: &Call| Ok::<_, Error>(estate.load_kept(call, read, max_age));
        let found = PyDict::new(py);
        for (device, result) in wait(py, timeout, caller, || None, work)? {
            match result {
                Ok(view) => found.set_item(device, PyView(view))?,
                Err(error) => found.set_item(device, raise(py, &error))?,
            }
        }
        Ok(found)
    }

    /// The status of an estate transaction. It reads only the journal, so it answers
    /// while a device does not.
    fn status(&self, py: Python<'_>, id: &str) -> PyResult<PyEstateStatus> {
        core(py, self.0.status(id)).map(PyEstateStatus)
    }

    /// Ends a stage that no recovery can finish, such as one whose
    /// revert stopped because another writer changed the device. The state
    /// becomes `partial`, and other work can change the devices again. It
    /// changes no value on a device. Call `recover` first, read each device and
    /// decide on its values. The journal keeps the actor and the reason. A
    /// stage that is final stays as it is.
    ///
    /// A stage without a decision can end while a device does not answer: the
    /// message of `first_failure` then names that device, and each device that
    /// keeps a change, with the objects.
    ///
    /// Raises `ConflictError` while a push of the stage has no known result, or
    /// a run of a decided stage.
    #[pyo3(signature = (id, *, actor, reason, timeout = None))]
    fn close(
        &self,
        py: Python<'_>,
        id: String,
        actor: String,
        reason: String,
        timeout: Option<f64>,
    ) -> PyResult<PyEstateStatus> {
        let estate = self.0.clone();
        wait(
            py,
            timeout,
            false,
            || None,
            move |call| estate.close(call, &id, &actor, &reason),
        )
        .map(PyEstateStatus)
    }

    /// The estate with a limit for the devices that a stage prepares at one
    /// time. The default is 10, and a limit of 0 is 1.
    fn parallel(&self, limit: usize) -> Self {
        release::parallel(self, limit)
    }
}

/// A target or an intent of `bigip_control.config_sync`.
fn sync_input<T: serde::de::DeserializeOwned>(value: &Bound<'_, PyAny>) -> PyResult<T> {
    let wire = value.getattr("_wire").map_err(|_| {
        pyo3::exceptions::PyTypeError::new_err("expected a class of bigip_control.config_sync")
    })?;
    input(&wire.call0()?)
}

/// Gives each value by its name, as the class of `bigip_control.config_sync`.
fn sync_reports<'py>(
    py: Python<'py>,
    class: &str,
    reports: impl IntoIterator<Item = (String, impl serde::Serialize)>,
) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(py);
    for (name, report) in reports {
        out.set_item(name, config_sync(py, class, &report)?)?;
    }
    Ok(out)
}

fn sync_uses_caller(estate: &Estate, audit: &GroupAudit) -> bool {
    audit.peers.keys().any(|authority| {
        estate
            .adaptor()
            .device(authority)
            .is_ok_and(|device| device.place() == blocking::Place::Caller)
    })
}

/// The status of an estate transaction.
#[pyclass(frozen, module = "bigip_control._native", name = "EstateStatus")]
pub(crate) struct PyEstateStatus(EstateStatus);

#[pymethods]
impl PyEstateStatus {
    /// The ID in the journal.
    #[getter]
    fn id(&self) -> &str {
        &self.0.id
    }

    /// `preparing`, `prepared`, `decided`, `committed`, `aborted` or
    /// `partial`.
    #[getter]
    fn state(&self) -> &'static str {
        self.0.state.as_str()
    }

    /// The epoch of the coordinator.
    #[getter]
    fn epoch(&self) -> u64 {
        self.0.epoch
    }

    /// True once the decision `commit` is recorded.
    #[getter]
    fn decided(&self) -> bool {
        self.0.decided
    }

    /// Each group reservation and the last verified serving peer.
    #[getter]
    fn config_sync<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        sync_reports(py, "ConfigSyncReservation", self.0.sync_groups.clone())
    }

    /// Each participant with its phase, in the order of the release.
    #[getter]
    fn participants(&self) -> Vec<(String, &'static str)> {
        self.0
            .participants
            .iter()
            .map(|(authority, phase)| (authority.clone(), phase.as_str()))
            .collect()
    }

    /// The first failure: the authority, the code and the message.
    #[getter]
    fn first_failure(&self) -> Option<(String, String, String)> {
        self.0.first_failure.clone()
    }

    /// The person who ended the stage with `Estate.close`, the reason and the
    /// time.
    #[getter]
    fn closed<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        let closed = self.0.closed.as_ref();
        closed
            .map(|one| {
                let fields = (&one.actor, &one.reason, one.at);
                made(py, "bigip_control.estate", "_closure", fields)
            })
            .transpose()
    }

    fn __repr__(&self) -> String {
        format!("EstateStatus({}, {})", self.0.id, self.0.state.as_str())
    }

    /// The number and the shares of a release stage, with the version of its
    /// control. A share is before and after the stage, in basis points.
    #[getter]
    fn release_stage<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        release::release_stage(self, py)
    }
}

/// Every participant prepared, with no decision yet.
#[pyclass(frozen, module = "bigip_control._native", name = "PreparedEstate")]
pub(crate) struct PyPreparedEstate(Arc<Mutex<Option<PreparedEstate>>>);

fn taken(handle: &Mutex<Option<PreparedEstate>>) -> PyResult<PreparedEstate> {
    handle
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .ok_or_else(|| {
            pyo3::exceptions::PyRuntimeError::new_err(
                "the prepared estate was committed or stopped",
            )
        })
}

#[pymethods]
impl PyPreparedEstate {
    /// The ID in the journal.
    #[getter]
    fn id(&self) -> PyResult<String> {
        let handle = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        handle.as_ref().map(|p| p.id().to_owned()).ok_or_else(|| {
            pyo3::exceptions::PyRuntimeError::new_err(
                "the prepared estate was committed or stopped",
            )
        })
    }

    /// Records the decision, then switches each participant in the order
    /// of the release. It uses up the handle. A refusal after the decision raises
    /// `PartialError`, after the release policy acted.
    ///
    /// A `TimeoutError` before the decision asks the stage to abort at its next step.
    /// After the decision it ends only the wait, and the stage goes on. Read
    /// `estate.status()` for the result, with the ID of the stage. After a restart,
    /// `estate.recover()` continues the stage.
    #[pyo3(signature = (*, timeout = None))]
    fn commit<'py>(&self, py: Python<'py>, timeout: Option<f64>) -> PyResult<Bound<'py, PyDict>> {
        let prepared = taken(&self.0)?;
        let outcomes = wait(
            py,
            timeout,
            false,
            || None,
            move |call| prepared.commit(call),
        )?;
        let out = PyDict::new(py);
        for (authority, outcome) in outcomes {
            out.set_item(authority, PyCommitOutcome::new(outcome))?;
        }
        Ok(out)
    }

    /// Aborts before the decision: each participant removes what it staged
    /// and gives up its locks. It uses up the handle, and waits without a limit.
    /// If a device does not answer, `estate.recover()` goes on with the abort.
    fn stop(&self, py: Python<'_>) -> PyResult<PyEstateStatus> {
        let prepared = taken(&self.0)?;
        wait(py, None, false, || None, move |_| prepared.stop()).map(PyEstateStatus)
    }
}

/// One transaction across the devices of a stage.
#[pyclass(frozen, module = "bigip_control._native", name = "EstateTransaction")]
pub(crate) struct PyEstateTransaction {
    adaptor: blocking::Adaptor,
    /// Apart from the draft, so it answers while a call that reached its limit still works.
    id: String,
    tx: Arc<Mutex<EstateTransaction>>,
}

#[pymethods]
impl PyEstateTransaction {
    /// Compiles a native workload for the selected stage authorities. No I/O.
    #[pyo3(signature = (document, *, placement, request_scope = None, accept_irreversible = false))]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "PyO3 extracts the placement mapping by value"
    )]
    fn use_workload(
        &self,
        py: Python<'_>,
        document: &str,
        placement: Placement,
        request_scope: Option<String>,
        accept_irreversible: bool,
    ) -> PyResult<()> {
        let document = core(py, Document::parse(document).map_err(Into::into))?;
        let workloads = core(
            py,
            compile_estate(&document, &placement).map_err(Into::into),
        )?;
        let mut tx = self.tx.lock().unwrap_or_else(PoisonError::into_inner);
        core(
            py,
            if let Some(scope) = request_scope {
                tx.use_scoped_workload(&workloads, scope, accept_irreversible)
            } else if accept_irreversible {
                tx.use_scoped_workload(&workloads, String::new(), true)
            } else {
                tx.use_workload(&workloads)
            },
        )
    }

    /// The release and stage identifier in the estate journal.
    #[getter]
    fn id(&self) -> &str {
        &self.id
    }

    /// Reads the matching scoped workload stage from the journal.
    fn workload_status(&self, py: Python<'_>) -> PyResult<Option<PyEstateStatus>> {
        let tx = self.tx.lock().unwrap_or_else(PoisonError::into_inner);
        core(py, tx.workload_status()).map(|status| status.map(PyEstateStatus))
    }

    /// Recovers only this scoped workload stage.
    #[pyo3(signature = (*, timeout = None))]
    fn recover_workload(
        &self,
        py: Python<'_>,
        timeout: Option<f64>,
    ) -> PyResult<Option<PyEstateStatus>> {
        let tx = Arc::clone(&self.tx);
        let status = wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                tx.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .recover_workload(call)
            },
        )?;
        Ok(status.map(PyEstateStatus))
    }

    /// Binds the writer and its peers as one configuration-sync participant.
    #[pyo3(signature = (writer, before, *, traffic_group = None, accept_receiving_save = false))]
    fn sync_group(
        &self,
        py: Python<'_>,
        writer: &str,
        before: &Bound<'_, PyAny>,
        traffic_group: Option<String>,
        accept_receiving_save: bool,
    ) -> PyResult<()> {
        let before = sync_input(before)?;
        core(
            py,
            self.tx
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sync_group(writer, before, traffic_group, accept_receiving_save),
        )
    }

    /// Reads the reviewed prior group revisions through each named peer.
    #[pyo3(signature = (*, timeout = None))]
    fn preview_sync_groups<'py>(
        &self,
        py: Python<'py>,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let tx = Arc::clone(&self.tx);
        let caller = false;
        let previews = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| {
                tx.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .preview_sync_groups(call)
            },
        )?;
        sync_reports(py, "ConfigSyncEvidence", previews)
    }

    /// Calls `edit(authority, tx)` for each device of the stage, with the
    /// transaction of that device. The transaction is valid only during the
    /// call.
    fn edit_each(&self, py: Python<'_>, edit: &Bound<'_, PyAny>) -> PyResult<()> {
        let mut first: Option<PyErr> = None;
        let mut estate = self.tx.lock().unwrap_or_else(PoisonError::into_inner);
        let result = estate.edit_each(|authority, tx| {
            if first.is_some() {
                return;
            }
            let Ok(device) = self.adaptor.device(authority) else {
                return;
            };
            let taken = std::mem::replace(tx, device.transaction(None));
            let draft = shared(taken);
            if let Err(error) = edit.call1((authority, PyTransaction(Arc::clone(&draft)))) {
                first = Some(error);
            }
            let mut inner = draft.tx.lock().unwrap_or_else(PoisonError::into_inner);
            *tx = std::mem::replace(&mut *inner, device.transaction(None));
        });
        core(py, result)?;
        first.map_or(Ok(()), Err)
    }

    /// Loads each baseline, previews each device, and checks the rules of the
    /// estate. A violation raises `InvalidError` with each reason. It changes no
    /// device and writes no stage to the journal, so you can call it again.
    #[pyo3(signature = (*, timeout = None))]
    fn preview<'py>(&self, py: Python<'py>, timeout: Option<f64>) -> PyResult<Bound<'py, PyDict>> {
        self.preview_with_sync(py, timeout).map(|(plans, _)| plans)
    }

    /// Returns participant plans and prior `ConfigSync` evidence from one preview.
    #[pyo3(signature = (*, timeout = None))]
    fn preview_with_sync<'py>(
        &self,
        py: Python<'py>,
        timeout: Option<f64>,
    ) -> PyResult<(Bound<'py, PyDict>, Bound<'py, PyDict>)> {
        let tx = Arc::clone(&self.tx);
        let reviewed = wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                tx.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .preview_with_sync(call)
            },
        )?;
        let out = PyDict::new(py);
        for (authority, preview) in reviewed.participants {
            out.set_item(authority, PyPreview(preview))?;
        }
        let groups = sync_reports(py, "ConfigSyncEvidence", reviewed.config_sync)?;
        Ok((out, groups))
    }

    /// Which cohort of each serving path gets the traffic now. The edits
    /// of each device go to the idle cohort.
    #[pyo3(signature = (*, timeout = None))]
    fn cohorts(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<Vec<PyTrafficPlan>> {
        let tx = Arc::clone(&self.tx);
        let plans = wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                tx.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .cohorts(call)
            },
        )?;
        Ok(plans.into_iter().map(PyTrafficPlan).collect())
    }

    /// `atomic-for-traffic` when the estate has a serving path, else
    /// `mixed-versions`. No I/O.
    #[getter]
    fn guarantee(&self) -> &'static str {
        self.tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .guarantee()
            .as_str()
    }

    /// The release policy: `revert` (the default), `hold` or `retry`.
    #[getter]
    fn policy(&self) -> &'static str {
        self.tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .release_policy()
            .as_str()
    }

    #[setter]
    fn set_policy(&self, policy: &str) -> PyResult<()> {
        let policy = ReleasePolicy::parse(policy).ok_or_else(|| {
            pyo3::exceptions::PyValueError::new_err(format!(
                "no release policy {policy}: revert, hold or retry"
            ))
        })?;
        self.tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .policy(policy);
        Ok(())
    }

    /// Prepares each participant in parallel. This stages changes on the devices and
    /// takes their locks. A failure aborts every participant, with no effect on
    /// traffic.
    ///
    /// A `TimeoutError` gives no handle, and asks the stage to end at its next step.
    /// Call `estate.recover()`: it aborts a stage without a decision.
    #[pyo3(signature = (*, timeout = None))]
    fn prepare(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyPreparedEstate> {
        let tx = Arc::clone(&self.tx);
        let prepared = wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                tx.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .prepare(call)
            },
        )?;
        Ok(PyPreparedEstate(Arc::new(Mutex::new(Some(prepared)))))
    }

    /// Prepares each participant, records the decision, then switches each
    /// participant in the order of the stage. A refusal after the decision
    /// raises `PartialError` with each outcome, after the release policy
    /// acted.
    ///
    /// A `TimeoutError` before the decision asks the stage to abort at its next step.
    /// After the decision it ends only the wait, and the stage goes on. Read
    /// `estate.status(tx.id)` for the result. After a restart, `estate.recover()`
    /// continues the stage.
    #[pyo3(signature = (*, timeout = None))]
    fn commit<'py>(&self, py: Python<'py>, timeout: Option<f64>) -> PyResult<Bound<'py, PyDict>> {
        let tx = Arc::clone(&self.tx);
        let outcomes = wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                tx.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .commit(call)
            },
        )?;
        let out = PyDict::new(py);
        for (authority, outcome) in outcomes {
            out.set_item(authority, PyCommitOutcome::new(outcome))?;
        }
        Ok(out)
    }

    /// Compiles a native workload for the units of an estate placement. No
    /// I/O. `authorities` maps each role and unit to its reviewed authority.
    /// `names` has the names from `names_for_placement`, and `values` has the
    /// deferred inputs.
    #[pyo3(signature = (document, placement, authorities, *, names = None, values = None, request_scope = None, accept_irreversible = false))]
    #[expect(
        clippy::too_many_arguments,
        reason = "each is a keyword argument in Python"
    )]
    fn use_placement(
        &self,
        document: &str,
        placement: &Bound<'_, PyAny>,
        authorities: &Bound<'_, PyAny>,
        names: Option<&Bound<'_, PyAny>>,
        values: Option<&Bound<'_, PyAny>>,
        request_scope: Option<String>,
        accept_irreversible: bool,
    ) -> PyResult<()> {
        extension::use_placement(
            self,
            document,
            placement,
            authorities,
            names,
            values,
            request_scope,
            accept_irreversible,
        )
    }

    /// Uses a reservation in this stage, for the objects that get its
    /// address. The stage commits the reservation just before its decision.
    fn use_allocation(&self, id: &str, binding: &Bound<'_, PyAny>) -> PyResult<()> {
        extension::use_allocation(self, id, binding)
    }

    /// Drafts one stage of a release with a traffic control of the program.
    /// `scopes` maps each scope to the devices that move its traffic. Each
    /// device must have the share from before the stage, or the share that the
    /// stage gives. No I/O.
    fn use_traffic_stage(
        &self,
        stage: &Bound<'_, PyAny>,
        scopes: &Bound<'_, PyAny>,
        control: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        release::use_traffic_stage(self, stage, scopes, control)
    }
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<PyStage>()?;
    module.add_class::<PyCohort>()?;
    module.add_class::<PyServingPath>()?;
    module.add_class::<PyTrafficPlan>()?;
    module.add_class::<PyEstate>()?;
    module.add_class::<PyEstateTransaction>()?;
    module.add_class::<PyPreparedEstate>()?;
    module.add_class::<PyEstateStatus>()?;
    extension::register(module)?;
    release::register(module)
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The estate: one transaction across the devices of a stage.

use std::sync::{Arc, Mutex, PoisonError};

use bigip_control::blocking::{
    self, Cohort, Estate, EstateStatus, EstateTransaction, PreparedEstate, ReleasePolicy, Rule,
    ServingPath, Stage, TrafficPlan,
};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::adaptor::PyAdaptor;
use crate::call::wait;
use crate::error::core;
use crate::preview::PyPreview;
use crate::run::PyCommitOutcome;
use crate::transaction::{PyTransaction, shared};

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

    /// The transaction of one stage of a release. Each participant has the
    /// request ID `release/stage/authority`. No I/O.
    fn transaction(&self, release: &str, stage: &PyStage) -> PyEstateTransaction {
        PyEstateTransaction {
            adaptor: self.0.adaptor().clone(),
            tx: Arc::new(Mutex::new(self.0.transaction(release, &stage.0))),
        }
    }

    /// Takes each estate transaction of the journal that has no final state:
    /// without a decision it aborts every participant; with one it resolves
    /// each switch and continues.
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

    /// The status of an estate transaction, from the journal.
    fn status(&self, py: Python<'_>, id: &str) -> PyResult<PyEstateStatus> {
        core(py, self.0.status(id)).map(PyEstateStatus)
    }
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

    fn __repr__(&self) -> String {
        format!("EstateStatus({}, {})", self.0.id, self.0.state.as_str())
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
    /// of the release. A refusal after the decision raises `PartialError`,
    /// after the release policy acted.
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
    /// and gives up its locks.
    fn stop(&self, py: Python<'_>) -> PyResult<PyEstateStatus> {
        let prepared = taken(&self.0)?;
        core(py, prepared.stop()).map(PyEstateStatus)
    }
}

/// One transaction across the devices of a stage.
#[pyclass(frozen, module = "bigip_control._native", name = "EstateTransaction")]
pub(crate) struct PyEstateTransaction {
    adaptor: blocking::Adaptor,
    tx: Arc<Mutex<EstateTransaction>>,
}

#[pymethods]
impl PyEstateTransaction {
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
    /// estate. A violation raises `InvalidError` with each reason.
    #[pyo3(signature = (*, timeout = None))]
    fn preview<'py>(&self, py: Python<'py>, timeout: Option<f64>) -> PyResult<Bound<'py, PyDict>> {
        let tx = Arc::clone(&self.tx);
        let previews = wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                tx.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .preview(call)
            },
        )?;
        let out = PyDict::new(py);
        for (authority, preview) in previews {
            out.set_item(authority, PyPreview(preview))?;
        }
        Ok(out)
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

    /// Prepares each participant in parallel. A failure aborts every
    /// participant, with no effect on traffic.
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
    Ok(())
}

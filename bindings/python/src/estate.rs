// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The estate: one transaction across the devices of a stage.

use std::sync::{Arc, Mutex, PoisonError};

use bigip_control::blocking::{self, Estate, EstateTransaction, Rule, Stage};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::front::{PyAdaptor, PyCommitOutcome, PyPreview, PyTransaction, core, shared, wait};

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
                Err(answer.str().map_or_else(|e| e.to_string(), |s| s.to_string()))
            }
        })
    });
    (name, check)
}

/// Many devices with one transaction surface, and the rules of the estate.
#[pyclass(frozen, module = "bigip_control._native", name = "Estate")]
pub(crate) struct PyEstate(Estate);

#[pymethods]
impl PyEstate {
    #[new]
    #[pyo3(signature = (adaptor, rules = None))]
    fn new(adaptor: &PyAdaptor, rules: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let mut checks = Vec::new();
        if let Some(rules) = rules {
            for (name, rule) in rules {
                checks.push(rule_of(name.extract()?, rule.unbind()));
            }
        }
        Ok(Self(Estate::new(adaptor.0.clone(), checks)))
    }

    /// The transaction of one stage of a release. Each participant has the
    /// request ID `release/stage/authority`. No I/O.
    fn transaction(&self, release: &str, stage: &PyStage) -> PyEstateTransaction {
        PyEstateTransaction {
            adaptor: self.0.adaptor().clone(),
            tx: Arc::new(Mutex::new(self.0.transaction(release, &stage.0))),
        }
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
        let previews = wait(py, timeout, false, || None, move |call| {
            tx.lock().unwrap_or_else(PoisonError::into_inner).preview(call)
        })?;
        let out = PyDict::new(py);
        for (authority, preview) in previews {
            out.set_item(authority, PyPreview(preview))?;
        }
        Ok(out)
    }

    /// Previews, then commits each device in the order of the stage. A
    /// participant that fails stops the stage with `PartialError`, which has
    /// each outcome. `outcome.revert()` undoes one participant.
    #[pyo3(signature = (*, timeout = None))]
    fn commit<'py>(&self, py: Python<'py>, timeout: Option<f64>) -> PyResult<Bound<'py, PyDict>> {
        let tx = Arc::clone(&self.tx);
        let outcomes = wait(py, timeout, false, || None, move |call| {
            tx.lock().unwrap_or_else(PoisonError::into_inner).commit(call)
        })?;
        let out = PyDict::new(py);
        for (authority, outcome) in outcomes {
            out.set_item(authority, PyCommitOutcome::new(outcome))?;
        }
        Ok(out)
    }
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<PyStage>()?;
    module.add_class::<PyEstate>()?;
    module.add_class::<PyEstateTransaction>()?;
    Ok(())
}

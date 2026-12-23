// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A release strategy and a traffic control of the program. The data goes
//! over as JSON values, with the types of `bigip_control.release`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use bigip_control::application::{
    ReleaseView, StageIntent, Strategy, TrafficControl, TrafficScopes, TrafficStage,
};
use bigip_control::blocking::Adaptor;
use bigip_control::{Class, Edit, ObjectRef, Observation, Problem};
use pyo3::prelude::*;
use serde_json::json;

use super::extension::{input, output, raised};
use super::{PyEstate, PyEstateStatus, PyEstateTransaction};
use crate::error::core;
use crate::key::PyKey;
use crate::observation::PyObservation;
use crate::transaction::{PyTransaction, locked, shared};

/// Checks the stages of a built-in strategy, or the stages that the program
/// gives.
#[pyfunction]
#[pyo3(signature = (view, *, rollout = None, intents = None))]
fn traffic_stages<'py>(
    view: &Bound<'py, PyAny>,
    rollout: Option<&Bound<'py, PyAny>>,
    intents: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let py = view.py();
    let view: ReleaseView = input(view)?;
    let stages = if let Some(rollout) = rollout {
        view.stages(&input::<Strategy>(rollout)?)
    } else {
        let intents: Vec<StageIntent> = intents.map_or_else(|| Ok(vec![]), input)?;
        view.stages(intents.as_slice())
    };
    let stages = stages.map_err(|error| {
        let message = error.to_string();
        Problem::new(Class::Invalid, "bigip.estate.violations", message).into()
    });
    output(py, &core(py, stages)?)
}

/// A traffic control of the program.
struct PyControl {
    object: Py<PyAny>,
    version: String,
    adaptor: Adaptor,
    /// What a method raised while the program drafts the stage.
    raised: Arc<Mutex<Option<PyErr>>>,
}

impl PyControl {
    fn ask<T>(&self, work: impl FnOnce(&Bound<'_, PyAny>) -> PyResult<T>) -> Result<T, Problem> {
        Python::attach(|py| {
            work(self.object.bind(py)).map_err(|error| {
                let problem = raised(py, &error);
                self.raised
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .replace(error);
                problem
            })
        })
    }
}

impl TrafficControl for PyControl {
    fn version(&self) -> String {
        self.version.clone()
    }

    fn resources(&self, scope: &str, authority: &str) -> Result<Vec<ObjectRef>, Problem> {
        self.ask(|control| {
            let keys = control.call_method1("resources", (scope, authority))?;
            let keys: Vec<PyKey> = keys.extract()?;
            Ok(keys.into_iter().map(|key| key.0).collect())
        })
    }

    fn edits(&self, scope: &str, authority: &str, green: u16) -> Result<Vec<Edit>, Problem> {
        // The control edits a draft of its own, which nothing sends.
        let device = self
            .adaptor
            .device(authority)
            .map_err(|error| error.problem().clone())?;
        let draft = shared(device.transaction(None));
        self.ask(|control| {
            let tx = PyTransaction(Arc::clone(&draft));
            control.call_method1("edit", (scope, authority, green, tx))?;
            Ok(locked(&draft)?.edits().cloned().collect())
        })
    }

    fn share(&self, scope: &str, authority: &str, found: &[&Observation]) -> Option<u16> {
        let found: Vec<_> = found
            .iter()
            .map(|&one| PyObservation(one.clone()))
            .collect();
        Python::attach(|py| {
            let control = self.object.bind(py);
            let share = control
                .call_method1("share", (scope, authority, found))
                .and_then(|share| share.extract());
            // Without a share, the stage stops.
            share.unwrap_or_else(|error| {
                error.write_unraisable(py, Some(control));
                None
            })
        })
    }
}

#[pymethods]
impl PyEstateTransaction {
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
        let py = stage.py();
        let (stage, scopes): (TrafficStage, TrafficScopes) = (input(stage)?, input(scopes)?);
        let failure = Arc::new(Mutex::new(None));
        let control = Arc::new(PyControl {
            version: control.getattr("version")?.extract()?,
            object: control.clone().unbind(),
            adaptor: self.adaptor.clone(),
            raised: Arc::clone(&failure),
        });
        let mut tx = self.tx.lock().unwrap_or_else(PoisonError::into_inner);
        let used = tx.use_traffic_stage(&stage, &scopes, control);
        let raised = failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        raised.map_or_else(|| core(py, used), Err)
    }
}

#[pymethods]
impl PyEstate {
    /// The estate with a limit for the devices that a stage prepares at one
    /// time. The default is 10, and a limit of 0 is 1.
    fn parallel(&self, limit: usize) -> Self {
        Self(self.0.clone().parallel(limit))
    }
}

#[pymethods]
impl PyEstateStatus {
    /// The number and the shares of a release stage, with the version of its
    /// control. A share is before and after the stage, in basis points.
    #[getter]
    fn release_stage<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        let Some(stage) = &self.0.release_stage else {
            return Ok(None);
        };
        let shares: BTreeMap<_, _> = stage
            .shares
            .iter()
            .map(|(scope, (before, after))| (scope, json!({"before": before, "after": after})))
            .collect();
        let record = json!({"number": stage.number, "control": stage.control, "shares": shares});
        output(py, &record).map(Some)
    }
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(traffic_stages, module)?)
}

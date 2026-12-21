// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use bigip_control::ObjectId;
use bigip_control::{
    Report,
    application::{GateDecision, Ingress, Release, Rollout},
    estate::{
        DeployError, Mode, Pending, WeightedTarget,
        fixture::{FixtureBackend, FixtureCheckpoint, FixtureWrite},
        lifecycle::Observation,
    },
};
use pyo3::{
    exceptions::{PyKeyError, PyRuntimeError},
    prelude::*,
};

use crate::adaptor::value_error;

fn runtime_error(error: impl std::error::Error) -> PyErr {
    PyRuntimeError::new_err(Report::new(&error).to_string())
}

#[pyclass(module = "bigip_control")]
pub(crate) struct FixtureRollout {
    rollout: Rollout,
    ingress: BTreeMap<String, Ingress>,
    backend: FixtureBackend,
    checkpoint: FixtureCheckpoint,
}

#[pymethods]
impl FixtureRollout {
    /// Return a rollout in a simulated estate, with all traffic on blue.
    #[staticmethod]
    fn from_json(py: Python<'_>, manifest: &str) -> PyResult<Self> {
        PyErr::warn(
            py,
            &py.get_type::<pyo3::exceptions::PyDeprecationWarning>(),
            c"FixtureRollout is deprecated: use bigip_control.Estate(adaptor).transaction(release, \
              stage) over fixture profiles, and outcome.revert()",
            1,
        )?;
        let release: Release = serde_json::from_str(manifest).map_err(value_error)?;
        let owner = release.topology.application.clone();
        let ingress = release.ingress.clone();
        let mut values = BTreeMap::new();
        let rollout = Rollout::new(release).map_err(value_error)?;
        for stage in rollout.stages() {
            let plan = &stage.estate;
            for step in plan.steps() {
                let id = &step.object.id;
                values
                    .entry(id.clone())
                    .or_insert_with(|| Observation::Present {
                        revision: "baseline".into(),
                        owner: Some(owner.clone()),
                        value: plan
                            .allocation_before(id)
                            .unwrap_or(&step.object.desired)
                            .clone(),
                        restorable: true,
                    });
            }
        }
        Ok(Self {
            rollout,
            ingress,
            backend: FixtureBackend::new(values),
            checkpoint: FixtureCheckpoint::default(),
        })
    }

    #[getter]
    fn stage_count(&self) -> usize {
        self.rollout.stages().len()
    }

    #[getter]
    fn current_stage(&self) -> usize {
        self.rollout.current_stage().number
    }

    /// Apply the current stage. If that stage is complete, apply the next one.
    #[pyo3(signature = (*, reject_site = None, fail_verification_site = None))]
    fn apply(
        &mut self,
        reject_site: Option<&str>,
        fail_verification_site: Option<&str>,
    ) -> PyResult<RolloutOutcome> {
        let listener = |site: Option<&str>| {
            site.map(|site| self.site(site).map(|ingress| ingress.listener.clone()))
                .transpose()
        };
        let reject = listener(reject_site)?;
        let fail_verification = listener(fail_verification_site)?;
        self.backend.failures(reject, fail_verification);
        let result = self.rollout.advance(
            &mut self.backend,
            &mut self.checkpoint,
            GateDecision::Approve,
        );
        match result {
            Ok(_) => Ok(self.outcome(None, Vec::new())),
            Err(DeployError::ApplyFailed { cause, pending }) => {
                Ok(self.outcome(Some(Report::new(&*cause).to_string()), pending))
            }
            Err(error) => Err(runtime_error(error)),
        }
    }

    /// Restore the allocation from before the current stage, and return the
    /// pending objects.
    fn rollback(&mut self) -> PyResult<RolloutOutcome> {
        let pending = self
            .rollout
            .rollback(&mut self.backend, &mut self.checkpoint)
            .map_err(runtime_error)?;
        Ok(self.outcome(None, pending))
    }

    fn weights(&self, site: &str) -> PyResult<TrafficWeights> {
        let ingress = self.site(site)?;
        let Some(Observation::Present { value, .. }) = self.backend.observation(&ingress.listener)
        else {
            return Err(PyRuntimeError::new_err("fixture ingress is unavailable"));
        };
        let weights: Vec<WeightedTarget> =
            serde_json::from_value(value["traffic_allocation"].clone()).map_err(runtime_error)?;
        let weight = |id: &ObjectId| {
            weights
                .iter()
                .find(|target| &target.target == id)
                .map(|target| target.basis_points)
                .ok_or_else(|| PyRuntimeError::new_err("fixture allocation is incomplete"))
        };
        Ok(TrafficWeights {
            blue: weight(&ingress.blue)?,
            green: weight(&ingress.green)?,
        })
    }

    #[getter]
    fn writes(&self) -> Vec<WriteReceipt> {
        self.backend
            .writes()
            .iter()
            .cloned()
            .map(WriteReceipt::from)
            .collect()
    }
}

impl FixtureRollout {
    fn site(&self, site: &str) -> PyResult<&Ingress> {
        self.ingress
            .get(site)
            .ok_or_else(|| PyKeyError::new_err(site.to_owned()))
    }

    fn outcome(&self, failure: Option<String>, pending: Vec<Pending>) -> RolloutOutcome {
        RolloutOutcome {
            mode: self.rollout.mode().into(),
            failure,
            pending: pending
                .into_iter()
                .map(|row| ManagedObjectId(row.object))
                .collect(),
        }
    }
}

#[pyclass(frozen, eq, from_py_object, module = "bigip_control")]
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum RolloutMode {
    Apply,
    Rollback,
    Complete,
    RolledBack,
}

impl From<Mode> for RolloutMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Apply => Self::Apply,
            Mode::Rollback => Self::Rollback,
            Mode::Complete => Self::Complete,
            Mode::RolledBack => Self::RolledBack,
        }
    }
}

#[pyclass(frozen, from_py_object, module = "bigip_control")]
#[derive(Clone)]
pub(crate) struct ManagedObjectId(ObjectId);

#[pymethods]
impl ManagedObjectId {
    #[getter]
    fn authority(&self) -> &str {
        &self.0.authority
    }

    /// The partition: the first folder of the name, or `None` if the name
    /// is not a full path.
    #[getter]
    fn partition(&self) -> Option<&str> {
        self.0.partition()
    }

    /// The name, as the authority records it.
    #[getter]
    fn name(&self) -> &str {
        self.0.name()
    }

    /// The kind in catalogue form, such as `ltm/pool`.
    #[getter]
    fn kind(&self) -> String {
        self.0.kind().path()
    }

    /// The full path, or `None` if the name is not a full path.
    #[getter]
    fn path<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let Some(partition) = self.0.partition() else {
            return Ok(py.None().into_bound(py));
        };
        py.import("bigip_control.model")?
            .getattr("ObjectPath")?
            .call_method1("from_identity", (partition, self.0.name()))
    }
}

#[pyclass(frozen, module = "bigip_control")]
pub(crate) struct RolloutOutcome {
    #[pyo3(get)]
    mode: RolloutMode,
    #[pyo3(get)]
    failure: Option<String>,
    #[pyo3(get)]
    pending: Vec<ManagedObjectId>,
}

#[pyclass(frozen, module = "bigip_control")]
pub(crate) struct TrafficWeights {
    #[pyo3(get)]
    blue: u16,
    #[pyo3(get)]
    green: u16,
}

#[pyclass(frozen, from_py_object, module = "bigip_control")]
#[derive(Clone)]
pub(crate) struct WriteReceipt {
    #[pyo3(get)]
    object: ManagedObjectId,
    #[pyo3(get)]
    restoring: bool,
    #[pyo3(get)]
    applied: bool,
}

impl From<FixtureWrite> for WriteReceipt {
    fn from(write: FixtureWrite) -> Self {
        Self {
            object: ManagedObjectId(write.object),
            restoring: write.restoring,
            applied: write.applied,
        }
    }
}

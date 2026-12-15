// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use pyo3::{
    exceptions::{PyKeyError, PyRuntimeError, PyValueError},
    prelude::*,
};
use tcl_bigip_rest::{
    application::{GateDecision, Ingress, Release, Rollout},
    estate::{
        Error, Mode, WeightedTarget,
        fixture::{FixtureBackend, FixtureCheckpoint, FixtureWrite},
    },
    lifecycle::{ObjectId, Observation},
};

#[pyclass(module = "f5orchestrator")]
pub(crate) struct FixtureRollout {
    rollout: Rollout,
    ingress: BTreeMap<String, Ingress>,
    backend: FixtureBackend,
    checkpoint: FixtureCheckpoint,
}

#[pymethods]
impl FixtureRollout {
    /// Prepare a release over a simulated all-blue estate.
    #[staticmethod]
    fn from_json(manifest: &str) -> PyResult<Self> {
        let release: Release = serde_json::from_str(manifest)
            .map_err(|error| PyValueError::new_err(error.to_string()))?;
        let owner = release.topology.application.clone();
        let ingress = release.ingress.clone();
        let mut values = BTreeMap::new();
        let rollout =
            Rollout::new(release).map_err(|error| PyValueError::new_err(error.to_string()))?;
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

    /// Apply the current stage, advancing after a verified previous stage.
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
            Err(Error::ApplyFailed { cause, pending }) => {
                Ok(self.outcome(Some(cause.to_string()), pending))
            }
            Err(error) => Err(PyRuntimeError::new_err(error.to_string())),
        }
    }

    /// Compensate the current stage and report any unresolved objects.
    fn rollback(&mut self) -> PyResult<RolloutOutcome> {
        let pending = self
            .rollout
            .rollback(&mut self.backend, &mut self.checkpoint)
            .map_err(|error| PyRuntimeError::new_err(error.to_string()))?;
        Ok(self.outcome(None, pending))
    }

    fn weights(&self, site: &str) -> PyResult<TrafficWeights> {
        let ingress = self.site(site)?;
        let Some(Observation::Present { value, .. }) = self.backend.observation(&ingress.listener)
        else {
            return Err(PyRuntimeError::new_err("fixture ingress is unavailable"));
        };
        let weights: Vec<WeightedTarget> =
            serde_json::from_value(value["traffic_allocation"].clone())
                .map_err(|error| PyRuntimeError::new_err(error.to_string()))?;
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

    fn outcome(&self, failure: Option<String>, pending: Vec<ObjectId>) -> RolloutOutcome {
        RolloutOutcome {
            mode: self.rollout.mode().into(),
            failure,
            pending: pending.into_iter().map(ManagedObjectId).collect(),
        }
    }
}

#[pyclass(frozen, eq, from_py_object, module = "f5orchestrator")]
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

#[pyclass(frozen, from_py_object, module = "f5orchestrator")]
#[derive(Clone)]
pub(crate) struct ManagedObjectId(ObjectId);

#[pymethods]
impl ManagedObjectId {
    #[getter]
    fn authority(&self) -> &str {
        &self.0.authority
    }

    /// Partition recorded by the object's authority.
    #[getter]
    fn partition(&self) -> &str {
        &self.0.partition
    }

    /// Name recorded by the object's authority.
    #[getter]
    fn name(&self) -> &str {
        &self.0.name
    }

    /// Native object kind.
    #[getter]
    fn kind<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let kind = serde_json::to_value(self.0.kind)
            .map_err(|error| PyRuntimeError::new_err(error.to_string()))?;
        let name = kind
            .as_str()
            .ok_or_else(|| PyRuntimeError::new_err("object kind must be a string"))?;
        py.import("f5orchestrator.adaptor")?
            .getattr("ObjectKind")?
            .call1((name,))
    }

    /// Qualified Python `ObjectPath` when the authority supplied one.
    #[getter]
    fn path<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py.import("f5orchestrator.model")?
            .getattr("ObjectPath")?
            .call_method1("from_identity", (&self.0.partition, &self.0.name))
    }
}

#[pyclass(frozen, module = "f5orchestrator")]
pub(crate) struct RolloutOutcome {
    #[pyo3(get)]
    mode: RolloutMode,
    #[pyo3(get)]
    failure: Option<String>,
    #[pyo3(get)]
    pending: Vec<ManagedObjectId>,
}

#[pyclass(frozen, module = "f5orchestrator")]
pub(crate) struct TrafficWeights {
    #[pyo3(get)]
    blue: u16,
    #[pyo3(get)]
    green: u16,
}

#[pyclass(frozen, from_py_object, module = "f5orchestrator")]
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

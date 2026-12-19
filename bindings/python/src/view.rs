// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Views of a load.

use pyo3::prelude::*;

use crate::key::PyKey;
use crate::observation::{PyFieldState, PyObservation};

/// The observations of one load. It never changes, and access does no I/O.
#[pyclass(frozen, module = "bigip_control._native", name = "View")]
pub(crate) struct PyView(pub(crate) bigip_control::View);

#[pymethods]
impl PyView {
    #[getter]
    fn authority(&self) -> String {
        self.0.authority().into()
    }

    /// The observation of a key, or `None`.
    fn get(&self, key: &PyKey) -> Option<PyObservation> {
        self.0.observation(&key.0).cloned().map(PyObservation)
    }

    /// Every key.
    fn keys(&self) -> Vec<PyKey> {
        self.0.observations().keys().cloned().map(PyKey).collect()
    }

    /// True when both give the same facts, whatever their sources.
    fn same_facts(&self, other: &Self) -> bool {
        self.0.same_facts(&other.0)
    }

    /// Each field that two drivers of the device give with different
    /// values, in key order, the parts after their object.
    fn differences(&self) -> Vec<PySourceDifference> {
        self.0
            .differences()
            .iter()
            .map(|d| PySourceDifference {
                key: PyKey(d.key.clone()),
                field: d.field.to_owned(),
                kept: d.kept.cloned().map(PyFieldState),
                source: d.source.source.to_string(),
                others: d
                    .others
                    .iter()
                    .map(|(p, s)| (p.source.to_string(), PyFieldState(s.clone())))
                    .collect(),
            })
            .collect()
    }

    fn __len__(&self) -> usize {
        self.0.observations().len()
    }
}

/// One field that two drivers of a device give with different values. The
/// view keeps the value of the first driver in the order of the profile.
#[pyclass(frozen, module = "bigip_control._native", name = "SourceDifference")]
pub(crate) struct PySourceDifference {
    /// The object or the part.
    #[pyo3(get)]
    key: PyKey,
    /// The catalogue name of the field.
    #[pyo3(get)]
    field: String,
    /// The value that the view keeps.
    #[pyo3(get)]
    kept: Option<PyFieldState>,
    /// The driver of the kept value.
    #[pyo3(get)]
    source: String,
    /// The driver and the value of each other driver.
    #[pyo3(get)]
    others: Vec<(String, PyFieldState)>,
}

#[pymethods]
impl PySourceDifference {
    fn __repr__(&self) -> String {
        format!(
            "SourceDifference({:?}, {:?}, {})",
            self.key.0.to_string(),
            self.field,
            self.source
        )
    }
}

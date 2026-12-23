// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The preview of a transaction.

use bigip_control::Error as CoreError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use crate::error::raise;
use crate::value::py_json;

/// The pure preview of a transaction.
#[pyclass(frozen, module = "bigip_control._native", name = "Preview")]
pub(crate) struct PyPreview(pub(crate) bigip_control::Preview);

#[pymethods]
impl PyPreview {
    /// The changes: each object, path, value before and desired value.
    #[getter]
    fn changes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json()["differences"])
    }

    /// The units: footprint, writes, guarantee, route and native form.
    #[getter]
    fn units<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let items = self
            .0
            .units
            .iter()
            .map(|u| {
                let item = PyDict::new(py);
                item.set_item("footprint", &u.footprint)?;
                item.set_item("writes", &u.writes)?;
                item.set_item("guarantee", &u.guarantee)?;
                item.set_item("route", &u.route)?;
                item.set_item("native", &u.native)?;
                Ok(item)
            })
            .collect::<PyResult<Vec<_>>>()?;
        PyList::new(py, items)
    }

    /// The inputs that `load` must read.
    #[getter]
    fn requirements(&self) -> Vec<String> {
        self.0
            .requirements
            .iter()
            .map(|bigip_control::Requirement::Read(key)| key.to_string())
            .collect()
    }

    /// The reasons that the change cannot go on, as errors.
    #[getter]
    fn blockers(&self, py: Python<'_>) -> Vec<PyErr> {
        self.0
            .blockers
            .iter()
            .map(|p| raise(py, &CoreError::from(p.clone())))
            .collect()
    }

    /// The steps that have no inverse, each a dict with `code`, `target`
    /// and `reason`. A commit refuses them until `accept_irreversible()`.
    #[getter]
    fn irreversible<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json()["irreversible"])
    }

    /// Each owner that traffic uses and that changes in place, before the
    /// switch: a dict with `target` and `reason`.
    #[getter]
    fn in_place<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json()["in_place"])
    }

    /// What the plan cannot check and the program should, each a dict with
    /// `code`, `target` and `reason`. A warning blocks nothing.
    #[getter]
    fn warnings<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        // The JSON has no `warnings` for a preview without one.
        let json = self.0.to_json();
        py_json(py, json.get("warnings").unwrap_or(&serde_json::json!([])))
    }

    /// The entries next to the listed members, profiles or records, which the
    /// plan leaves alone: a dict with `kind`, `name` and `parent` for each.
    #[getter]
    fn preserved<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        // The JSON has no `preserved` for a preview without one.
        let json = self.0.to_json();
        py_json(py, json.get("preserved").unwrap_or(&serde_json::json!([])))
    }

    /// The ordered groups, each a dict with `driver` and `keys`: empty when
    /// one driver carries the whole change as one switch. A commit refuses
    /// groups until `accept_ordered()`.
    #[getter]
    fn groups<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json()["groups"])
    }

    /// The codes of the blockers.
    #[getter]
    fn blocker_codes(&self) -> Vec<String> {
        self.0.blockers.iter().map(|p| p.code.clone()).collect()
    }

    /// True with no requirement and no blocker.
    fn is_ready(&self) -> bool {
        self.0.is_ready()
    }

    /// The digest that admission binds.
    #[getter]
    fn digest(&self) -> String {
        self.0.digest()
    }

    /// The whole preview, as JSON values.
    fn as_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json())
    }
}

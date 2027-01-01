// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The preview of a transaction.

use bigip_control::{Error as CoreError, ObjectRef};
use pyo3::prelude::*;
use serde_json::Value as Json;

use crate::error::raise;
use crate::key::PyKey;
use crate::observation::PyFieldState;
use crate::report::made;
use crate::value::py_json;

const MODULE: &str = "bigip_control.preview";

fn keys<'k>(keys: impl IntoIterator<Item = &'k ObjectRef>) -> Vec<PyKey> {
    keys.into_iter().cloned().map(PyKey).collect()
}

fn notices<'py>(
    py: Python<'py>,
    problems: &[bigip_control::Problem],
) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let notice = |p: &bigip_control::Problem| {
        made(
            py,
            MODULE,
            "PreviewNotice",
            (&p.code, p.target.as_deref(), &p.message),
        )
    };
    problems.iter().map(notice).collect()
}

/// The audit that the journal keeps, as `CommitAudit`.
pub(crate) fn audit<'py>(py: Python<'py>, stored: &Json) -> PyResult<Bound<'py, PyAny>> {
    let key = bigip_adaptor::port::json_key(&stored["key"])
        .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("the audit has no key"))?;
    made(py, MODULE, "_audit", (PyKey(key), py_json(py, stored)?))
}

/// The pure preview of a transaction.
#[pyclass(frozen, module = "bigip_control._native", name = "Preview")]
pub(crate) struct PyPreview(pub(crate) bigip_control::Preview);

#[pymethods]
impl PyPreview {
    /// The changes: each object, path, value before and desired value.
    #[getter]
    fn changes<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        let stored = self.0.to_json();
        let changes = self.0.differences.iter().enumerate();
        let made_change = changes.map(|(place, change)| {
            let words = &stored["differences"][place];
            let path: Vec<&str> = change.path.0.iter().map(AsRef::as_ref).collect();
            let fields = (
                PyKey(change.key.clone()),
                path,
                words["classification"].as_str(),
                PyFieldState(change.before.clone()),
                py_json(py, &words["edit"])?,
                change.baseline,
            );
            made(py, MODULE, "_change", fields)
        });
        made_change.collect()
    }

    /// The units: footprint, writes, guarantee, route and native form.
    #[getter]
    fn units<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        let unit = |u: &bigip_control::UnitPreview| {
            let fields = (&u.footprint, &u.writes, &u.guarantee, &u.route, &u.native);
            made(py, MODULE, "_unit", fields)
        };
        self.0.units.iter().map(unit).collect()
    }

    /// The objects that `load` must read.
    #[getter]
    fn requirements(&self) -> Vec<PyKey> {
        let read = |bigip_control::Requirement::Read(key): &_| PyKey(key.clone());
        self.0.requirements.iter().map(read).collect()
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

    /// The steps that have no inverse. A commit refuses them until
    /// `accept_irreversible()`.
    #[getter]
    fn irreversible<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        notices(py, &self.0.irreversible)
    }

    /// Each owner that traffic uses and that changes in place, before the
    /// switch.
    #[getter]
    fn in_place<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        notices(py, &self.0.in_place)
    }

    /// What the plan cannot check and the program should. A warning blocks
    /// nothing.
    #[getter]
    fn warnings<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        notices(py, &self.0.warnings)
    }

    /// The entries next to the listed members, profiles or records, which the
    /// plan leaves alone.
    #[getter]
    fn preserved(&self) -> Vec<PyKey> {
        keys(&self.0.preserved)
    }

    /// The ordered groups: empty when one driver carries the whole change as
    /// one switch. A commit refuses groups until `accept_ordered()`.
    #[getter]
    fn groups<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        let group = |g: &bigip_adaptor::preview::Group| {
            made(py, MODULE, "_group", (&g.driver, keys(&g.keys)))
        };
        self.0.groups.iter().map(group).collect()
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Views of a load.

use bigip_control::{Class, ObjectRef, Problem, model::dynamic};
use bigip_object::Object;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyIterator, PyList};

use crate::error::{core, raise};
use crate::key::{KindName, PyKey};
use crate::node::PyNode;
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

    /// The time of the oldest answer in the view, in UTC, or `None` if the
    /// source does not tell it.
    #[getter]
    fn read_at(&self) -> Option<std::time::SystemTime> {
        self.0.read_at()
    }

    #[pyo3(name = "_certificate_expiry")]
    fn certificate_expiry(&self) -> crate::tls::Inventory {
        crate::tls::certificate_expiry_inventory(&self.0)
    }

    #[pyo3(name = "_certificate_findings")]
    fn certificate_findings(&self) -> crate::tls::Findings {
        crate::tls::certificate_findings(&self.0)
    }

    #[pyo3(name = "_ssl_profile_findings")]
    fn ssl_profile_findings(&self, py: Python<'_>) -> PyResult<Vec<crate::tls::Profile>> {
        core(py, crate::tls::ssl_profile_findings(&self.0))
    }

    /// Each object of a kind, by its full path. It is empty only if the load
    /// read the kind and the source has no such object.
    fn all<'py>(&self, py: Python<'py>, kind: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyDict>> {
        let KindName(id) = kind.extract()?;
        let found = core(py, dynamic::objects(&self.0, &id))?;
        let class = class_of(py, &id)?;
        let objects = PyDict::new(py);
        for object in found {
            // The one object of a kind without names has an empty name.
            let name = object.name().unwrap_or_default();
            objects.set_item(name, class.call1((PyNode(object.shared()),))?)?;
        }
        Ok(objects)
    }

    /// The object of a key, or of a class and a full path. `None` means that the
    /// source does not have it. An object that the load did not read is an error.
    #[pyo3(signature = (key, path = None))]
    fn get<'py>(
        &self,
        py: Python<'py>,
        key: &Bound<'py, PyAny>,
        path: Option<&str>,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        let key = match path {
            Some(path) => ObjectRef::new(&*key.extract::<KindName>()?.0, path),
            None => key.extract::<PyKey>()?.0,
        };
        let found = core(py, dynamic::find(&self.0, &key))?;
        found.map(|object| typed(py, object)).transpose()
    }

    /// The object of a key. An object that the source does not have is an error.
    #[expect(clippy::needless_pass_by_value, reason = "a key arrives by value")]
    fn __getitem__<'py>(&self, py: Python<'py>, key: PyKey) -> PyResult<Bound<'py, PyAny>> {
        let found = core(py, dynamic::find(&self.0, &key.0))?;
        let Some(object) = found else {
            let text = format!("{}: the source does not have it", key.0);
            let problem = Problem::new(Class::NotFound, "bigip.view.not-found", text);
            return Err(raise(py, &problem.target(key.0.to_string()).into()));
        };
        typed(py, object)
    }

    #[expect(clippy::needless_pass_by_value, reason = "a key arrives by value")]
    fn __contains__(&self, key: PyKey) -> bool {
        self.0.get(&key.0).is_some()
    }

    /// Each object, without the parts, which are on their objects.
    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyIterator>> {
        let objects = self.0.objects().filter(|object| object.parent().is_none());
        let objects = objects.map(|object| typed(py, object));
        PyList::new(py, objects.collect::<PyResult<Vec<_>>>()?)?.try_iter()
    }

    /// The facts of the load about a key, or `None`.
    #[expect(clippy::needless_pass_by_value, reason = "a key arrives by value")]
    fn observation(&self, key: PyKey) -> Option<PyObservation> {
        self.0.observation(&key.0).cloned().map(PyObservation::from)
    }

    /// Every key that the load asked for or found.
    fn keys(&self) -> Vec<PyKey> {
        self.0.observations().keys().cloned().map(PyKey).collect()
    }

    /// Each kind that the device refused to read, with the error.
    #[getter]
    fn refused<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let refused = PyDict::new(py);
        for kind in self.0.refused().keys() {
            if let Err(error) = dynamic::objects(&self.0, &kind.path()) {
                refused.set_item(kind.path(), raise(py, &error))?;
            }
        }
        Ok(refused)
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
        let objects = self.0.objects();
        objects.filter(|object| object.parent().is_none()).count()
    }

    fn __repr__(&self) -> String {
        format!(
            "<View of {}: {} objects>",
            self.0.authority(),
            self.__len__()
        )
    }
}

/// The class of `bigip_control.model` for a kind.
fn class_of<'py>(py: Python<'py>, kind: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("bigip_control.model._kinds")?
        .call_method1("class_of", (kind,))
}

pub(crate) fn typed<'py>(py: Python<'py>, object: Object<'_>) -> PyResult<Bound<'py, PyAny>> {
    class_of(py, &object.kind().path())?.call1((PyNode(object.shared()),))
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

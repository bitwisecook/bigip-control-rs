// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One object of a view and its links, for the generated classes of
//! `bigip_control.model`.

use std::hash::{Hash, Hasher};

use bigip_control::{Error, model::dynamic};
use bigip_object::{Object, Reason, Shared};
use pyo3::prelude::*;

use crate::error::{core, raise};
use crate::key::PyKey;
use crate::observation::{PyFieldState, PyObservation};
use crate::value::py_value;

/// An object, which keeps its view.
#[pyclass(frozen, module = "bigip_control._native", name = "Node")]
pub(crate) struct PyNode(pub(crate) Shared);

impl PyNode {
    fn get(&self) -> Object<'_> {
        self.0.get()
    }
}

#[pymethods]
impl PyNode {
    #[getter]
    fn key(&self) -> PyKey {
        PyKey(self.get().reference().clone())
    }

    #[getter]
    fn kind(&self) -> String {
        self.get().kind().path()
    }

    #[getter]
    fn name(&self) -> Option<&str> {
        self.get().name()
    }

    #[getter]
    fn parent(&self) -> Option<Self> {
        self.get().parent().map(|parent| Self(parent.shared()))
    }

    #[getter]
    fn observation(&self) -> Option<PyObservation> {
        self.get().observation().cloned().map(PyObservation)
    }

    /// The value of a field, or `None` for a field that is not set.
    fn value<'py>(&self, py: Python<'py>, field: &str) -> PyResult<Option<Bound<'py, PyAny>>> {
        let value = core(py, dynamic::value(self.get(), field))?;
        value.map(|value| py_value(py, value)).transpose()
    }

    fn state(&self, field: &str) -> PyFieldState {
        PyFieldState(dynamic::state(self.get(), field))
    }

    fn link(&self, py: Python<'_>, field: &str) -> PyResult<PyFollowed> {
        let link = core(py, dynamic::link(self.get(), field))?;
        Ok(PyFollowed::new(link))
    }

    /// The links of a field. `through` is the link of each entry, if the links
    /// have settings, and `kind` gives only the targets of one kind.
    #[pyo3(signature = (field, through = None, kind = None))]
    fn links(
        &self,
        py: Python<'_>,
        field: &str,
        through: Option<&str>,
        kind: Option<&str>,
    ) -> PyResult<Vec<PyFollowed>> {
        let links = core(py, dynamic::follow(self.get(), field, through, kind))?;
        Ok(links.into_iter().map(PyFollowed::new).collect())
    }

    /// The parts of a kind, in the order of their names.
    fn parts(&self, kind: &str) -> Vec<(String, Self)> {
        let parts = self.get().parts();
        parts
            .filter(|part| part.kind().path() == kind)
            .filter_map(|part| Some((part.name()?.to_owned(), Self(part.shared()))))
            .collect()
    }

    /// Each user with the field of its link, and whether the load read every
    /// kind that can use the object.
    fn users(&self) -> (Vec<(Self, String)>, bool) {
        let object = self.get();
        let users = dynamic::users(object).into_iter();
        let users = users.map(|user| (Self(user.object.object().shared()), user.field.to_owned()));
        (users.collect(), object.users_known())
    }

    fn is_pair(&self, py: Python<'_>, key: &Self) -> PyResult<bool> {
        core(py, dynamic::is_pair(self.get(), key.get()))
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.get() == other.get()
    }

    fn __hash__(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.get().reference().hash(&mut hasher);
        hasher.finish()
    }
}

/// One link of a field.
#[pyclass(frozen, module = "bigip_control._native", name = "Followed")]
pub(crate) struct PyFollowed {
    /// The full path of the target, also of one that is not there.
    #[pyo3(get)]
    name: Option<String>,
    /// Why the link has no object, or `None`.
    #[pyo3(get)]
    reason: Option<&'static str>,
    target: Result<Shared, Error>,
}

impl PyFollowed {
    fn new(link: dynamic::Followed<'_>) -> Self {
        Self {
            name: link.name.map(Into::into),
            reason: link.reason.map(|reason| match reason {
                Reason::NotConfigured => "not-configured",
                Reason::NotFound => "not-found",
                Reason::NotLoaded => "not-loaded",
            }),
            target: link.target.map(Object::shared),
        }
    }
}

#[pymethods]
impl PyFollowed {
    fn node(&self, py: Python<'_>) -> PyResult<PyNode> {
        match &self.target {
            Ok(target) => Ok(PyNode(target.clone())),
            Err(error) => Err(raise(py, error)),
        }
    }
}

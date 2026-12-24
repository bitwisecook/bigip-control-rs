// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Keys of objects.

use bigip_control::ObjectRef;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyType;

/// The key of an object: its kind, its full name and its parent.
#[pyclass(frozen, module = "bigip_control._native", name = "Key")]
#[derive(Clone)]
pub(crate) struct PyKey(pub(crate) ObjectRef);

/// A key, or an object of a view, which has its key as `ref`.
impl<'py> FromPyObject<'_, 'py> for PyKey {
    type Error = PyErr;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        if let Ok(key) = value.cast::<Self>() {
            return Ok(key.get().clone());
        }
        let wrong = || PyTypeError::new_err("expected a Key, or an object of a view");
        let key = value.getattr("ref").map_err(|_| wrong())?;
        key.cast::<Self>()
            .map(|key| key.get().clone())
            .map_err(|_| wrong())
    }
}

/// The kind of a class of `bigip_control.model`, such as `ltm.Pool`, or of its
/// text, such as `ltm/pool`.
pub(crate) struct KindName(pub(crate) String);

impl<'py> FromPyObject<'_, 'py> for KindName {
    type Error = PyErr;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        let text = value
            .getattr("KIND")
            .map_or_else(|_| value.to_owned(), Into::into);
        text.extract().map(Self).map_err(|_| {
            PyTypeError::new_err(
                "expected a class such as ltm.Pool, or a kind such as \"ltm/pool\"",
            )
        })
    }
}

/// One kind, or a list of kinds.
pub(crate) struct Kinds(pub(crate) Vec<String>);

impl<'py> FromPyObject<'_, 'py> for Kinds {
    type Error = PyErr;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        if let Ok(KindName(kind)) = value.extract() {
            return Ok(Self(vec![kind]));
        }
        let kinds = value
            .try_iter()?
            .map(|kind| Ok(kind?.extract::<KindName>()?.0));
        kinds.collect::<PyResult<_>>().map(Self)
    }
}

#[pymethods]
impl PyKey {
    #[getter]
    fn kind(&self) -> String {
        self.0.kind.path()
    }

    #[getter]
    fn name(&self) -> Option<String> {
        self.0.name.as_deref().map(str::to_owned)
    }

    #[getter]
    fn parent(&self) -> Option<Self> {
        self.0.parent.as_deref().map(|p| Self(p.clone()))
    }

    /// The key of a part, such as a member of a pool.
    fn part(&self, kind: &str, name: &str) -> Self {
        Self(self.0.clone().part(kind, name))
    }

    /// `Key[ltm.Pool]`, for a type annotation.
    #[classmethod]
    fn __class_getitem__(cls: &Bound<'_, PyType>, _kind: &Bound<'_, PyAny>) -> Py<PyType> {
        cls.clone().unbind()
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn __hash__(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.0.hash(&mut hasher);
        hasher.finish()
    }

    fn __repr__(&self) -> String {
        format!(
            "Key({:?}, {:?})",
            self.0.kind.path(),
            self.0.name.as_deref().unwrap_or_default()
        )
    }
}

/// The key of a pool.
#[pyfunction]
pub(crate) fn pool(path: &str) -> PyResult<PyKey> {
    if !path.starts_with('/') {
        return Err(PyValueError::new_err(
            "a pool key is a full path, such as /Common/web",
        ));
    }
    Ok(PyKey(bigip_control::pool(path)))
}

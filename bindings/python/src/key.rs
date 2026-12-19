// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Keys of objects.

use bigip_control::ObjectRef;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// The key of an object: its kind, its full name and its parent.
#[pyclass(frozen, from_py_object, module = "bigip_control._native", name = "Key")]
#[derive(Clone)]
pub(crate) struct PyKey(pub(crate) ObjectRef);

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

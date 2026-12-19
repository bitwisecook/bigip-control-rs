// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Values: the fields of an edit and the JSON of a result.

use bigip_control::{Desired, Value};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;

pub(crate) fn value_of(value: &Bound<'_, PyAny>) -> PyResult<Value> {
    if let Ok(flag) = value.cast::<pyo3::types::PyBool>() {
        return Ok(Value::Flag(flag.is_true()));
    }
    if let Ok(number) = value.extract::<i64>() {
        return Ok(Value::Integer(number));
    }
    if let Ok(text) = value.extract::<String>() {
        return Ok(Value::Text(text.into()));
    }
    // A list of names, such as the iRules of a virtual or the members of a pool.
    if let Ok(items) = value.cast::<pyo3::types::PyList>() {
        let items = items.iter().map(|item| value_of(&item));
        return Ok(Value::List(items.collect::<PyResult<_>>()?));
    }
    Err(PyTypeError::new_err(
        "a value is an int, a str, a bool or a list of them",
    ))
}

pub(crate) fn py_value<'py>(py: Python<'py>, value: &Value) -> PyResult<Bound<'py, PyAny>> {
    Ok(match value {
        Value::Integer(n) => n.into_pyobject(py)?.into_any(),
        Value::Flag(f) => pyo3::types::PyBool::new(py, *f).to_owned().into_any(),
        Value::List(items) => {
            let items = items.iter().map(|item| py_value(py, item));
            pyo3::types::PyList::new(py, items.collect::<PyResult<Vec<_>>>()?)?.into_any()
        }
        other => other.to_string().into_pyobject(py)?.into_any(),
    })
}

pub(crate) fn py_json<'py>(
    py: Python<'py>,
    value: &serde_json::Value,
) -> PyResult<Bound<'py, PyAny>> {
    py.import("json")?
        .call_method1("loads", (value.to_string(),))
}

/// A field value that is known only after another resource applies, such as
/// an address from a cloud provider. `source` says where it comes from.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "Pending"
)]
#[derive(Clone)]
pub(crate) struct PyPending {
    #[pyo3(get)]
    source: String,
}

#[pymethods]
impl PyPending {
    #[new]
    fn new(source: String) -> Self {
        Self { source }
    }

    fn __repr__(&self) -> String {
        format!("Pending({:?})", self.source)
    }
}

/// The desired state of one field: a value, `None` for an explicit null, or
/// a `Pending`.
pub(crate) fn desired_of(value: &Bound<'_, PyAny>) -> PyResult<Desired> {
    if value.is_none() {
        return Ok(Desired::Null);
    }
    if let Ok(pending) = value.cast::<PyPending>() {
        return Ok(Desired::Pending(pending.get().source.clone().into()));
    }
    value_of(value).map(Desired::Value)
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reports of the library as the classes of the Python package.

use pyo3::call::PyCallArgs;
use pyo3::prelude::*;
use serde::Serialize;

use crate::value::py_json;

/// Calls a class or a function of a module of the package.
pub(crate) fn made<'py>(
    py: Python<'py>,
    module: &str,
    name: &str,
    fields: impl PyCallArgs<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    py.import(module)?.getattr(name)?.call1(fields)
}

/// A report of a device group, as the class of `bigip_control.config_sync`.
pub(crate) fn config_sync<'py>(
    py: Python<'py>,
    class: &str,
    report: &impl Serialize,
) -> PyResult<Bound<'py, PyAny>> {
    py.import("bigip_control.config_sync")?
        .getattr(class)?
        .call_method1("_read", (py_json(py, &serde_json::json!(report))?,))
}

/// A report of `bigip_control.baseline`, from the function that makes it.
pub(crate) fn baseline<'py>(
    py: Python<'py>,
    function: &str,
    report: &impl Serialize,
) -> PyResult<Bound<'py, PyAny>> {
    let report = py_json(py, &serde_json::json!(report))?;
    made(py, "bigip_control.baseline", function, (report,))
}

/// An input of the library, from the dictionary that a class of the package gives.
pub(crate) fn input<T: serde::de::DeserializeOwned>(value: &Bound<'_, PyAny>) -> PyResult<T> {
    let json = value.py().import("json")?;
    let text: String = json.call_method1("dumps", (value,))?.extract()?;
    serde_json::from_str(&text)
        .map_err(|error| pyo3::exceptions::PyValueError::new_err(error.to_string()))
}

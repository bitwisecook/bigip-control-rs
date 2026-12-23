// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Errors. The classes are in `bigip_control.errors`, because a native
//! subclass of an exception needs Python 3.12 with the stable ABI.

use bigip_control::{Class, Error as CoreError, Problem};
use pyo3::prelude::*;

pub(crate) fn raise(py: Python<'_>, error: &CoreError) -> PyErr {
    // The record of the core, as every binding has it: one format.
    raise_record(py, &bigip_control::record::record(error).to_string())
}

/// The exception of one error record.
pub(crate) fn raise_record(py: Python<'_>, text: &str) -> PyErr {
    let made = py
        .import("json")
        .and_then(|json| json.getattr("loads")?.call1((text,)))
        .and_then(|fields| {
            py.import("bigip_control.errors")?
                .getattr("_make")?
                .call1((fields,))
        });
    match made {
        Ok(value) => PyErr::from_value(value),
        Err(error) => error,
    }
}

pub(crate) fn problem_of_raised(py: Python<'_>, error: &PyErr, code: &str) -> Problem {
    let value = error.value(py);
    let ours = py
        .import("bigip_control.errors")
        .and_then(|m| m.getattr("BigipError"))
        .is_ok_and(|class| value.is_instance(&class).unwrap_or(false));
    if ours {
        let text = |name: &str| {
            value
                .getattr(name)
                .and_then(|v| v.extract::<String>())
                .unwrap_or_default()
        };
        let message = value
            .str()
            .map_or_else(|_| String::new(), |s| s.to_string());
        return Problem::new(Class::parse(&text("class_")), &text("code"), message);
    }
    let kind = error
        .get_type(py)
        .name()
        .map_or_else(|_| "an exception".into(), |name| name.to_string());
    Problem::new(Class::Unknown, code, format!("the program raised {kind}"))
}

pub(crate) fn core<T>(py: Python<'_>, result: Result<T, CoreError>) -> PyResult<T> {
    result.map_err(|error| raise(py, &error))
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The reads of Declarative Onboarding, as the classes of `bigip_control.baseline`.

#![expect(
    clippy::needless_pass_by_value,
    reason = "the awaitable of aio.rs gives an owned result"
)]

use bigip_control::baseline::onboarding::{DocumentChanges, Extension, Preview, Task, TaskId};
use bigip_control_protocol::onboarding as reports;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use serde_json::Value as Json;

use crate::error::core;
use crate::key::PyKey;
use crate::observation::PyFieldState;
use crate::value::py_json;

pub(crate) fn document(py: Python<'_>, document: &Bound<'_, PyAny>) -> PyResult<Json> {
    crate::as3::json_of(py, document, "bigip.preview.path")
}

pub(crate) fn task_id(py: Python<'_>, id: &str) -> PyResult<TaskId> {
    core(py, TaskId::parse(id).map_err(Into::into))
}

fn class<'py>(py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyAny>> {
    py.import("bigip_control.baseline")?.getattr(name)
}

fn record(py: Python<'_>, name: &str, report: &Json) -> PyResult<Py<PyAny>> {
    let fields = py_json(py, report)?.cast_into::<PyDict>()?;
    class(py, name)?.call((), Some(&fields)).map(Bound::unbind)
}

pub(crate) fn extension(py: Python<'_>, extension: Extension) -> PyResult<Py<PyAny>> {
    record(py, "OnboardingExtension", &reports::extension(&extension))
}

pub(crate) fn task(py: Python<'_>, task: Task) -> PyResult<Py<PyAny>> {
    record(py, "OnboardingTask", &reports::task(&task))
}

pub(crate) fn preview(py: Python<'_>, preview: Preview) -> PyResult<Py<PyAny>> {
    let report = py_json(py, &reports::preview(&preview))?;
    class(py, "_onboarding_preview")?
        .call1((report,))
        .map(Bound::unbind)
}

pub(crate) fn changes(py: Python<'_>, changes: DocumentChanges) -> PyResult<Py<PyAny>> {
    let report = reports::changes(&changes);
    let unmapped = changes.document.unmapped.iter();
    let unmapped: Vec<_> = unmapped.map(|one| (&one.class, &one.path)).collect();
    let fields: Vec<_> = changes
        .fields
        .iter()
        .enumerate()
        .map(|(place, change)| {
            let words = &report["fields"][place];
            (
                &change.paths,
                change.key.clone().map(PyKey),
                &change.field,
                words["effect"].as_str(),
                words["reason"].as_str(),
                change.now.clone().map(PyFieldState),
                change.after.clone().map(PyFieldState),
            )
        })
        .collect();
    class(py, "_onboarding_changes")?
        .call1((fields, unmapped))
        .map(Bound::unbind)
}

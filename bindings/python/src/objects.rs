// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One native view and its drafts. Python frees them with the last object that
//! uses them.

use std::sync::{Mutex, MutexGuard, PoisonError};

use bigip_control_protocol::{Failure, model as objects};
use bigip_object::View;
use pyo3::prelude::*;
use serde::{Serialize, de::DeserializeOwned};

use crate::{adaptor::value_error, error::raise_record, view::PyView};

#[pyclass(frozen, module = "bigip_control._native")]
pub(crate) struct ObjectView(View);

#[pyclass(frozen, module = "bigip_control._native")]
pub(crate) struct ObjectDraft(Mutex<objects::ObjectDraft>);

fn failure(py: Python<'_>, error: &Failure) -> PyErr {
    raise_record(py, &error.record().to_string())
}

fn read<T: DeserializeOwned>(text: &str) -> PyResult<T> {
    serde_json::from_str(text).map_err(value_error)
}

fn write(value: &impl Serialize) -> PyResult<String> {
    serde_json::to_string(value).map_err(value_error)
}

#[pymethods]
impl ObjectView {
    /// Provide a typed object model for an already loaded view.
    #[staticmethod]
    fn from_observations(view: &PyView) -> Self {
        Self(view.0.clone())
    }

    fn describe(&self) -> PyResult<String> {
        write(&objects::ViewMessage::new(&self.0))
    }

    fn draft(&self) -> ObjectDraft {
        ObjectDraft(Mutex::new(objects::ObjectDraft::new(&self.0)))
    }
}

#[pymethods]
impl ObjectDraft {
    fn apply(&self, py: Python<'_>, edit: &str) -> PyResult<()> {
        let edit = read(edit)?;
        self.get().apply(edit).map_err(|error| failure(py, &error))
    }

    fn state(&self) -> PyResult<String> {
        write(&self.get().state())
    }

    fn preview(&self, allowed: &str) -> PyResult<String> {
        write(&self.get().preview(&read(allowed)?))
    }
}

impl ObjectDraft {
    fn get(&self) -> MutexGuard<'_, objects::ObjectDraft> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One native view and its drafts. Python frees them with the last object that
//! uses them.

use std::sync::{Mutex, MutexGuard, PoisonError};

use bigip_model::object::View;
use pyo3::{exceptions::PyValueError, prelude::*};
use serde::{Serialize, de::DeserializeOwned};
use tcl_bigip_rest::bindings::{Failure, objects};

use crate::adaptor::NativeDriverError;

/// A view, as Rust holds it.
#[pyclass(frozen, module = "f5orchestrator._native")]
pub(crate) struct ObjectView(View);

/// A draft of one view.
#[pyclass(frozen, module = "f5orchestrator._native")]
pub(crate) struct ObjectDraft(Mutex<objects::ObjectDraft>);

fn failure(error: &Failure) -> PyErr {
    NativeDriverError::new_err((error.message.clone(), error.code, None::<String>))
}

fn read<T: DeserializeOwned>(text: &str) -> PyResult<T> {
    serde_json::from_str(text).map_err(|error| PyValueError::new_err(error.to_string()))
}

fn write(value: &impl Serialize) -> PyResult<String> {
    serde_json::to_string(value).map_err(|error| PyValueError::new_err(error.to_string()))
}

#[pymethods]
impl ObjectView {
    /// Read a device or an archive.
    #[staticmethod]
    fn load(py: Python<'_>, request: &str) -> PyResult<Self> {
        let request = read(request)?;
        py.detach(|| objects::load(request))
            .map(Self)
            .map_err(|error| failure(&error))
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
    fn apply(&self, edit: &str) -> PyResult<()> {
        let edit = read(edit)?;
        self.get().apply(edit).map_err(|error| failure(&error))
    }

    fn state(&self) -> PyResult<String> {
        write(&self.get().state())
    }

    fn plan(&self, allowed: &str) -> PyResult<String> {
        write(&self.get().plan(&read(allowed)?))
    }
}

impl ObjectDraft {
    fn get(&self) -> MutexGuard<'_, objects::ObjectDraft> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

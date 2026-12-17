// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One native view and its drafts. Python frees them with the last object that
//! uses them.

use std::sync::{Mutex, MutexGuard, PoisonError};

use bigip_control::{
    load::{Load, load_over},
    object::{Kind, View},
};
use bigip_control_protocol::{Failure, model as objects};
use pyo3::prelude::*;
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    adaptor::{NativeDriverError, read_error, value_error},
    driver,
};

#[pyclass(frozen, module = "bigip_control._native")]
pub(crate) struct ObjectView(View);

#[pyclass(frozen, module = "bigip_control._native")]
pub(crate) struct ObjectDraft(Mutex<objects::ObjectDraft>);

fn failure(error: &Failure) -> PyErr {
    let unclassified = None::<&str>;
    NativeDriverError::new_err((
        error.message.clone(),
        unclassified,
        unclassified,
        error.code.as_str(),
    ))
}

fn read<T: DeserializeOwned>(text: &str) -> PyResult<T> {
    serde_json::from_str(text).map_err(value_error)
}

fn write(value: &impl Serialize) -> PyResult<String> {
    serde_json::to_string(value).map_err(value_error)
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

    /// Read a device through a driver in Python.
    #[staticmethod]
    fn load_over(
        py: Python<'_>,
        driver: Py<PyAny>,
        authority: String,
        kind: &str,
        follow: Vec<String>,
        whole: bool,
    ) -> PyResult<Self> {
        let request = Load {
            authority,
            kind: Kind::new(kind),
            follow,
            whole,
        };
        py.detach(|| load_over(&driver::connect(driver)?, &request))
            .map(Self)
            .map_err(|error| read_error(py, &error))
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

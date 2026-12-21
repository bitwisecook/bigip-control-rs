// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One native view and its drafts. Python frees them with the last object that
//! uses them.

use std::sync::{Mutex, MutexGuard, PoisonError};

use bigip_control::{Read, blocking::Providers};
use bigip_control_protocol::{Failure, model as objects};
use bigip_object::{Kind, View};
use pyo3::prelude::*;
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    adaptor::{NativeDriverError, value_error},
    connection::{PyArchiveDriver, PyProviders},
    driver,
    view::PyView,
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
        error.taxonomy_code().to_owned(),
        error.record().to_string(),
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
    /// Provide a typed object model for an already loaded view.
    #[staticmethod]
    fn from_observations(view: &PyView) -> Self {
        Self(view.0.clone())
    }

    /// Read an archive through the protected providers.
    #[staticmethod]
    #[pyo3(signature = (driver, authority, kind, follow, whole, providers=None))]
    fn load_archive(
        py: Python<'_>,
        driver: &PyArchiveDriver,
        authority: &str,
        kind: &str,
        follow: Vec<String>,
        whole: bool,
        providers: Option<&PyProviders>,
    ) -> PyResult<Self> {
        if driver.is_async() || providers.is_some_and(|p| p.1) {
            return Err(crate::call::async_in_sync(py));
        }
        let providers = providers.map_or_else(Providers::in_memory, |p| p.0.clone());
        let read = Read {
            kind: Some(Kind::new(kind)),
            follow,
            whole,
            ..Read::default()
        };
        py.detach(|| {
            bigip_control_protocol::view_archive(driver.driver(), &providers, authority, &read)
        })
        .map(Self)
        .map_err(|error| failure(&error))
    }

    /// Read a device through a driver in Python.
    #[staticmethod]
    fn load_over(
        py: Python<'_>,
        driver: Py<PyAny>,
        authority: &str,
        kind: &str,
        follow: Vec<String>,
        whole: bool,
    ) -> PyResult<Self> {
        let read = Read {
            kind: Some(Kind::new(kind)),
            follow,
            whole,
            ..Read::default()
        };
        let transport = driver::PyTransport(driver);
        py.detach(|| {
            driver::capture(|| bigip_control_protocol::view_over(transport, authority, &read)).0
        })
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

    fn preview(&self, allowed: &str) -> PyResult<String> {
        write(&self.get().preview(&read(allowed)?))
    }
}

impl ObjectDraft {
    fn get(&self) -> MutexGuard<'_, objects::ObjectDraft> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

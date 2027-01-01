// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What a deployment of an AS3 tenant or an application of FAST needs and shows.

use bigip_control::application::as3::{
    self as core_as3, Declaration, Effect, FileState, ObjectChange, Review,
};
use bigip_control::application::fast::deployment::{RenderRequest, Rendered};
use bigip_control::{Class, Problem, blocking};
use pyo3::prelude::*;
use serde_json::Value as Json;

use crate::error::core;
use crate::key::PyKey;
use crate::value::py_json;

fn invalid(py: Python<'_>, code: &'static str, message: String) -> PyErr {
    let problem = Problem::new(Class::Invalid, code, message);
    core::<()>(py, Err(problem.into())).unwrap_err()
}

/// Takes a JSON text, or a document that `parse` gave.
pub(crate) fn json_of(
    py: Python<'_>,
    document: &Bound<'_, PyAny>,
    code: &'static str,
) -> PyResult<Json> {
    let text: String = if let Ok(text) = document.extract() {
        text
    } else {
        let json = document.getattr("json")?;
        py.import("json")?
            .call_method1("dumps", (json,))?
            .extract()?
    };
    // The error of the parser can show a part of a secret.
    serde_json::from_str(&text).map_err(|_| invalid(py, code, "expected a JSON document".into()))
}

pub(crate) fn workload(
    py: Python<'_>,
    device: &blocking::Device,
    declaration: &Bound<'_, PyAny>,
    tenant: &str,
    owner: &str,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let code = "bigip.preview.as3";
    let declaration = Declaration::from_json(json_of(py, declaration, code)?)
        .map_err(|why| invalid(py, code, why.to_string()))?;
    core(
        py,
        device.as3_workload(&declaration, tenant, owner, request_id),
    )
}

pub(crate) fn request(py: Python<'_>, request: &Bound<'_, PyAny>) -> PyResult<RenderRequest> {
    let code = "bigip.fast.invalid";
    RenderRequest::from_json(json_of(py, request, code)?)
        .map_err(|why| invalid(py, code, why.to_string()))
}

/// An application that FAST rendered.
#[derive(Debug)]
#[pyclass(frozen, module = "bigip_control._native", name = "FastApplication")]
pub(crate) struct FastApplication(pub(crate) Rendered);

#[pymethods]
impl FastApplication {
    #[getter]
    fn template(&self) -> &str {
        self.0.template()
    }

    #[getter]
    fn tenant(&self) -> &str {
        self.0.tenant()
    }

    #[getter]
    fn name(&self) -> &str {
        self.0.application()
    }

    /// The AS3 declaration with only this application, with a token for each secret.
    #[getter]
    fn declaration<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, self.0.declaration())
    }

    fn __repr__(&self) -> String {
        format!(
            "<FastApplication /{}/{} from {}>",
            self.tenant(),
            self.name(),
            self.template()
        )
    }
}

/// What a comparison found for one tenant.
#[derive(Debug)]
#[pyclass(frozen, module = "bigip_control._native", name = "TenantReview")]
pub(crate) struct TenantReview(Review);

#[pymethods]
impl TenantReview {
    #[getter]
    fn version(&self) -> &str {
        &self.0.version
    }

    #[getter]
    fn lock_key(&self) -> Option<&str> {
        self.0.lock_key.as_deref()
    }

    #[getter]
    fn changes(&self) -> Vec<TenantChange> {
        self.0.changes.iter().cloned().map(TenantChange).collect()
    }

    #[getter]
    fn drift(&self) -> Vec<TenantChange> {
        self.0.drift.iter().cloned().map(TenantChange).collect()
    }
}

/// One object that a request makes, changes or deletes.
#[derive(Debug)]
#[pyclass(frozen, module = "bigip_control._native", name = "TenantChange")]
pub(crate) struct TenantChange(ObjectChange);

#[pymethods]
impl TenantChange {
    #[getter]
    fn effect(&self) -> &'static str {
        match self.0.effect {
            Effect::Create => "create",
            Effect::Change => "change",
            Effect::Delete => "delete",
        }
    }

    #[getter]
    fn key(&self) -> PyKey {
        PyKey(self.0.object())
    }

    #[getter]
    fn kind(&self) -> String {
        self.0.object().kind.path()
    }

    #[getter]
    fn path(&self) -> &str {
        &self.0.path
    }

    #[getter]
    fn properties(&self) -> Vec<&str> {
        self.0.properties.iter().map(String::as_str).collect()
    }

    #[getter]
    fn only_secrets(&self) -> bool {
        self.0.is_only_secrets()
    }

    fn __repr__(&self) -> String {
        format!("<TenantChange {} {}>", self.effect(), self.0.object())
    }
}

pub(crate) fn reviews(
    reviews: std::collections::BTreeMap<String, Review>,
) -> std::collections::BTreeMap<String, TenantReview> {
    reviews
        .into_iter()
        .map(|(tenant, review)| (tenant, TenantReview(review)))
        .collect()
}

/// A temporary file that an AS3 deployment made.
#[derive(Debug)]
#[pyclass(frozen, module = "bigip_control._native", name = "TemporaryFile")]
pub(crate) struct TemporaryFile(core_as3::TemporaryFile);

#[pymethods]
impl TemporaryFile {
    #[getter]
    fn path(&self) -> &str {
        &self.0.path
    }

    #[getter]
    fn state(&self) -> &'static str {
        match self.0.state {
            FileState::Removed => "removed",
            FileState::Left(_) => "left",
        }
    }

    #[getter]
    fn reason<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        match self.0.state {
            FileState::Removed => Ok(None),
            FileState::Left(reason) => py_json(py, &serde_json::json!(reason)).map(Some),
        }
    }

    fn __repr__(&self) -> String {
        format!("<TemporaryFile {} {}>", self.0.path, self.state())
    }
}

pub(crate) fn temporary_files(files: Vec<core_as3::TemporaryFile>) -> Vec<TemporaryFile> {
    files.into_iter().map(TemporaryFile).collect()
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<FastApplication>()?;
    module.add_class::<TenantReview>()?;
    module.add_class::<TenantChange>()?;
    module.add_class::<TemporaryFile>()
}

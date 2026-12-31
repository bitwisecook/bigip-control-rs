// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::{Mutex, PoisonError};

use bigip_control::application::association::{
    Association, Coverage, Lookup, Match, Observation, Report, Resolver, WorkloadId,
};
use bigip_control::{Call, Class, Error, ObjectId, Problem, blocking};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyModule, PyTuple};

use crate::error::raise;
use crate::key::PyKey;

const MODULE: &str = "bigip_control.application.association";
const INVALID: &str = "bigip.observation.invalid";

pub(crate) fn lookup(input: &Bound<'_, PyAny>) -> PyResult<Lookup> {
    let types = input.py().import(MODULE)?;
    if input.is_instance(&types.getattr("WorkloadId")?)? {
        return workload(input).map(Lookup::Workload);
    }
    if input.is_instance(&types.getattr("AssociationObject")?)? {
        return object(input).map(Lookup::Object);
    }
    Err(PyTypeError::new_err(
        "expected a WorkloadId or an AssociationObject",
    ))
}

fn workload(value: &Bound<'_, PyAny>) -> PyResult<WorkloadId> {
    Ok(WorkloadId {
        provider: value.getattr("provider")?.extract()?,
        name: value.getattr("name")?.extract()?,
    })
}

fn object(value: &Bound<'_, PyAny>) -> PyResult<ObjectId> {
    Ok(ObjectId {
        authority: value.getattr("authority")?.extract()?,
        object: value.getattr("key")?.extract::<PyKey>()?.0,
    })
}

fn workload_value<'py>(
    types: &Bound<'py, PyModule>,
    id: &WorkloadId,
) -> PyResult<Bound<'py, PyAny>> {
    types.call_method1("WorkloadId", (&id.provider, &id.name))
}

fn object_value<'py>(types: &Bound<'py, PyModule>, id: &ObjectId) -> PyResult<Bound<'py, PyAny>> {
    types.call_method1(
        "AssociationObject",
        (&id.authority, PyKey(id.object.clone())),
    )
}

fn lookup_value<'py>(types: &Bound<'py, PyModule>, lookup: &Lookup) -> PyResult<Bound<'py, PyAny>> {
    match lookup {
        Lookup::Workload(id) => workload_value(types, id),
        Lookup::Object(id) => object_value(types, id),
    }
}

fn association(value: &Bound<'_, PyAny>) -> PyResult<Association> {
    let ambiguity: Option<String> = value.getattr("ambiguity")?.extract()?;
    Ok(Association {
        workload: workload(&value.getattr("workload")?)?,
        object: object(&value.getattr("object")?)?,
        interpretation: ambiguity.map_or(Match::Matched, |reason| Match::Ambiguous { reason }),
    })
}

#[pyclass(frozen, module = "bigip_control._native", name = "_AssociationActive")]
struct Active(Call);

#[pymethods]
impl Active {
    fn __call__(&self) -> bool {
        self.0.check().is_ok()
    }
}

struct PythonResolver {
    function: Py<PyAny>,
    cause: Mutex<Option<PyErr>>,
}

impl PythonResolver {
    fn failed(&self, error: PyErr) -> Problem {
        *self.cause.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
        Problem::new(
            Class::Invalid,
            INVALID,
            "the workload association resolver did not finish its answer",
        )
    }

    fn source(&self, call: &Call, value: &Bound<'_, PyAny>) -> Result<Observation, Problem> {
        let failed = |error| self.failed(error);
        let source = value
            .getattr("source")
            .and_then(|field| field.extract())
            .map_err(failed)?;
        let revision = value
            .getattr("revision")
            .and_then(|field| field.extract())
            .map_err(failed)?;
        let partial: Option<String> = value
            .getattr("partial_reason")
            .and_then(|field| field.extract())
            .map_err(failed)?;
        let rows = value.getattr("associations").map_err(failed)?;
        let associations = rows
            .try_iter()
            .map_err(failed)?
            .map(|entry| {
                call.check()?;
                association(&entry.map_err(failed)?).map_err(failed)
            })
            .collect::<Result<_, _>>()?;
        Ok(Observation {
            source,
            revision,
            coverage: partial.map_or(Coverage::Complete, |reason| Coverage::Partial { reason }),
            associations,
        })
    }
}

impl Resolver for PythonResolver {
    fn observe(&self, call: &Call, lookup: &Lookup) -> Result<Vec<Observation>, Problem> {
        call.check()?;
        Python::attach(|py| {
            let failed = |error| self.failed(error);
            let input =
                lookup_value(&py.import(MODULE).map_err(failed)?, lookup).map_err(failed)?;
            let sources = py
                .import("bigip_control._calls")
                .and_then(|calls| {
                    let kwargs = pyo3::types::PyDict::new(py);
                    kwargs.set_item("active", Active(call.clone()))?;
                    calls
                        .getattr("call")?
                        .call((self.function.bind(py), input), Some(&kwargs))
                })
                .map_err(failed)?;
            call.check()?;
            sources
                .try_iter()
                .map_err(failed)?
                .map(|source| {
                    call.check()?;
                    self.source(call, &source.map_err(failed)?)
                })
                .collect()
        })
    }
}

pub(crate) type Outcome = (Result<Report, Error>, Option<PyErr>);

pub(crate) fn resolve(
    estate: &blocking::Estate,
    call: &Call,
    lookup: Lookup,
    resolver: Py<PyAny>,
) -> Outcome {
    let resolver = PythonResolver {
        function: resolver,
        cause: Mutex::new(None),
    };
    let report = estate.workload_associations(call, lookup, &resolver);
    let cause = resolver
        .cause
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    (report, cause)
}

pub(crate) fn result(py: Python<'_>, (report, cause): Outcome) -> PyResult<Py<PyAny>> {
    let report = report.map_err(|error| {
        let raised = raise(py, &error);
        if error.problem().code == INVALID {
            raised.set_cause(py, cause);
        }
        raised
    })?;
    let types = py.import(MODULE)?;
    let sources = report
        .observations()
        .iter()
        .map(|source| {
            let rows = source
                .associations
                .iter()
                .map(|row| {
                    let ambiguity = match &row.interpretation {
                        Match::Matched => None,
                        Match::Ambiguous { reason } => Some(reason),
                    };
                    types.call_method1(
                        "WorkloadAssociation",
                        (
                            workload_value(&types, &row.workload)?,
                            object_value(&types, &row.object)?,
                            ambiguity,
                        ),
                    )
                })
                .collect::<PyResult<Vec<_>>>()?;
            let partial = match &source.coverage {
                Coverage::Complete => None,
                Coverage::Partial { reason } => Some(reason),
            };
            types.call_method1(
                "AssociationSource",
                (
                    &source.source,
                    source.revision.as_deref(),
                    PyTuple::new(py, rows)?,
                    partial,
                ),
            )
        })
        .collect::<PyResult<Vec<_>>>()?;
    types
        .call_method1(
            "AssociationReport",
            (
                lookup_value(&types, report.lookup())?,
                PyTuple::new(py, sources)?,
            ),
        )
        .map(Bound::unbind)
}

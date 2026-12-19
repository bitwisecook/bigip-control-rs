// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Sources of the customer, and the place where the core calls them.

use std::sync::Arc;

use bigip_control::blocking::{self, Entry, Place as CorePlace};
use bigip_control::{
    Call, Class, ObjectRef, Observation as CoreObservation, ObservationSource, Problem,
};
use pyo3::prelude::*;

use crate::call::call_program;
use crate::error::problem_of_raised;
use crate::key::PyKey;
use crate::observation::PyObservation;

fn with_authority(observation: &mut CoreObservation, authority: &str) {
    observation.authority = authority.into();
    for part in observation.parts.values_mut() {
        with_authority(part, authority);
    }
}

/// Registers a source of the customer for the reads of an authority.
pub(crate) fn add_source(
    adaptor: &blocking::Adaptor,
    authority: &str,
    source: &Bound<'_, PyAny>,
    place: PyPlace,
) -> PyResult<()> {
    let name: String = source.getattr("name")?.extract()?;
    let source = PySource {
        object: source.clone().unbind(),
        name,
        authority: authority.into(),
        caller: place == PyPlace::Caller,
    };
    let place = match place {
        PyPlace::Caller => CorePlace::Caller,
        PyPlace::Any => CorePlace::Any,
    };
    adaptor.add_source(authority, Entry::Observations(Arc::new(source)), place);
    Ok(())
}

/// A source of the customer, written in Python: an object with `name` and
/// `observe(keys)`.
struct PySource {
    object: Py<PyAny>,
    name: String,
    authority: String,
    caller: bool,
}

impl ObservationSource for PySource {
    fn name(&self) -> &str {
        &self.name
    }

    fn observe(&self, _call: &Call, keys: &[ObjectRef]) -> Result<Vec<CoreObservation>, Problem> {
        Python::attach(|py| {
            let keys: Vec<PyKey> = keys.iter().cloned().map(PyKey).collect();
            let answer = self
                .object
                .bind(py)
                .getattr("observe")
                .and_then(|observe| {
                    let keys = keys.into_pyobject(py)?.into_any();
                    call_program(&observe, &[keys], self.caller)
                })
                .map_err(|e| problem_of_raised(py, &e, "bigip.source.raised"))?;
            let mut out = Vec::new();
            for item in answer
                .try_iter()
                .map_err(|e| problem_of_raised(py, &e, "bigip.source.answer"))?
            {
                let item = item.map_err(|e| problem_of_raised(py, &e, "bigip.source.answer"))?;
                let observation = item.extract::<PyObservation>().map_err(|_| {
                    Problem::new(
                        Class::Invalid,
                        "bigip.observation.invalid",
                        "observe gives Observation records",
                    )
                })?;
                let mut observation = observation.0;
                with_authority(&mut observation, &self.authority);
                out.push(observation);
            }
            Ok(out)
        })
    }
}

/// Where the core can call a function of the program.
#[pyclass(
    eq,
    eq_int,
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "Place"
)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PyPlace {
    /// Only on the thread of the caller.
    #[pyo3(name = "CALLER")]
    Caller,
    /// On any thread. The library takes the interpreter lock for each call.
    #[pyo3(name = "ANY")]
    Any,
}

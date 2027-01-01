// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Observations and the state of each field.

use std::collections::BTreeMap;

use bigip_control::inventory::{Classification, Evidence};
use bigip_control::{
    FieldState as CoreState, Observation as CoreObservation, Origin, Presence, Provenance,
    UnreadReason,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::key::PyKey;
use crate::value::{py_value, value_of};

/// The state of one field: known with its origin, null, unset, unread or
/// opaque.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "FieldState"
)]
#[derive(Clone)]
pub(crate) struct PyFieldState(pub(crate) CoreState);

#[pymethods]
impl PyFieldState {
    /// A value that the configuration gives.
    #[staticmethod]
    fn explicit(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(CoreState::explicit(value_of(value)?)))
    }

    /// A default value of a version of the pack.
    #[staticmethod]
    fn default(value: &Bound<'_, PyAny>, version: &str) -> PyResult<Self> {
        Ok(Self(CoreState::default_value(value_of(value)?, version)))
    }

    /// A value that the device calculated.
    #[staticmethod]
    fn calculated(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(CoreState::Known {
            value: value_of(value)?,
            origin: Origin::Calculated,
        }))
    }

    /// An explicit null.
    #[staticmethod]
    fn null() -> Self {
        Self(CoreState::ExplicitNull)
    }

    /// No value.
    #[staticmethod]
    fn unset() -> Self {
        Self(CoreState::Unset)
    }

    /// Not read, with a reason: not-requested, not-visible, truncated,
    /// unsupported, or another text for a failure.
    #[staticmethod]
    fn unread(reason: &str) -> Self {
        Self(CoreState::Unread(reason_of(reason)))
    }

    /// A value that the source cannot decode.
    #[staticmethod]
    fn opaque(text: &str) -> Self {
        Self(CoreState::Opaque(text.into()))
    }

    /// `known`, `null`, `unset`, `unread` or `opaque`.
    #[getter]
    fn state(&self) -> &'static str {
        match &self.0 {
            CoreState::Known { .. } => "known",
            CoreState::ExplicitNull => "null",
            CoreState::Unset => "unset",
            CoreState::Unread(_) => "unread",
            CoreState::Opaque(_) => "opaque",
        }
    }

    #[getter]
    fn value<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0.value().map(|v| py_value(py, v)).transpose()
    }

    /// `explicit`, `default`, `inherited` or `calculated` for a known value.
    #[getter]
    fn origin(&self) -> Option<&'static str> {
        match &self.0 {
            CoreState::Known { origin, .. } => Some(match origin {
                Origin::Explicit => "explicit",
                Origin::Default { .. } => "default",
                Origin::Inherited { .. } => "inherited",
                Origin::Calculated => "calculated",
            }),
            _ => None,
        }
    }

    fn __repr__(&self) -> String {
        format!("FieldState({:?})", self.0)
    }
}

fn reason_of(text: &str) -> UnreadReason {
    match text {
        "not-requested" => UnreadReason::NotRequested,
        "not-visible" => UnreadReason::NotVisible,
        "truncated" => UnreadReason::Truncated,
        "unsupported" => UnreadReason::Unsupported,
        other => UnreadReason::Failed(other.into()),
    }
}

/// Object classification and any marker evidence from the source.
#[pyclass(
    frozen,
    eq,
    module = "bigip_control._native",
    name = "ObjectClassification"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PyObjectClassification {
    /// The observed class: `system`, `user` or `unknown`.
    #[pyo3(get)]
    kind: &'static str,
    /// Catalogue name of the marker, when classified.
    #[pyo3(get)]
    field: Option<&'static str>,
    /// Source of the marker, when classified.
    #[pyo3(get)]
    source: Option<String>,
    /// Observed marker revision, when reported by that source.
    #[pyo3(get)]
    revision: Option<u64>,
}

impl From<Classification<'_>> for PyObjectClassification {
    fn from(classification: Classification<'_>) -> Self {
        let (kind, evidence) = match classification {
            Classification::System(evidence) => ("system", Some(evidence)),
            Classification::User(evidence) => ("user", Some(evidence)),
            _ => ("unknown", None),
        };
        Self {
            kind,
            field: evidence.map(Evidence::field),
            source: evidence.map(|evidence| evidence.provenance().source.to_string()),
            revision: evidence.and_then(|evidence| evidence.provenance().revision),
        }
    }
}

/// The canonical observation of one object, in the form of the catalogue.
#[pyclass(from_py_object, module = "bigip_control._native", name = "Observation")]
#[derive(Clone)]
pub(crate) struct PyObservation(pub(crate) CoreObservation, Option<PyObjectClassification>);

impl From<CoreObservation> for PyObservation {
    fn from(observation: CoreObservation) -> Self {
        Self(observation, None)
    }
}

impl PyObservation {
    pub(crate) fn projected(
        observation: CoreObservation,
        classification: Classification<'_>,
    ) -> Self {
        Self(observation, Some(classification.into()))
    }
}

#[pymethods]
impl PyObservation {
    /// An observation of a key. `presence` is `present`, `absent` or
    /// `unknown`. `revision` is the revision of the device, when the source
    /// has it, and `complete` says that every part was read.
    #[new]
    #[pyo3(signature = (key, *, source, revision = None, complete = true, presence = "present"))]
    #[expect(clippy::needless_pass_by_value, reason = "a key arrives by value")]
    fn new(
        key: PyKey,
        source: &str,
        revision: Option<u64>,
        complete: bool,
        presence: &str,
    ) -> PyResult<Self> {
        let provenance = Provenance {
            source: source.into(),
            revision,
            complete,
        };
        let mut observation = CoreObservation::present("", key.0.clone(), provenance);
        observation.presence = match presence {
            "present" => Presence::Present,
            "absent" => Presence::Absent,
            "unknown" => Presence::Unknown(UnreadReason::NotVisible),
            other => {
                return Err(PyValueError::new_err(format!(
                    "{other} is not present, absent or unknown"
                )));
            }
        };
        Ok(Self::from(observation))
    }

    #[getter]
    fn key(&self) -> PyKey {
        PyKey(self.0.key.clone())
    }

    #[getter]
    fn presence(&self) -> &'static str {
        match self.0.presence {
            Presence::Present => "present",
            Presence::Absent => "absent",
            Presence::Unknown(_) => "unknown",
        }
    }

    #[getter]
    fn source(&self) -> String {
        self.0.provenance.source.to_string()
    }

    #[getter]
    fn revision(&self) -> Option<u64> {
        self.0.provenance.revision
    }

    #[getter]
    fn complete(&self) -> bool {
        self.0.provenance.complete
    }

    /// Classification from the pinned observation, also on projected inventory rows.
    #[getter]
    fn classification(&self) -> PyObjectClassification {
        self.1
            .clone()
            .unwrap_or_else(|| Classification::of(&self.0).into())
    }

    /// The fields, by name.
    #[getter]
    fn fields(&self) -> BTreeMap<String, PyFieldState> {
        self.0
            .fields
            .iter()
            .map(|(k, v)| (k.to_string(), PyFieldState(v.clone())))
            .collect()
    }

    /// The parts, such as the members of a pool, by name.
    #[getter]
    fn parts(&self) -> BTreeMap<String, Self> {
        self.0
            .parts
            .iter()
            .map(|(k, v)| (k.to_string(), Self::from(v.clone())))
            .collect()
    }

    /// The nested blocks of each field that has some, in the order of the source.
    #[getter]
    fn blocks(&self) -> BTreeMap<String, Vec<Self>> {
        let all = |blocks: &Vec<_>| blocks.iter().cloned().map(Self::from).collect();
        let blocks = self.0.blocks.iter();
        blocks.map(|(k, v)| (k.to_string(), all(v))).collect()
    }

    /// The state of a field. A field that is not there is not requested.
    fn field(&self, name: &str) -> PyFieldState {
        PyFieldState(self.0.field(name))
    }

    /// The driver of each field that another driver of the device gave,
    /// because the driver of `source` does not give it.
    #[getter]
    fn sources(&self) -> BTreeMap<String, String> {
        self.0
            .sources
            .iter()
            .map(|(k, v)| (k.to_string(), v.source.to_string()))
            .collect()
    }

    /// The driver that gave a field.
    fn source_of(&self, name: &str) -> String {
        self.0.source_of(name).source.to_string()
    }

    /// Each field that another driver gives with a different value: the
    /// driver and its value. The field keeps the value of the first driver.
    #[getter]
    fn differences(&self) -> BTreeMap<String, Vec<(String, PyFieldState)>> {
        self.0
            .differences
            .iter()
            .map(|(k, others)| {
                let others = others
                    .iter()
                    .map(|(p, s)| (p.source.to_string(), PyFieldState(s.clone())))
                    .collect();
                (k.to_string(), others)
            })
            .collect()
    }

    /// Sets the state of a field.
    fn set(&mut self, name: &str, state: &PyFieldState) {
        self.0.fields.insert(name.into(), state.0.clone());
        if name == "built-in" {
            self.1 = None;
        }
    }

    /// Adds a part. Its name is the name of its key.
    fn add_part(&mut self, part: &Self) -> PyResult<()> {
        let name = part
            .0
            .key
            .name
            .as_deref()
            .ok_or_else(|| PyValueError::new_err("a part has a name"))?;
        self.0.parts.insert(name.into(), part.0.clone());
        Ok(())
    }

    /// Adds a nested block to a field. The blocks keep their order.
    fn add_block(&mut self, field: &str, block: &Self) {
        let blocks = self.0.blocks.entry(field.into()).or_default();
        blocks.push(block.0.clone());
    }

    /// True when both give the same facts, whatever their sources.
    fn same_facts(&self, other: &Self) -> bool {
        self.0.same_facts(&other.0)
    }

    fn __repr__(&self) -> String {
        format!(
            "Observation({:?}, {})",
            self.0.key.name.as_deref().unwrap_or_default(),
            self.presence()
        )
    }
}

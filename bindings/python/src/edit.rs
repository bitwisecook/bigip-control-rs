// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The edit handles of a pool and its members.

use std::sync::Arc;

use bigip_control::blocking;
use bigip_control::{ObjectRef, Value};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::key::PyKey;
use crate::transaction::{Shared, locked};

/// The typed edit handle of a pool in a draft.
pub(crate) fn pool_edit(tx: &Shared, key: &PyKey) -> PyResult<PyPoolEdit> {
    if key.0.kind.path() != "ltm/pool" {
        return Err(PyValueError::new_err(format!(
            "{} has no typed edit handle yet",
            key.0.kind.path()
        )));
    }
    Ok(PyPoolEdit {
        tx: Arc::clone(tx),
        key: key.0.clone(),
    })
}

/// The edit handle of a pool.
#[pyclass(frozen, module = "bigip_control._native", name = "PoolEdit")]
pub(crate) struct PyPoolEdit {
    tx: Shared,
    key: ObjectRef,
}

#[pymethods]
impl PyPoolEdit {
    /// The members, by full name or by a short name in the partition of the
    /// pool.
    #[getter]
    fn members(&self) -> PyMembers {
        PyMembers {
            tx: Arc::clone(&self.tx),
            key: self.key.clone(),
        }
    }
}

/// The members of a pool edit.
#[pyclass(frozen, module = "bigip_control._native", name = "MemberEdits")]
pub(crate) struct PyMembers {
    tx: Shared,
    key: ObjectRef,
}

#[pymethods]
impl PyMembers {
    fn __getitem__(&self, name: &str) -> PyMemberEdit {
        PyMemberEdit {
            tx: Arc::clone(&self.tx),
            key: self.key.clone(),
            name: blocking::member_name(&self.key, name),
        }
    }
}

/// The edit handle of one member.
#[pyclass(frozen, module = "bigip_control._native", name = "MemberEdit")]
pub(crate) struct PyMemberEdit {
    tx: Shared,
    key: ObjectRef,
    name: String,
}

#[pymethods]
impl PyMemberEdit {
    #[getter]
    fn name(&self) -> String {
        self.name.clone()
    }

    /// The ratio that this transaction sets, or `None`.
    #[getter]
    fn ratio(&self) -> PyResult<Option<i64>> {
        let tx = locked(&self.tx)?;
        Ok(tx
            .edits()
            .filter_map(|edit| {
                let bigip_control::Edit::Set { key, path, value } = edit else {
                    return None;
                };
                (key == &self.key
                    && path.0.iter().map(AsRef::as_ref).eq([
                        "members",
                        self.name.as_str(),
                        "ratio",
                    ]))
                .then_some(value)
            })
            .last()
            .and_then(|v| {
                if let Value::Integer(n) = v {
                    Some(*n)
                } else {
                    None
                }
            }))
    }

    #[setter]
    fn set_ratio(&self, ratio: i64) -> PyResult<()> {
        locked(&self.tx)?.set(
            &self.key,
            &["members", self.name.as_str(), "ratio"],
            Value::Integer(ratio),
        );
        Ok(())
    }
}

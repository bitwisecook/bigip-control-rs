// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The calls of the generated edit classes on a transaction.

use bigip_control::{Edit, FieldPath, ObjectRef, Value, blocking};
use pyo3::prelude::*;

use crate::key::PyKey;

/// The value that the edits of a transaction give a field, or `None` if they do
/// not set it.
pub(crate) fn edited(tx: &blocking::Transaction, key: &ObjectRef, path: &[&str]) -> Option<Value> {
    let here = |held: &ObjectRef, at: &FieldPath| {
        held == key && at.0.iter().map(AsRef::as_ref).eq(path.iter().copied())
    };
    let last = tx.edits().filter_map(|edit| match edit {
        Edit::Set { key, path, value } if here(key, path) => Some(Some(value.clone())),
        Edit::Clear { key, path } if here(key, path) => Some(None),
        _ => None,
    });
    last.last().flatten()
}

/// The full name of a member of a pool: a short name is in the partition of the
/// pool.
#[pyfunction]
#[expect(clippy::needless_pass_by_value, reason = "a key arrives by value")]
pub(crate) fn member_name(pool: PyKey, name: &str) -> String {
    blocking::member_name(&pool.0, name)
}

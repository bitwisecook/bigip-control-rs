// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The status of a cache.

use bigip_control::blocking::CacheStatus;
use pyo3::prelude::*;

/// What a cache holds now.
#[pyclass(
    frozen,
    get_all,
    eq,
    module = "bigip_control.driver",
    name = "CacheStatus"
)]
#[derive(PartialEq)]
pub(crate) struct PyCacheStatus {
    entries: usize,
    bytes: usize,
    hits: u64,
    misses: u64,
    writes: usize,
}

impl From<CacheStatus> for PyCacheStatus {
    fn from(status: CacheStatus) -> Self {
        Self {
            entries: status.entries,
            bytes: status.bytes,
            hits: status.hits,
            misses: status.misses,
            writes: status.writes,
        }
    }
}

#[pymethods]
impl PyCacheStatus {
    fn __repr__(&self) -> String {
        format!(
            "CacheStatus(entries={}, bytes={}, hits={}, misses={}, writes={})",
            self.entries, self.bytes, self.hits, self.misses, self.writes
        )
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Caches and lists of drivers.

use std::time::Duration;

use bigip_control::blocking::{CacheOptions, CacheStatus, Driver};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::connection::{Entry, entry};

/// A driver with a cache in front of another driver.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "CachedDriver"
)]
#[derive(Clone)]
pub(crate) struct PyCachedDriver(pub(crate) Entry);

#[pymethods]
impl PyCachedDriver {
    /// Keeps the answers of `driver` for `max_age`, in at most `max_bytes` of
    /// memory. Only `Device.load` and `Device.names` use them.
    #[new]
    #[pyo3(signature = (driver, max_age, *, max_bytes = 64 * 1024 * 1024))]
    fn new(driver: &Bound<'_, PyAny>, max_age: Duration, max_bytes: usize) -> PyResult<Self> {
        if max_bytes == 0 {
            return Err(PyValueError::new_err("a cache needs memory"));
        }
        let Entry(driver, slow) = entry(driver)?;
        let options = CacheOptions::new(max_age).max_bytes(max_bytes);
        Ok(Self(Entry(driver.cached(options), slow)))
    }
}

/// One driver from the drivers of one device, in order.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "DriverList"
)]
#[derive(Clone)]
pub(crate) struct PyDriverList(pub(crate) Entry);

#[pymethods]
impl PyDriverList {
    /// Reads from the first driver that answers, and writes through the first
    /// that can carry the change.
    #[new]
    fn new(drivers: &Bound<'_, PyAny>) -> PyResult<Self> {
        let drivers = drivers.try_iter()?.map(|driver| entry(&driver?));
        let drivers = drivers.collect::<PyResult<Vec<_>>>()?;
        let slow = drivers.iter().any(|driver| driver.1);
        let list = Driver::list(drivers.into_iter().map(|driver| driver.0));
        Ok(Self(Entry(list, slow)))
    }
}

/// What a cache holds now.
#[pyclass(
    frozen,
    get_all,
    eq,
    module = "bigip_control._native",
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

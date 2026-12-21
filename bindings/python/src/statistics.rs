// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Statistics associated with a configuration view.

use bigip_control::stats::{Facet, Refused, Sample, Unjoined};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::key::PyKey;
use crate::value::py_value;
use crate::view::PyView;

#[pyclass(frozen, module = "bigip_control._native", name = "Statistics")]
pub(crate) struct PyStatistics(pub(crate) Facet);

#[pymethods]
impl PyStatistics {
    #[getter]
    fn view(&self) -> PyView {
        PyView(self.0.view().clone())
    }

    #[pyo3(signature = (key = None))]
    fn samples(&self, key: Option<&PyKey>) -> Vec<PyStatisticSample> {
        match key {
            Some(key) => self
                .0
                .samples(&key.0)
                .iter()
                .cloned()
                .map(PyStatisticSample)
                .collect(),
            None => self
                .0
                .all_samples()
                .cloned()
                .map(PyStatisticSample)
                .collect(),
        }
    }

    #[getter]
    fn unjoined(&self) -> Vec<PyUnjoinedStatisticRow> {
        self.0
            .unjoined()
            .iter()
            .cloned()
            .map(PyUnjoinedStatisticRow)
            .collect()
    }

    #[getter]
    fn refused(&self) -> Vec<PyRefusedStatistic> {
        self.0
            .refused()
            .iter()
            .cloned()
            .map(PyRefusedStatistic)
            .collect()
    }
}

#[pyclass(frozen, module = "bigip_control._native", name = "StatisticSample")]
pub(crate) struct PyStatisticSample(Sample);

#[pymethods]
impl PyStatisticSample {
    #[getter]
    fn object(&self) -> PyKey {
        PyKey(self.0.object.clone())
    }

    #[getter]
    fn source(&self) -> &str {
        &self.0.source.0
    }

    #[getter]
    fn authority(&self) -> &str {
        &self.0.authority
    }

    #[getter]
    fn epoch(&self) -> Option<&str> {
        self.0.epoch.as_ref().map(|epoch| epoch.0.as_ref())
    }

    #[getter]
    fn time_unix_ns(&self) -> Option<i128> {
        self.0.time_unix_ns()
    }

    #[getter]
    fn values<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let values = PyDict::new(py);
        for (statistic, value) in &self.0.values {
            values.set_item(statistic.as_str(), py_value(py, value)?)?;
        }
        Ok(values)
    }
}

#[pyclass(
    frozen,
    module = "bigip_control._native",
    name = "UnjoinedStatisticRow"
)]
pub(crate) struct PyUnjoinedStatisticRow(Unjoined);

#[pymethods]
impl PyUnjoinedStatisticRow {
    #[getter]
    fn kind(&self) -> String {
        self.0.kind.path()
    }

    #[getter]
    fn keys<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let keys = PyDict::new(py);
        for (name, key) in &self.0.keys {
            keys.set_item(name.as_ref(), key.as_ref())?;
        }
        Ok(keys)
    }

    #[getter]
    fn matches(&self) -> Vec<PyKey> {
        self.0.matches.iter().cloned().map(PyKey).collect()
    }
}

#[pyclass(frozen, module = "bigip_control._native", name = "RefusedStatistic")]
pub(crate) struct PyRefusedStatistic(Refused);

#[pymethods]
impl PyRefusedStatistic {
    #[getter]
    fn object(&self) -> PyKey {
        PyKey(self.0.object.clone())
    }

    #[getter]
    fn statistic(&self) -> &str {
        self.0.statistic.as_str()
    }

    #[getter]
    fn text(&self) -> &str {
        &self.0.text
    }
}

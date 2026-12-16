// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A driver that the user writes in Python.

use bigip_control::{
    api::Api,
    appliance::Appliance,
    http::{Request, Response},
    managed::ReadError,
    transport::{Error, Transport},
};
use bigip_control_protocol::{Failure, secrets::write_over};
use pyo3::{
    prelude::*,
    types::{PyBytes, PyDict},
};

use serde_json::json;

use crate::adaptor::{read_error, value_error};

/// Sends each request with the `send` method of a Python object.
pub(crate) struct PyTransport(pub(crate) Py<PyAny>);

/// The text has only the type, because an exception can repeat a request.
#[derive(Debug)]
struct Raised {
    kind: String,
    error: PyErr,
}

impl std::fmt::Display for Raised {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "the driver raised {}", self.kind)
    }
}

impl std::error::Error for Raised {}

/// Returns the exception from the driver that caused an error.
pub(crate) fn raised<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a PyErr> {
    if let Some(raised) = error.downcast_ref::<Raised>() {
        return Some(&raised.error);
    }
    raised(error.source()?)
}

impl Transport for PyTransport {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error> {
        Python::attach(|py| {
            self.exchange(py, &request).map_err(|error| {
                let kind = error
                    .get_type(py)
                    .name()
                    .map_or_else(|_| "an exception".into(), |name| name.to_string());
                Error::Other(Box::new(Raised { kind, error }))
            })
        })
    }
}

impl PyTransport {
    fn exchange(&self, py: Python<'_>, request: &Request<Vec<u8>>) -> PyResult<Response<Vec<u8>>> {
        let headers = request
            .headers()
            .iter()
            .map(|(name, value)| Ok((name.as_str(), value.to_str().map_err(value_error)?)))
            .collect::<PyResult<Vec<_>>>()?;
        let fields = PyDict::new(py);
        fields.set_item("method", request.method().as_str())?;
        fields.set_item("target", request.uri().to_string())?;
        fields.set_item("headers", pyo3::types::PyTuple::new(py, headers)?)?;
        fields.set_item("content", PyBytes::new(py, request.body()))?;
        let message = py
            .import("bigip_control.drivers")?
            .getattr("Request")?
            .call((), Some(&fields))?;
        let answer = self.0.bind(py).call_method1("send", (message,))?;
        let mut response = Response::builder().status(answer.getattr("status")?.extract::<u16>()?);
        for pair in answer.getattr("headers")?.try_iter()? {
            let (name, value) = pair?.extract::<(String, String)>()?;
            // ISO 8859-1 keeps a byte that is not ASCII.
            let value = value
                .chars()
                .map(|character| u8::try_from(character).map_err(value_error))
                .collect::<PyResult<Vec<_>>>()?;
            response = response.header(name, value);
        }
        response
            .body(answer.getattr("content")?.extract::<Vec<u8>>()?)
            .map_err(value_error)
    }
}

pub(crate) fn connect(driver: Py<PyAny>) -> Result<Appliance<PyTransport>, ReadError> {
    Ok(Appliance::connect(Api::new(PyTransport(driver)))?)
}

/// Writes the value of a token through a driver in Python. The answer has the
/// `result` or the `error` that the `secret_write` operation gives.
#[pyfunction]
pub(crate) fn write_secret(
    py: Python<'_>,
    driver: Py<PyAny>,
    target: &str,
    token: &str,
    value: Vec<u8>,
) -> PyResult<String> {
    let value = value.into();
    let device = py
        .detach(|| connect(driver))
        .map_err(|error| read_error(py, &error))?;
    let write = || -> Result<_, Failure> {
        let (target, token) = (serde_json::from_str(target)?, serde_json::from_str(token)?);
        write_over(device, &target, &token, value)
    };
    let answer = match py.detach(write) {
        Ok(state) => json!({"result": {"state": state}}),
        Err(failure) => json!({"error": failure}),
    };
    Ok(answer.to_string())
}

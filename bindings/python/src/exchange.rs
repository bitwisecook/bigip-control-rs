// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Drivers of the program.

use bigip_control::transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Problem};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyTuple};

use crate::call::call_program;
use crate::error::problem_of_raised;

/// A driver of iControl REST, written in Python: `send(request)` with the
/// `Request` and `Response` of `bigip_control.transport`.
pub(crate) struct PyExchange(pub(crate) Py<PyAny>);

impl HttpExchange for PyExchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        Python::attach(|py| {
            let raised = |e: PyErr| {
                problem_of_raised(py, &e, "bigip.driver.raised")
                    .delivered(bigip_control::Delivery::MaybeDelivered)
            };
            let fields = PyDict::new(py);
            fields.set_item("method", &request.method).map_err(raised)?;
            fields.set_item("target", &request.path).map_err(raised)?;
            let headers: Vec<(String, String)> = request.headers.clone();
            fields
                .set_item("headers", PyTuple::new(py, headers).map_err(raised)?)
                .map_err(raised)?;
            fields
                .set_item("content", PyBytes::new(py, &request.body))
                .map_err(raised)?;
            let message = py
                .import("bigip_control.transport")
                .and_then(|m| m.getattr("Request"))
                .and_then(|c| c.call((), Some(&fields)))
                .map_err(raised)?;
            let answer = self
                .0
                .bind(py)
                .getattr("send")
                .and_then(|send| call_program(&send, &[message], false))
                .map_err(raised)?;
            let status = answer
                .getattr("status")
                .and_then(|s| s.extract::<u16>())
                .map_err(raised)?;
            let mut headers = Vec::new();
            for pair in answer
                .getattr("headers")
                .and_then(|h| h.try_iter())
                .map_err(raised)?
            {
                headers.push(
                    pair.and_then(|p| p.extract::<(String, String)>())
                        .map_err(raised)?,
                );
            }
            let body = answer
                .getattr("content")
                .and_then(|c| c.extract::<Vec<u8>>())
                .map_err(raised)?;
            Ok(HttpReply {
                status,
                headers,
                body,
            })
        })
    }

    fn protects_secrets(&self) -> bool {
        Python::attach(|py| {
            self.0
                .bind(py)
                .getattr("verifies_tls")
                .and_then(|v| v.extract::<bool>())
                .unwrap_or(false)
        })
    }
}

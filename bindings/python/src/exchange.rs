// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Drivers of the program.

use std::cell::RefCell;

use bigip_control::transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_control::{Call, Class, Problem};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyTuple};

use crate::call::call_program;
use crate::error::problem_of_raised;

/// A driver of iControl REST, written in Python: `send(request)` with the
/// `Request` and `Response` of `bigip_control.transport`.
pub(crate) struct PyExchange(pub(crate) Py<PyAny>);

/// The exception of the last request.
#[derive(Default)]
struct Raised(Option<PyErr>);

thread_local! {
    /// Set only while an operation on this thread asks for the exception.
    static RAISED: RefCell<Option<Raised>> = const { RefCell::new(None) };
}

/// Runs one operation, and gives the exception that its last request raised.
pub(crate) fn capture<T>(run: impl FnOnce() -> T) -> (T, Option<PyErr>) {
    // An exchange can start an operation of its own, so the outer slot comes back at the end.
    struct Restore(Option<Raised>);
    impl Drop for Restore {
        fn drop(&mut self) {
            RAISED.replace(self.0.take());
        }
    }

    let _restore = Restore(RAISED.replace(Some(Raised::default())));
    let result = run();
    (result, RAISED.take().and_then(|slot| slot.0))
}

fn keep(raised: Option<PyErr>) {
    RAISED.with_borrow_mut(|slot| {
        if let Some(slot) = slot {
            slot.0 = raised;
        }
    });
}

impl HttpExchange for PyExchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        keep(None);
        Python::attach(|py| {
            let raised = |e: PyErr| {
                keep(Some(e.clone_ref(py)));
                let mut problem = problem_of_raised(py, &e, "bigip.driver.raised");
                // An exchange that raises gave no answer, as in each other language.
                if problem.class == Class::Unknown {
                    problem.class = Class::Unavailable;
                }
                problem.delivered(bigip_control::Delivery::MaybeDelivered)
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A driver that the user writes in Python.

use std::cell::RefCell;

use bigip_control::{
    Call, Class, Delivery, Problem,
    http::{
        Method, StatusCode, Uri,
        header::{HeaderName, HeaderValue},
    },
    transport::{HttpExchange, HttpReply, HttpRequest},
};
use bigip_control_protocol::invoke_bytes_over;
use pyo3::{
    prelude::*,
    types::{PyBytes, PyDict, PyTuple},
};

use crate::adaptor::value_error;

/// Sends each request with the `send` method of a Python object.
pub(crate) struct PyTransport(pub(crate) Py<PyAny>);

thread_local! {
    static RAISED: RefCell<Option<PyErr>> = const { RefCell::new(None) };
}

/// Captures a host exception for this synchronous operation. A reentrant
/// operation restores the outer operation's slot when it finishes.
pub(crate) fn capture<T>(run: impl FnOnce() -> T) -> (T, Option<PyErr>) {
    struct Restore(Option<PyErr>);
    impl Drop for Restore {
        fn drop(&mut self) {
            RAISED.replace(self.0.take());
        }
    }

    let _restore = Restore(RAISED.take());
    let result = run();
    (result, RAISED.take())
}

impl HttpExchange for PyTransport {
    fn protects_secrets(&self) -> bool {
        Python::attach(|py| {
            self.0
                .bind(py)
                .getattr("verifies_tls")
                .and_then(|value| value.extract::<bool>())
                .unwrap_or(false)
        })
    }

    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        RAISED.take();
        call.check()?;
        let invalid = || {
            Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                "invalid HTTP request",
            )
        };
        let method = Method::from_bytes(request.method.as_bytes()).map_err(|_| invalid())?;
        let target: Uri = request.path.parse().map_err(|_| invalid())?;
        let headers = request
            .headers
            .iter()
            .map(|(name, value)| {
                let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid())?;
                let bytes: Vec<_> = value
                    .chars()
                    .map(u8::try_from)
                    .collect::<Result<_, _>>()
                    .map_err(|_| invalid())?;
                HeaderValue::from_bytes(&bytes).map_err(|_| invalid())?;
                Ok((name, value))
            })
            .collect::<Result<Vec<_>, Problem>>()?;

        Python::attach(|py| {
            let result = self.send(
                py,
                method.as_str(),
                &target.to_string(),
                &headers,
                &request.body,
            );
            result.map_err(|error| {
                let kind = error
                    .get_type(py)
                    .name()
                    .map_or_else(|_| "an exception".into(), |name| name.to_string());
                RAISED.replace(Some(error));
                Problem::new(
                    Class::Unavailable,
                    "bigip.driver.failed",
                    format!("the driver raised {kind}"),
                )
                .delivered(Delivery::MaybeDelivered)
            })
        })
    }
}

impl PyTransport {
    fn send(
        &self,
        py: Python<'_>,
        method: &str,
        target: &str,
        headers: &[(HeaderName, &String)],
        body: &[u8],
    ) -> PyResult<HttpReply> {
        let fields = PyDict::new(py);
        fields.set_item("method", method)?;
        fields.set_item("target", target)?;
        fields.set_item(
            "headers",
            PyTuple::new(
                py,
                headers
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str())),
            )?,
        )?;
        fields.set_item("content", PyBytes::new(py, body))?;
        let message = py
            .import("bigip_control.transport")?
            .getattr("Request")?
            .call((), Some(&fields))?;
        let answer = self.0.bind(py).call_method1("send", (message,))?;
        let status =
            StatusCode::from_u16(answer.getattr("status")?.extract()?).map_err(value_error)?;
        let mut headers = Vec::new();
        for pair in answer.getattr("headers")?.try_iter()? {
            let (name, value) = pair?.extract::<(String, String)>()?;
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(value_error)?;
            let bytes = value
                .chars()
                .map(u8::try_from)
                .collect::<Result<Vec<_>, _>>()
                .map_err(value_error)?;
            HeaderValue::from_bytes(&bytes).map_err(value_error)?;
            headers.push((name.as_str().into(), value));
        }
        Ok(HttpReply {
            status: status.as_u16(),
            headers,
            body: answer.getattr("content")?.extract()?,
        })
    }
}

/// Runs one protocol operation, returning the JSON answer and the last
/// exception raised by the callback.
#[pyfunction]
pub(crate) fn invoke_over(
    py: Python<'_>,
    driver: Py<PyAny>,
    request: &str,
) -> PyResult<(String, Option<PyErr>)> {
    let (answer, raised) =
        py.detach(|| capture(|| invoke_bytes_over(request.as_bytes(), PyTransport(driver))));
    Ok((answer.map_err(value_error)?, raised))
}

/// Runs an inspection through the connection of a native REST driver.
#[pyfunction]
#[pyo3(signature = (driver, request, providers=None))]
pub(crate) fn inspect_rest(
    py: Python<'_>,
    driver: &crate::connection::PyRestDriver,
    request: &str,
    providers: Option<&crate::connection::PyProviders>,
) -> PyResult<String> {
    let connection = driver.primary_connection();
    if connection.1 || providers.is_some_and(|provider| provider.1) {
        return Err(crate::call::async_in_sync(py));
    }
    if let Some(providers) = providers {
        providers.0.configure_connection(&connection.0);
    }
    py.detach(|| invoke_bytes_over(request.as_bytes(), connection.0.clone()))
        .map_err(value_error)
}

/// Runs one raw tmsh operation through the connection of a native driver.
#[pyfunction]
#[pyo3(signature = (driver, request, providers=None))]
pub(crate) fn invoke_tmsh(
    py: Python<'_>,
    driver: &crate::connection::PyTmshDriver,
    request: &str,
    providers: Option<&crate::connection::PyProviders>,
) -> PyResult<String> {
    let connection = driver.primary_connection();
    if connection.1 || providers.is_some_and(|provider| provider.1) {
        return Err(crate::call::async_in_sync(py));
    }
    if let Some(ssh) = connection.0.ssh_carrier() {
        if let Some(providers) = providers {
            providers.0.configure_connection(&connection.0);
        }
        let writer = bigip_control_protocol::driver::tmsh::SshWriter::provided(
            ssh.clone(),
            bigip_control_protocol::adaptor::raw::Gate::default(),
        );
        return py
            .detach(|| bigip_control_protocol::invoke_tmsh_over_ssh(request.as_bytes(), &writer))
            .map_err(value_error);
    }
    let origin = connection.0.shell_rest_origin().ok_or_else(|| {
        pyo3::exceptions::PyTypeError::new_err(
            "raw tmsh requires an SSH or shell-over-REST connection",
        )
    })?;
    if connection.0.account() != origin.account() || connection.0.authority() != origin.authority()
    {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "raw tmsh must keep the account and authority of its REST origin",
        ));
    }
    if let Some(providers) = providers {
        providers.0.configure_connection(origin);
    }
    let origin = origin.clone();
    py.detach(|| invoke_bytes_over(request.as_bytes(), origin))
        .map_err(value_error)
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The raw layer: one operation of the binding protocol on a driver, without an adaptor.

use std::collections::BTreeMap;

use bigip_control::{Class, Delivery, Problem, blocking::Providers};
use bigip_control_protocol::{ConnectedDriver, adaptor::raw::Gate};
use pyo3::prelude::*;

use crate::call::{async_in_sync, wait};
use crate::connection::{PyArchiveDriver, PyProviders, PyRestDriver, PyTmshDriver};
use crate::exchange::capture;

#[derive(FromPyObject)]
pub(crate) enum PyConnectedDriver {
    Archive(PyArchiveDriver),
    Rest(PyRestDriver),
    Tmsh(PyTmshDriver),
}

impl PyConnectedDriver {
    fn is_async(&self) -> bool {
        match self {
            Self::Archive(driver) => driver.is_async(),
            Self::Rest(driver) => driver.primary_connection().1,
            Self::Tmsh(driver) => driver.primary_connection().1,
        }
    }

    fn native(self) -> ConnectedDriver {
        match self {
            Self::Archive(driver) => ConnectedDriver::Archive(driver.driver().clone()),
            Self::Rest(driver) => ConnectedDriver::Rest(driver.primary_connection().0.clone()),
            Self::Tmsh(driver) => ConnectedDriver::Tmsh(driver.primary_connection().0.clone()),
        }
    }
}

fn shared(providers: Option<&PyProviders>) -> Providers {
    providers.map_or_else(Providers::in_memory, |providers| providers.0.clone())
}

/// The request ran, but its reply is not JSON.
fn unencodable(error: &serde_json::Error, sent: bool) -> bigip_control::Error {
    let problem = Problem::new(
        Class::Internal,
        "bigip.protocol.internal",
        error.to_string(),
    );
    if sent {
        problem.delivered(Delivery::MaybeDelivered).into()
    } else {
        problem.into()
    }
}

/// Runs one raw operation on the connection of a driver. Gives the JSON reply, and the last
/// exception of an exchange of the program. After the limit, it sends nothing more.
#[pyfunction]
#[pyo3(signature = (driver, request, providers=None, timeout=None))]
pub(crate) fn invoke_driver(
    py: Python<'_>,
    driver: PyConnectedDriver,
    request: String,
    providers: Option<&PyProviders>,
    timeout: Option<f64>,
) -> PyResult<(String, Option<PyErr>)> {
    if providers.is_some_and(|p| p.1) || driver.is_async() {
        return Err(async_in_sync(py));
    }
    // It can hold a resolved secret.
    let request = zeroize::Zeroizing::new(request);
    let (driver, providers) = (driver.native(), shared(providers));
    wait(
        py,
        timeout,
        false,
        || None,
        move |call| {
            let gate = Gate::new(call.clone(), call.clone());
            let (reply, raised) = capture(|| {
                bigip_control_protocol::invoke_over_driver(
                    request.as_bytes(),
                    &driver,
                    &providers,
                    &gate,
                )
            });
            Ok((
                reply.map_err(|error| unencodable(&error, gate.sent()))?,
                raised,
            ))
        },
    )
}

/// Runs one operation of an estate over the drivers of its authorities.
#[pyfunction]
#[pyo3(signature = (request, drivers, providers=None))]
pub(crate) fn invoke_drivers(
    py: Python<'_>,
    request: String,
    drivers: BTreeMap<String, PyConnectedDriver>,
    providers: Option<&PyProviders>,
) -> PyResult<String> {
    if providers.is_some_and(|p| p.1) || drivers.values().any(PyConnectedDriver::is_async) {
        return Err(async_in_sync(py));
    }
    let drivers = drivers
        .into_iter()
        .map(|(authority, driver)| (authority, driver.native()))
        .collect();
    let providers = shared(providers);
    wait(
        py,
        None,
        false,
        || None,
        move |_| {
            bigip_control_protocol::invoke_with_drivers(&request, drivers, &providers)
                .map_err(|error| unencodable(&error, false))
        },
    )
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The raw layer: one operation of the binding protocol on a driver, without an adaptor.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::time::SystemTime;

use bigip_control::stats::rrd;
use bigip_control::{
    Class, Delivery, Kind, Problem, blocking::Providers, managed::InventoryRequest,
};
use bigip_control_protocol::{
    ConnectedDriver, Failure,
    adaptor::raw::{Gate, session},
    driver::rest::sample_rrd_history,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::call::{async_in_sync, wait};
use crate::connection::{PyArchiveDriver, PyProviders, PyRestDriver, PyTmshDriver};
use crate::error::raise_record;
use crate::exchange::capture;
use crate::observation::PyObservation;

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

type Inventory = (String, String, String, String, u64, Vec<PyObservation>);

/// Reads selected running fields through a native REST driver.
#[pyfunction]
#[pyo3(signature = (driver, authority, kind, partition, fields, page_size, max_rows, providers=None, timeout=None))]
#[expect(
    clippy::too_many_arguments,
    reason = "the arguments describe the selection and native call"
)]
pub(crate) fn inventory_rest(
    py: Python<'_>,
    driver: &PyRestDriver,
    authority: String,
    kind: &str,
    partition: String,
    fields: Vec<String>,
    page_size: usize,
    max_rows: usize,
    providers: Option<&PyProviders>,
    timeout: Option<f64>,
) -> PyResult<Inventory> {
    let connection = driver.primary_connection();
    if connection.1 || providers.is_some_and(|p| p.1) {
        return Err(async_in_sync(py));
    }
    let request = InventoryRequest {
        authority,
        kind: Kind::new(kind),
        partition,
        fields: fields.into_iter().collect(),
        page_size: NonZeroUsize::new(page_size)
            .ok_or_else(|| PyValueError::new_err("inventory page size must be positive"))?,
        max_rows: NonZeroUsize::new(max_rows)
            .ok_or_else(|| PyValueError::new_err("inventory row budget must be positive"))?,
    };
    let driver = ConnectedDriver::Rest(connection.0.clone());
    let providers = shared(providers);
    let (result, raised) = wait(
        py,
        timeout,
        false,
        || None,
        move |call| {
            let gate = Gate::new(call.clone(), call.clone());
            Ok(capture(|| {
                session(&driver, &providers, &gate)?
                    .rest_inventory(&request)
                    .map_err(|error| Failure::from(Problem::from(error)))
            }))
        },
    )?;
    let result = result.map_err(|failure| {
        let error = raise_record(py, &failure.record().to_string());
        if let Some(raised) = raised {
            error.set_cause(py, Some(raised));
        }
        error
    })?;
    let time = result
        .read_at
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        });
    Ok((
        result.authority,
        result.identity.member,
        result.identity.version,
        result.identity.build,
        time,
        result.observations.into_iter().map(PyObservation).collect(),
    ))
}

type RrdRow = (u64, (Option<f64>, Option<f64>));
type RrdHistory = (
    (String, String, String),
    u64,
    (String, String),
    Option<u64>,
    Vec<RrdRow>,
);

/// Reads one verified RRD window with the native REST reader.
#[pyfunction]
#[pyo3(signature = (driver, dataset, start, end, resolution, providers=None, timeout=None))]
#[expect(
    clippy::too_many_arguments,
    reason = "the arguments describe the selection and native call"
)]
pub(crate) fn rrd_history_rest(
    py: Python<'_>,
    driver: &PyRestDriver,
    dataset: &str,
    start: u64,
    end: u64,
    resolution: u32,
    providers: Option<&PyProviders>,
    timeout: Option<f64>,
) -> PyResult<RrdHistory> {
    let connection = driver.primary_connection();
    if connection.1 || providers.is_some_and(|p| p.1) {
        return Err(async_in_sync(py));
    }
    let dataset = match dataset {
        "cpu" => rrd::Dataset::Cpu,
        "memory" => rrd::Dataset::Memory,
        "throughput" => rrd::Dataset::Throughput,
        "connections" => rrd::Dataset::Connections,
        _ => return Err(PyValueError::new_err("unknown RRD dataset")),
    };
    let query = rrd::Query::new(dataset, start, end, resolution)
        .map_err(|problem| crate::error::raise(py, &problem.into()))?;
    let driver = ConnectedDriver::Rest(connection.0.clone());
    let providers = shared(providers);
    let (result, raised) = wait(
        py,
        timeout,
        false,
        || None,
        move |call| {
            let gate = Gate::new(call.clone(), call.clone());
            Ok(capture(|| {
                sample_rrd_history(&session(&driver, &providers, &gate)?, query)
                    .map_err(|error| Failure::from(Problem::from(error)))
            }))
        },
    )?;
    let result = result.map_err(|failure| {
        let error = raise_record(py, &failure.record().to_string());
        if let Some(raised) = raised {
            error.set_cause(py, Some(raised));
        }
        error
    })?;
    let started = result
        .read_started_at
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        });
    let [first, second] = result.history.columns;
    let rows = result.history.rows.into_iter().map(|row| {
        let [first, second] = row.values;
        (row.unix_seconds, (first, second))
    });
    let device = result.device;
    Ok((
        (device.member, device.version, device.build),
        started,
        (first.into(), second.into()),
        result.history.observed_step_seconds,
        rows.collect(),
    ))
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

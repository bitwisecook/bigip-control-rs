// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The raw layer: one operation of the binding protocol on a driver, without an adaptor.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::time::SystemTime;

use bigip_control::{
    Call, Class, Delivery, Kind, Problem,
    blocking::Providers,
    inventory::{LinkReason, ProjectedSnapshot},
    managed::InventoryRequest,
};
use bigip_control_protocol::{
    ConnectedDriver, Failure,
    adaptor::{
        raw::{Gate, session},
        session::Session,
    },
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::call::{async_in_sync, wait};
use crate::connection::{PyArchiveDriver, PyProviders, PyRestDriver, PyTmshDriver};
use crate::error::raise_record;
use crate::exchange::capture;
use crate::key::PyKey;
use crate::observation::PyObservation;
use crate::view::{PyView, typed};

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
    let request = inventory_request((
        authority,
        kind.into(),
        partition,
        fields,
        page_size,
        max_rows,
    ))?;
    let result = read_inventory(py, driver, providers, timeout, move |session, _| {
        session
            .rest_inventory(&request)
            .map_err(|error| Failure::from(Problem::from(error)))
    })?;
    Ok((
        result.authority,
        result.identity.member,
        result.identity.version,
        result.identity.build,
        inventory_time(result.read_at),
        result.observations.into_iter().map(PyObservation).collect(),
    ))
}

type InventoryProjection = (String, String, String, Vec<String>, usize, usize);

fn inventory_request(
    (authority, kind, partition, fields, page_size, max_rows): InventoryProjection,
) -> PyResult<InventoryRequest> {
    Ok(InventoryRequest {
        authority,
        kind: Kind::new(&kind),
        partition,
        fields: fields.into_iter().collect(),
        page_size: NonZeroUsize::new(page_size)
            .ok_or_else(|| PyValueError::new_err("inventory page size must be positive"))?,
        max_rows: NonZeroUsize::new(max_rows)
            .ok_or_else(|| PyValueError::new_err("inventory row budget must be positive"))?,
    })
}

fn inventory_time(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        })
}

fn read_inventory<R: Send + 'static>(
    py: Python<'_>,
    driver: &PyRestDriver,
    providers: Option<&PyProviders>,
    timeout: Option<f64>,
    read: impl FnOnce(&Session, &Call) -> Result<R, Failure> + Send + 'static,
) -> PyResult<R> {
    let connection = driver.primary_connection();
    if connection.1 || providers.is_some_and(|p| p.1) {
        return Err(async_in_sync(py));
    }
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
                read(&session(&driver, &providers, &gate)?, call)
            }))
        },
    )?;
    result.map_err(|failure| {
        let error = raise_record(py, &failure.record().to_string());
        if let Some(raised) = raised {
            error.set_cause(py, Some(raised));
        }
        error
    })
}

/// The native view and direct relationship lookups of combined REST captures.
#[pyclass(frozen, module = "bigip_control._native", name = "_ProjectedSnapshot")]
pub(crate) struct PyProjectedSnapshot(ProjectedSnapshot);

type PySnapshotLink<'py> = (Option<Bound<'py, PyAny>>, Option<&'static str>);

#[pymethods]
impl PyProjectedSnapshot {
    #[getter]
    fn view(&self) -> PyView {
        PyView(self.0.snapshot().view().clone())
    }

    #[getter]
    fn member(&self) -> &str {
        &self.0.identity().member
    }

    #[getter]
    fn version(&self) -> &str {
        &self.0.identity().version
    }

    #[getter]
    fn build(&self) -> &str {
        &self.0.identity().build
    }

    #[getter]
    fn read_at_ms(&self) -> u64 {
        self.0.snapshot().view().read_at().map_or(0, inventory_time)
    }

    fn link<'py>(
        &self,
        py: Python<'py>,
        key: &PyKey,
        field: &str,
    ) -> PyResult<PySnapshotLink<'py>> {
        match self.0.snapshot().link(&key.0, field) {
            Ok(object) => Ok((Some(typed(py, object)?), None)),
            Err(error) => {
                let reason = match error.reason {
                    LinkReason::NotConfigured => "not-configured",
                    LinkReason::NotFound => "not-found",
                    LinkReason::NotLoaded => "not-loaded",
                };
                Ok((None, Some(reason)))
            }
        }
    }
}

/// Reads and assembles a shared discovery snapshot over the native carrier.
#[pyfunction]
#[pyo3(signature = (driver, projections, providers=None, timeout=None))]
pub(crate) fn inventory_snapshot_rest(
    py: Python<'_>,
    driver: &PyRestDriver,
    projections: Vec<InventoryProjection>,
    providers: Option<&PyProviders>,
    timeout: Option<f64>,
) -> PyResult<PyProjectedSnapshot> {
    if projections.is_empty() {
        return Err(PyValueError::new_err(
            "an inventory snapshot needs a capture",
        ));
    }
    let projections = projections
        .into_iter()
        .map(inventory_request)
        .collect::<PyResult<Vec<_>>>()?;
    read_inventory(py, driver, providers, timeout, move |session, call| {
        let captures = projections
            .iter()
            .map(|request| session.rest_inventory(request))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| Failure::from(Problem::from(error)))?;
        ProjectedSnapshot::new(call, captures)
            .map(PyProjectedSnapshot)
            .map_err(Failure::from)
    })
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

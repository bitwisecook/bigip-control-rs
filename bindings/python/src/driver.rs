// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The raw layer: one operation of the binding protocol on a driver, without an adaptor.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::SystemTime;

use bigip_control::stats::rrd;
use bigip_control::{
    Call, Class, Delivery, Kind, Problem,
    blocking::Providers,
    inventory::{
        Continuation, Inventory, InventoryScope, LinkReason, ProjectedInventorySet,
        ProjectedSnapshot, Query,
    },
    managed::{InventoryRequest, ManagedReads, ProjectedInventory},
    transport::Connection,
};
use bigip_control_protocol::{
    ConnectedDriver, Failure,
    adaptor::{
        raw::{Gate, session},
        session::Session,
    },
    driver::rest::sample_rrd_history,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyTuple;

use crate::call::{async_in_sync, wait};
use crate::connection::{PyArchiveDriver, PyProviders, PyRestDriver, PyTmshDriver};
use crate::error::{raise, raise_record};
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

type InventoryReply = (String, String, String, String, u64, Vec<PyObservation>);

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
) -> PyResult<InventoryReply> {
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
    Ok(inventory_reply(result))
}

fn inventory_reply(result: ProjectedInventory) -> InventoryReply {
    (
        result.authority,
        result.identity.member,
        result.identity.version,
        result.identity.build,
        inventory_time(result.read_at),
        result
            .observations
            .into_iter()
            .map(PyObservation::from)
            .collect(),
    )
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
    wait_inventory(py, timeout, move |call| {
        let gate = Gate::new(call.clone(), call.clone());
        read(&session(&driver, &providers, &gate)?, call)
    })
}

fn wait_inventory<R: Send + 'static>(
    py: Python<'_>,
    timeout: Option<f64>,
    work: impl FnOnce(&Call) -> Result<R, Failure> + Send + 'static,
) -> PyResult<R> {
    let (result, raised) = wait(
        py,
        timeout,
        false,
        || None,
        move |call| Ok(capture(|| work(call))),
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
pub(crate) struct PyProjectedSnapshot(Arc<ProjectedSnapshot>);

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

    #[pyo3(signature = (kind, partition=None, fields=None, timeout=None))]
    fn scan(
        &self,
        py: Python<'_>,
        kind: &str,
        partition: Option<String>,
        fields: Option<Vec<String>>,
        timeout: Option<f64>,
    ) -> PyResult<PyInventoryScan> {
        let captured = Arc::clone(&self.0);
        let query = Query {
            kind: Kind::new(kind),
            partition,
            fields: fields.map(|fields| fields.into_iter().collect()),
        };
        wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                Ok(PyInventoryScan(Arc::new(
                    captured.snapshot().scan(call, query)?.into_owned(),
                )))
            },
        )
    }

    #[pyo3(signature = (query, timeout=None))]
    fn search(
        &self,
        py: Python<'_>,
        query: String,
        timeout: Option<f64>,
    ) -> PyResult<PyInventoryScan> {
        let captured = self.0.clone();
        wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                call.check()?;
                let query = bigip_control_protocol::inventory_search::query(&query)?;
                Ok(PyInventoryScan(Arc::new(
                    captured.snapshot().search(call, query)?.into_owned(),
                )))
            },
        )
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

/// The continuation of one exact scan.
#[pyclass(frozen, module = "bigip_control.driver.rest", name = "InventoryCursor")]
pub(crate) struct PyInventoryCursor(Continuation);

/// Copied observations and an optional continuation.
#[pyclass(frozen, module = "bigip_control.driver.rest", name = "InventoryPage")]
pub(crate) struct PyInventoryPage {
    #[pyo3(get)]
    rows: Py<PyTuple>,
    #[pyo3(get)]
    next: Option<Py<PyInventoryCursor>>,
}

/// An immutable local query. It can outlive its snapshot.
#[pyclass(frozen, module = "bigip_control.driver.rest", name = "InventoryScan")]
pub(crate) struct PyInventoryScan(Arc<Inventory<'static>>);

#[pymethods]
impl PyInventoryScan {
    /// Whether the source proves collection coverage.
    #[getter]
    fn has_coverage(&self) -> bool {
        self.0.is_complete()
    }

    /// Whether both queries see the same pinned revision.
    fn shares_revision(&self, other: &Self) -> bool {
        self.0.revision() == other.0.revision()
    }

    /// Read up to limit observations. An error leaves the cursor usable.
    #[pyo3(signature = (limit, *, after=None, timeout=None))]
    fn page(
        &self,
        py: Python<'_>,
        limit: usize,
        after: Option<&PyInventoryCursor>,
        timeout: Option<f64>,
    ) -> PyResult<PyInventoryPage> {
        let limit = NonZeroUsize::new(limit)
            .ok_or_else(|| PyValueError::new_err("limit must be a positive integer"))?;
        let scan = Arc::clone(&self.0);
        let after = after.map(|cursor| cursor.0.clone());
        let (rows, next) = wait(
            py,
            timeout,
            false,
            || None,
            move |call| {
                let page = scan.page(call, limit, after.as_ref())?;
                let mut rows = Vec::with_capacity(page.rows.len());
                for row in page.rows {
                    call.check()?;
                    rows.push(PyObservation::projected(
                        row.to_observation(),
                        row.classification(),
                    ));
                }
                call.check()?;
                Ok((rows, page.next))
            },
        )?;
        Ok(PyInventoryPage {
            rows: PyTuple::new(py, rows)?.unbind(),
            next: next
                .map(|cursor| Py::new(py, PyInventoryCursor(cursor)))
                .transpose()?,
        })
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
            .map(Arc::new)
            .map(PyProjectedSnapshot)
            .map_err(Failure::from)
    })
}

/// Retains the fixed projections and native REST connection for scoped refresh.
#[pyclass(frozen, module = "bigip_control._native", name = "_InventorySet")]
pub(crate) struct PyInventorySet {
    connection: Connection,
    set: Arc<Mutex<ProjectedInventorySet>>,
}

fn lock_inventory(
    set: &Mutex<ProjectedInventorySet>,
) -> Result<MutexGuard<'_, ProjectedInventorySet>, Problem> {
    set.try_lock().map_err(|error| {
        let (class, code, message) = match error {
            TryLockError::WouldBlock => (
                Class::Exhausted,
                "bigip.inventory.busy",
                "inventory refresh is in progress",
            ),
            TryLockError::Poisoned(_) => (
                Class::Internal,
                "bigip.inventory.lock",
                "inventory set is unavailable",
            ),
        };
        Problem::new(class, code, message)
    })
}

#[pymethods]
impl PyInventorySet {
    #[pyo3(signature = (scopes, timeout=None))]
    fn refresh(
        &self,
        py: Python<'_>,
        scopes: Vec<(String, String)>,
        timeout: Option<f64>,
    ) -> PyResult<()> {
        let mut current = lock_inventory(&self.set).map_err(|error| raise(py, &error.into()))?;
        let mut candidate = current.clone();
        let connection = self.connection.clone();
        let scopes = scopes
            .into_iter()
            .map(|(kind, partition)| InventoryScope {
                kind: Kind::new(&kind),
                partition,
            })
            .collect::<Vec<_>>();
        // A timed-out worker owns only the candidate and cannot publish it later.
        *current = wait_inventory(py, timeout, move |call| {
            let reader = ManagedReads::pinned(connection, candidate.identity().clone());
            candidate.refresh(call, &reader, &scopes)?;
            Ok(candidate)
        })?;
        Ok(())
    }

    #[pyo3(signature = (timeout=None))]
    fn snapshot(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyProjectedSnapshot> {
        let set = Arc::clone(&self.set);
        wait(
            py,
            timeout,
            false,
            || None,
            move |call| Ok(PyProjectedSnapshot(lock_inventory(&set)?.snapshot(call)?)),
        )
    }

    fn projection(
        &self,
        py: Python<'_>,
        kind: &str,
        partition: String,
    ) -> PyResult<InventoryReply> {
        let scope = InventoryScope {
            kind: Kind::new(kind),
            partition,
        };
        let set = lock_inventory(&self.set).map_err(|error| raise(py, &error.into()))?;
        let capture = set.projection(&scope).ok_or_else(|| {
            raise(
                py,
                &Problem::new(
                    Class::NotFound,
                    "bigip.inventory.scope",
                    "inventory scope was not captured",
                )
                .into(),
            )
        })?;
        Ok(inventory_reply(capture.clone()))
    }
}

#[pyfunction]
#[pyo3(signature = (driver, projections, providers=None, timeout=None))]
pub(crate) fn inventory_set_rest(
    py: Python<'_>,
    driver: &PyRestDriver,
    projections: Vec<InventoryProjection>,
    providers: Option<&PyProviders>,
    timeout: Option<f64>,
) -> PyResult<PyInventorySet> {
    if projections.is_empty() {
        return Err(PyValueError::new_err("an inventory set needs a collection"));
    }
    let connection = driver.primary_connection();
    if connection.1 || providers.is_some_and(|p| p.1) {
        return Err(async_in_sync(py));
    }
    let connection = connection.0.clone();
    let providers = shared(providers);
    let requests = projections
        .into_iter()
        .map(inventory_request)
        .collect::<PyResult<Vec<_>>>()?;
    wait_inventory(py, timeout, move |call| {
        providers.configure_connection(&connection);
        let reader = ManagedReads::connect(call, connection.clone())?;
        let set = ProjectedInventorySet::capture(call, &reader, requests)?;
        Ok(PyInventorySet {
            connection,
            set: Arc::new(Mutex::new(set)),
        })
    })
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

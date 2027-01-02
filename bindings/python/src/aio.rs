// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The async form for asyncio: `AsyncAdaptor` and the objects that do I/O.
//!
//! Each call gets the running loop when it starts and makes an asyncio
//! future. A thread of the core does the work without the GIL, with the loop
//! bound, so a driver, a source or a resolver of the program can be a
//! coroutine. The core completes the future with `call_soon_threadsafe`. A
//! cancellation of the future stops the wait and never the run: the thread
//! finishes, records the outcome in the journal, and drops the answer.
//! Views, previews, edit handles and errors are the same as in the sync form.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread;

use bigip_control::Call;
use bigip_control::Error as CoreError;
use bigip_control::blocking;
use bigip_control::logout;
use pyo3::prelude::*;
use pyo3::types::{PyCFunction, PyDict, PyTuple};

use crate::cache::PyCacheStatus;
use crate::connection::{PyProviders, cache_age, drivers_of};
use crate::device::{PyClaim, PyPresentCopy, read_of};
use crate::error::{core, raise};
use crate::key::{KindName, Kinds, PyKey};
use crate::preview::PyPreview;
use crate::report::{baseline, config_sync};
use crate::rrd_archive;
use crate::run::PyRunStatus;
use crate::source::{PyPlace, add_source};
use crate::statistics::PyStatistics;
use crate::transaction::{
    PyPrepared, Shared, draft_methods, prepare, run_of, shared, submit, with_draft,
};
use crate::ucs_download::{self, Request, Staging};
use crate::view::PyView;

/// Cancels the call of a future that the program cancels. Work before an
/// admission stops at its next check; a run continues on its own call.
#[pyclass(frozen, module = "bigip_control._native", name = "_Canceller")]
struct Canceller(Call);

#[pymethods]
impl Canceller {
    fn cancel(&self) {
        self.0.cancel();
    }

    fn __call__(&self, future: &Bound<'_, PyAny>) -> PyResult<()> {
        if future.call_method0("cancelled")?.extract::<bool>()? {
            self.0.cancel();
        }
        Ok(())
    }
}

/// Starts the work on a thread of the core and returns the asyncio future of
/// its answer. The work gets a call that a cancellation of the future
/// cancels. `answer` turns the result into a Python value, with the GIL.
fn spawn<T, W, A>(py: Python<'_>, work: W, answer: A) -> PyResult<Bound<'_, PyAny>>
where
    T: Send + 'static,
    W: FnOnce(&Call) -> Result<T, CoreError> + Send + 'static,
    A: FnOnce(Python<'_>, T) -> PyResult<Py<PyAny>> + Send + 'static,
{
    spawn_on(py, Call::new(), work, answer)
}

fn spawn_on<T, W, A>(py: Python<'_>, call: Call, work: W, answer: A) -> PyResult<Bound<'_, PyAny>>
where
    T: Send + 'static,
    W: FnOnce(&Call) -> Result<T, CoreError> + Send + 'static,
    A: FnOnce(Python<'_>, T) -> PyResult<Py<PyAny>> + Send + 'static,
{
    let event_loop = py.import("asyncio")?.call_method0("get_running_loop")?;
    let future = event_loop.call_method0("create_future")?;
    future.call_method1("add_done_callback", (Canceller(call.clone()),))?;
    let (bound_loop, waiter) = (event_loop.unbind(), future.clone().unbind());
    thread::Builder::new()
        .name("bigip-call".into())
        .spawn(move || {
            // The outer attach keeps the thread state of Python for the whole
            // call, so the loop that `bind` records stays for each callback.
            Python::attach(|py| {
                let calls = match py.import("bigip_control._calls") {
                    Ok(calls) => calls,
                    Err(error) => {
                        error.write_unraisable(py, None);
                        return;
                    }
                };
                let _ = calls.call_method1("bind", (bound_loop.bind(py),));
                let result = py.detach(|| work(&call));
                let _ = calls.call_method1("bind", (py.None(),));
                let (ok, value) = match result
                    .map_err(|error| raise(py, &error))
                    .and_then(|value| answer(py, value))
                {
                    Ok(value) => (true, value),
                    Err(error) => (false, error.into_value(py).into_any()),
                };
                // A closed loop cannot take the answer. The outcome is in the
                // journal, and `adaptor.run(id)` finds it.
                if let Ok(settle) = calls.getattr("settle") {
                    let _ = bound_loop
                        .bind(py)
                        .call_method1("call_soon_threadsafe", (settle, waiter.bind(py), ok, value));
                }
            });
        })
        .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))?;
    Ok(future)
}

/// An awaitable that is already complete, for the protocol of an async
/// context manager.
fn ready(py: Python<'_>, value: Py<PyAny>) -> PyResult<Bound<'_, PyAny>> {
    let future = py
        .import("asyncio")?
        .call_method0("get_running_loop")?
        .call_method0("create_future")?;
    future.call_method1("set_result", (value,))?;
    Ok(future)
}

fn object<T: pyo3::PyClass + Into<pyo3::PyClassInitializer<T>>>(
    py: Python<'_>,
    value: T,
) -> PyResult<Py<PyAny>> {
    Ok(Py::new(py, value)?.into_any())
}

/// The async adaptor. It has the same methods as `Adaptor`, and each method
/// that does I/O returns an awaitable.
#[pyclass(frozen, module = "bigip_control._native", name = "AsyncAdaptor")]
pub(crate) struct AsyncAdaptor(blocking::Adaptor);

#[pymethods]
impl AsyncAdaptor {
    /// Opens an adaptor with one driver per authority. Use `ListDriver` with
    /// `rule="ordered"` to combine drivers. A legacy list or tuple of drivers
    /// uses the same ordered rule. No I/O on a device.
    #[staticmethod]
    #[pyo3(signature = (drivers, providers = None))]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a Python dict arrives by value"
    )]
    fn open(
        py: Python<'_>,
        drivers: BTreeMap<String, Bound<'_, PyAny>>,
        providers: Option<PyProviders>,
    ) -> PyResult<Self> {
        let drivers = drivers
            .iter()
            .map(|(a, d)| drivers_of(d).map(|d| (a.as_str(), d.0)))
            .collect::<PyResult<Vec<_>>>()?;
        let providers = providers.map_or_else(blocking::Providers::in_memory, |p| p.0);
        core(py, blocking::Adaptor::open(drivers, providers)).map(Self)
    }

    /// Registers a source of the customer for the reads of an authority: an
    /// object with `name` and `observe(keys)`, sync or async.
    #[pyo3(signature = (authority, source, place = PyPlace::Any))]
    fn add_source(
        &self,
        authority: &str,
        source: &Bound<'_, PyAny>,
        place: PyPlace,
    ) -> PyResult<()> {
        add_source(&self.0, authority, source, place)
    }

    /// The device of an authority. No I/O.
    fn device(&self, py: Python<'_>, authority: &str) -> PyResult<AsyncDevice> {
        core(py, self.0.device(authority)).map(AsyncDevice)
    }

    /// Finds a run by its ID, from this or another process. It reads only the journal.
    fn run<'py>(&self, py: Python<'py>, id: String) -> PyResult<Bound<'py, PyAny>> {
        let adaptor = self.0.clone();
        spawn(
            py,
            move |_| adaptor.run(&id),
            |py, run| object(py, AsyncRun(run)),
        )
    }

    /// Finds the durable run for a request ID that a transaction had before. It
    /// reads only the journal. Use it when a cancelled wait left no handle.
    fn run_for_request<'py>(
        &self,
        py: Python<'py>,
        request_id: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        let adaptor = self.0.clone();
        spawn(
            py,
            move |_| adaptor.run_for_request(&request_id),
            |py, run| object(py, AsyncRun(run)),
        )
    }

    /// Finds the runs that have no outcome and continues them. This can change the
    /// device: a run that was admitted and not sent goes on. Await it after a restart.
    /// It can take a minute or more while a device still works on a commit. A
    /// cancellation ends this pass at its next step, and a later call goes on.
    fn recover<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let adaptor = self.0.clone();
        spawn(
            py,
            // The runs continue after a cancellation of the wait.
            move |_| adaptor.recover(&Call::new()),
            |py, runs| {
                let runs = runs
                    .into_iter()
                    .map(|status| Py::new(py, PyRunStatus(status)))
                    .collect::<PyResult<Vec<_>>>()?;
                Ok(runs.into_pyobject(py)?.into_any().unbind())
            },
        )
    }

    fn __aenter__(slf: Py<Self>, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        ready(py, slf.into_any())
    }

    /// Gives back the tokens of the logins.
    fn __aexit__<'py>(
        &self,
        py: Python<'py>,
        _kind: Option<&Bound<'py, PyAny>>,
        _value: Option<&Bound<'py, PyAny>>,
        _trace: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let adaptor = self.0.clone();
        spawn(
            py,
            move |_| {
                adaptor.close();
                logout::wait();
                Ok(false)
            },
            |py, answer| Ok(answer.into_pyobject(py)?.to_owned().into_any().unbind()),
        )
    }
}

/// A native estate for asynchronous lookups across the adaptor's authorities.
#[pyclass(frozen, module = "bigip_control._native", name = "AsyncEstate")]
pub(crate) struct AsyncEstate(blocking::Estate);

#[pymethods]
impl AsyncEstate {
    #[new]
    fn new(adaptor: &AsyncAdaptor) -> Self {
        Self(blocking::Estate::new(adaptor.0.clone(), Vec::new()))
    }

    /// Looks up an object or workload. The resolver may be a sync function or a coroutine.
    fn workload_associations<'py>(
        &self,
        py: Python<'py>,
        lookup: &Bound<'py, PyAny>,
        resolver: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let lookup = crate::association::lookup(lookup)?;
        let estate = self.0.clone();
        spawn(
            py,
            move |call| Ok(crate::association::resolve(&estate, call, lookup, resolver)),
            crate::association::result,
        )
    }
}

/// The device of an authority in the async form.
///
/// A method that reads the device starts at the call and returns an awaitable. The
/// event loop is free while the read runs on a thread of the library. Limit the wait
/// with `asyncio.timeout()`. A cancellation raises `asyncio.CancelledError` at once,
/// and the read stops at its next step. A read makes no run, so you can call it
/// again. The methods that make a draft do no I/O and are not awaited.
#[pyclass(frozen, module = "bigip_control._native", name = "AsyncDevice")]
pub(crate) struct AsyncDevice(blocking::Device);

#[pymethods]
impl AsyncDevice {
    #[getter]
    fn authority(&self) -> String {
        self.0.authority().into()
    }

    /// The key of an object of a kind that the program does not know.
    #[expect(clippy::needless_pass_by_value, reason = "PyO3 extracts an owned kind")]
    fn key(&self, py: Python<'_>, kind: KindName, path: &str) -> PyResult<PyKey> {
        core(py, self.0.key(&kind.0, path)).map(PyKey)
    }

    /// The version and the build of the device.
    fn identity<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        use crate::device::PyDeviceIdentity;
        let device = self.0.clone();
        spawn(
            py,
            move |call| device.identity(call),
            |py, identity| object(py, PyDeviceIdentity(identity)),
        )
    }

    /// Exports verified original RRD bytes. The provider may use asyncio callbacks.
    fn rrd_archive<'py>(
        &self,
        py: Python<'py>,
        expected: &Bound<'_, PyAny>,
        request: &Bound<'_, PyAny>,
        provider: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let (expected, request) = rrd_archive::arguments(expected, request)?;
        let device = self.0.clone();
        let provider = rrd_archive::PythonProvider(provider);
        spawn(
            py,
            move |call| device.rrd_archive_with(call, &expected, request, &provider),
            |py, archive| rrd_archive::result(py, &archive),
        )
    }

    /// Streams an acknowledged encrypted UCS into caller-owned private staging.
    /// Cancelling the await joins the transfer before returning to the caller.
    #[pyo3(signature = (request, staging, *, max_bytes, timeout = None))]
    fn download_encrypted_ucs<'py>(
        &self,
        py: Python<'py>,
        request: &Request,
        staging: &Bound<'_, PyAny>,
        max_bytes: u64,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let device = self.0.clone();
        let request = request.clone();
        let staging = staging.clone().unbind();
        let start = PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| {
                let py = args.py();
                let call = ucs_download::transfer_call(timeout)?;
                let cancel = Py::new(py, Canceller(call.clone()))?;
                let output = Staging::new(staging.bind(py))?;
                let request = request.clone();
                let device = device.clone();
                let future = if device.place() == blocking::Place::Caller {
                    let result = output.download(&device, &call, &request, max_bytes)?;
                    ready(py, object(py, result)?)?
                } else {
                    spawn_on(
                        py,
                        call,
                        move |call| Ok(output.download(&device, call, &request, max_bytes)),
                        |py, result| object(py, result?),
                    )?
                };
                Ok::<_, PyErr>((future.unbind(), cancel))
            },
        )?;
        py.import("bigip_control._calls")?
            .call_method1("_complete_staging", (start,))
    }

    /// What the account of the first connection can see, or `None`.
    fn access<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        use crate::device::PyAccess;
        let device = self.0.clone();
        spawn(
            py,
            move |call| device.access(call),
            |py, access| match access {
                Some(access) => object(py, PyAccess(access)),
                None => Ok(py.None()),
            },
        )
    }

    /// Loads objects into an immutable view, as `Device.load` does.
    #[pyo3(signature = (kind = None, name = None, *, keys = None, follow = Vec::new(), whole = false, partial = false))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn load<'py>(
        &self,
        py: Python<'py>,
        kind: Option<Kinds>,
        name: Option<&str>,
        keys: Option<Vec<PyKey>>,
        follow: Vec<String>,
        whole: bool,
        partial: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.load_kept(py, kind, name, 0.0, keys, follow, whole, partial)
    }

    /// Awaits a view allowing kept answers less than `max_age` seconds old.
    /// The cache's own age limit still applies. Zero always reads the source.
    #[pyo3(signature = (kind = None, name = None, *, max_age, keys = None, follow = Vec::new(), whole = false, partial = false))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn load_kept<'py>(
        &self,
        py: Python<'py>,
        kind: Option<Kinds>,
        name: Option<&str>,
        max_age: f64,
        keys: Option<Vec<PyKey>>,
        follow: Vec<String>,
        whole: bool,
        partial: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        let max_age = cache_age(max_age)?;
        let read = read_of(py, &self.0, kind, name, keys, follow, whole, partial)?;
        let device = self.0.clone();
        spawn(
            py,
            move |call| device.load_kept(call, read, max_age),
            |py, view| object(py, PyView(view)),
        )
    }

    /// The key of each object of a kind, as `Device.names` does.
    fn names<'py>(&self, py: Python<'py>, kind: KindName) -> PyResult<Bound<'py, PyAny>> {
        self.names_kept(py, kind, 0.0)
    }

    /// The key of each object of a kind, as `Device.names_kept` does.
    #[pyo3(signature = (kind, *, max_age))]
    fn names_kept<'py>(
        &self,
        py: Python<'py>,
        kind: KindName,
        max_age: f64,
    ) -> PyResult<Bound<'py, PyAny>> {
        let max_age = cache_age(max_age)?;
        let device = self.0.clone();
        spawn(
            py,
            move |call| device.names_kept(call, &kind.0, max_age),
            |py, keys| {
                let keys = keys.into_iter().map(PyKey).collect::<Vec<_>>();
                Ok(keys.into_pyobject(py)?.unbind())
            },
        )
    }

    /// The copy that traffic uses, as `Device.present_copy` does.
    fn present_copy<'py>(&self, py: Python<'py>, original: PyKey) -> PyResult<Bound<'py, PyAny>> {
        let device = self.0.clone();
        spawn(
            py,
            move |call| device.present_copy(call, &original.0),
            |py, copy| Ok(copy.map(PyPresentCopy).into_pyobject(py)?.unbind()),
        )
    }

    /// As `Device.caches`. It does no I/O to the device, so it is not a
    /// coroutine.
    fn caches(&self, py: Python<'_>) -> PyResult<Vec<PyCacheStatus>> {
        let caches = core(py, self.0.caches())?;
        Ok(caches.into_iter().map(PyCacheStatus::from).collect())
    }

    /// As `Device.clear_caches`. It does no I/O, so it is not a coroutine.
    fn clear_caches(&self, py: Python<'_>) -> PyResult<()> {
        core(py, self.0.clear_caches())
    }

    /// Reads one statistics kind against the supplied view.
    fn statistics<'py>(
        &self,
        py: Python<'py>,
        view: &PyView,
        kind: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        let (device, view) = (self.0.clone(), view.0.clone());
        if device.place() == blocking::Place::Caller {
            let facet = core(py, device.statistics(&Call::new(), &view, &kind))?;
            return ready(py, object(py, PyStatistics(facet))?);
        }
        spawn(
            py,
            move |call| device.statistics(call, &view, &kind),
            |py, facet| object(py, PyStatistics(facet)),
        )
    }

    /// A transaction: a draft bound to this device and its journal. No I/O.
    /// `owner` is as in `Device.transaction`.
    #[pyo3(signature = (request_id = None, *, owner = None, audit = "on-recovery"))]
    fn transaction(
        &self,
        request_id: Option<&str>,
        owner: Option<&str>,
        audit: &str,
    ) -> PyResult<AsyncTransaction> {
        let mut tx = self.0.transaction(request_id);
        if let Some(owner) = owner {
            tx.set_owner(owner);
        }
        tx.set_audit(crate::transaction::audit_policy(audit)?);
        Ok(AsyncTransaction(shared(tx)))
    }

    /// Probes the configured management account using a bootstrap credential token.
    fn first_contact<'py>(
        &self,
        py: Python<'py>,
        current: &Bound<'_, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let token = crate::secret::token_of(current)?;
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let state = core(py, device.first_contact(&Call::new(), &token))?;
            return ready(py, state.parts().into_pyobject(py)?.into_any().unbind());
        }
        spawn(
            py,
            move |call| device.first_contact(call, &token),
            |py, state| Ok(state.parts().into_pyobject(py)?.into_any().unbind()),
        )
    }

    /// Reads the local MCP phase and readiness flags.
    fn baseline_readiness<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        use crate::device::PyBaselineReadiness;
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.baseline_readiness(&Call::new()))?;
            return ready(py, object(py, PyBaselineReadiness(report))?);
        }
        spawn(
            py,
            move |call| device.baseline_readiness(call),
            |py, report| object(py, PyBaselineReadiness(report)),
        )
    }

    /// Reads a scoped, fresh persistence count over protected tmsh.
    fn persistence_count<'py>(
        &self,
        py: Python<'py>,
        query: &crate::persistence::PyPersistenceQuery,
    ) -> PyResult<Bound<'py, PyAny>> {
        use crate::persistence::PyPersistenceCount;
        let device = self.0.clone();
        let query = query.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.persistence_count(&Call::new(), &query))?;
            return ready(py, object(py, PyPersistenceCount(report))?);
        }
        spawn(
            py,
            move |call| device.persistence_count(call, &query),
            |py, report| object(py, PyPersistenceCount(report)),
        )
    }

    /// Reads the running licence report through a protected carrier.
    fn license_status<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        use crate::device::PyLicenseStatus;
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.license_status(&Call::new()))?;
            return ready(py, object(py, PyLicenseStatus(report))?);
        }
        spawn(
            py,
            move |call| device.license_status(call),
            |py, report| object(py, PyLicenseStatus(report)),
        )
    }

    /// Reads this endpoint's view of a `ConfigSync` group.
    fn config_sync_group<'py>(
        &self,
        py: Python<'py>,
        group: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.config_sync_group(&Call::new(), &group))?;
            return ready(py, config_sync(py, "ConfigSyncGroup", &report)?.unbind());
        }
        spawn(
            py,
            move |call| device.config_sync_group(call, &group),
            |py, report| Ok(config_sync(py, "ConfigSyncGroup", &report)?.unbind()),
        )
    }

    /// Reads the management DNS or NTP lists through tmsh.
    fn network_settings<'py>(&self, py: Python<'py>, service: &str) -> PyResult<Bound<'py, PyAny>> {
        let service = crate::device::network_service(service)?;
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.network_settings(&Call::new(), service))?;
            return ready(py, baseline(py, "_network_settings", &report)?.unbind());
        }
        spawn(
            py,
            move |call| device.network_settings(call, service),
            |py, report| Ok(baseline(py, "_network_settings", &report)?.unbind()),
        )
    }

    /// Drafts replacements of the supplied management DNS or NTP lists. No I/O.
    #[pyo3(signature = (settings, request_id = None))]
    fn network_baseline(
        &self,
        py: Python<'_>,
        settings: &Bound<'_, PyAny>,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::network_baseline(py, &self.0, settings, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Reads the staged image and boot volume inventory through tmsh.
    fn software_inventory<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.software_inventory(&Call::new()))?;
            return ready(py, baseline(py, "_software_inventory", &report)?.unbind());
        }
        spawn(
            py,
            move |call| device.software_inventory(call),
            |py, report| Ok(baseline(py, "_software_inventory", &report)?.unbind()),
        )
    }

    /// Drafts installation of a staged ISO on an inactive volume. No I/O.
    #[pyo3(signature = (image, sha256, volume, request_id = None))]
    fn software_install(
        &self,
        py: Python<'_>,
        image: &str,
        sha256: &str,
        volume: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        core(
            py,
            self.0.software_install(image, sha256, volume, request_id),
        )
        .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans a device baseline provisioning change. No I/O.
    #[pyo3(signature = (module, level, request_id = None))]
    fn provisioning(
        &self,
        py: Python<'_>,
        module: &str,
        level: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::provisioning(py, &self.0, module, level, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Drafts an expired management password replacement. No I/O.
    #[pyo3(signature = (current, replacement, request_id = None))]
    fn first_contact_password(
        &self,
        py: Python<'_>,
        current: &Bound<'_, PyAny>,
        replacement: &Bound<'_, PyAny>,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::first_contact_password(py, &self.0, current, replacement, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Reads the extension and its schema range.
    fn onboarding_extension<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.onboarding_extension(&Call::new()))?;
            return ready(py, crate::onboarding::extension(py, report)?);
        }
        spawn(
            py,
            move |call| device.onboarding_extension(call),
            crate::onboarding::extension,
        )
    }

    /// Reads the scope of a deployment. It changes nothing.
    fn onboarding_preview<'py>(
        &self,
        py: Python<'py>,
        document: &Bound<'_, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let document = crate::onboarding::document(py, document)?;
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.onboarding_preview(&Call::new(), &document))?;
            return ready(py, crate::onboarding::preview(py, report)?);
        }
        spawn(
            py,
            move |call| device.onboarding_preview(call, &document),
            crate::onboarding::preview,
        )
    }

    /// Compares the native fields that a document sets with the device.
    fn onboarding_changes<'py>(
        &self,
        py: Python<'py>,
        document: &Bound<'_, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let document = crate::onboarding::document(py, document)?;
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.onboarding_changes(&Call::new(), &document))?;
            return ready(py, crate::onboarding::changes(py, report)?);
        }
        spawn(
            py,
            move |call| device.onboarding_changes(call, &document),
            crate::onboarding::changes,
        )
    }

    /// Reads one task. It starts no task.
    fn onboarding_task<'py>(&self, py: Python<'py>, id: &str) -> PyResult<Bound<'py, PyAny>> {
        let id = crate::onboarding::task_id(py, id)?;
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.onboarding_task(&Call::new(), &id))?;
            return ready(py, crate::onboarding::task(py, report)?);
        }
        spawn(
            py,
            move |call| device.onboarding_task(call, &id),
            crate::onboarding::task,
        )
    }

    /// Plans Declarative Onboarding from reviewed JSON and a versioned token. No I/O.
    #[pyo3(signature = (reviewed, document, request_id = None))]
    fn onboarding(
        &self,
        py: Python<'_>,
        reviewed: &Bound<'_, PyAny>,
        document: &Bound<'_, PyAny>,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::onboarding(py, &self.0, reviewed, document, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans a device-scoped install or uninstall of one exact extension RPM.
    #[pyo3(signature = (action, package, request_id = None, *, sha256 = None))]
    fn extension_package(
        &self,
        py: Python<'_>,
        action: &str,
        package: &str,
        request_id: Option<&str>,
        sha256: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::extension_package(py, &self.0, action, package, request_id, sha256)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans replacement of one exact installed extension RPM. No I/O.
    #[pyo3(signature = (previous, replacement, request_id = None, *, sha256 = None))]
    fn extension_upgrade(
        &self,
        py: Python<'_>,
        previous: &str,
        replacement: &str,
        request_id: Option<&str>,
        sha256: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::extension_upgrade(py, &self.0, previous, replacement, request_id, sha256)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Drafts an unbound iApps LX block from a reviewed template and protected inputs.
    #[pyo3(signature = (name, *, template, inputs, owner, request_id = None))]
    fn iapps_lx_creation(
        &self,
        py: Python<'_>,
        name: &str,
        template: (&str, u64),
        inputs: &Bound<'_, PyAny>,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::iapps_lx_creation(py, &self.0, name, template, inputs, owner, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Drafts replacement of an existing iApps LX block's protected inputs.
    #[pyo3(signature = (block_id, *, inputs, owner, request_id = None))]
    fn iapps_lx_input_update(
        &self,
        py: Python<'_>,
        block_id: &str,
        inputs: &Bound<'_, PyAny>,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::iapps_lx_input_update(py, &self.0, block_id, inputs, owner, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans activation, deactivation or deletion of one iApps LX workload block.
    #[pyo3(signature = (block_id, *, action, owner, request_id = None))]
    fn iapps_lx_lifecycle(
        &self,
        py: Python<'_>,
        block_id: &str,
        action: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::iapps_lx_lifecycle(py, &self.0, block_id, action, owner, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans creation of a classic iApp. The template tuple contains its path and generation.
    #[pyo3(signature = (name, *, template, parameters, owner, request_id = None))]
    fn iapp_creation(
        &self,
        py: Python<'_>,
        name: &str,
        template: (&str, u64),
        parameters: &Bound<'_, PyAny>,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::iapp_deployment(
            py,
            &self.0,
            name,
            (template, parameters),
            owner,
            request_id,
            false,
        )
        .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans reconfiguration of an existing classic iApp using its reviewed template.
    #[pyo3(signature = (name, *, template, parameters, owner, request_id = None))]
    fn iapp_reconfiguration(
        &self,
        py: Python<'_>,
        name: &str,
        template: (&str, u64),
        parameters: &Bound<'_, PyAny>,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::iapp_deployment(
            py,
            &self.0,
            name,
            (template, parameters),
            owner,
            request_id,
            true,
        )
        .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Drafts irreversible retirement of one classic iApp service.
    #[pyo3(signature = (name, *, owner, request_id = None))]
    fn iapp_retirement(
        &self,
        py: Python<'_>,
        name: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::iapp_retirement(py, &self.0, name, owner, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans the deployment of one tenant of an AS3 declaration. No I/O.
    #[pyo3(signature = (document, tenant, *, owner, request_id = None))]
    fn as3_workload(
        &self,
        py: Python<'_>,
        document: &Bound<'_, PyAny>,
        tenant: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::as3::workload(py, &self.0, document, tenant, owner, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans the removal of an AS3 tenant with its partition. No I/O.
    #[pyo3(signature = (tenant, *, owner, request_id = None))]
    fn as3_retirement(
        &self,
        py: Python<'_>,
        tenant: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        core(py, self.0.as3_retirement(tenant, owner, request_id))
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Renders a template of FAST on the device. FAST makes no application.
    fn fast_render<'py>(
        &self,
        py: Python<'py>,
        request: &Bound<'_, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let request = crate::as3::request(py, request)?;
        let device = self.0.clone();
        spawn(
            py,
            move |call| device.fast_render(call, &request),
            |py, rendered| object(py, crate::as3::FastApplication(rendered)),
        )
    }

    /// Plans the deployment of an application that FAST rendered. No I/O.
    #[pyo3(signature = (application, *, owner, request_id = None))]
    fn fast_workload(
        &self,
        py: Python<'_>,
        application: &crate::as3::FastApplication,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        core(py, self.0.fast_workload(&application.0, owner, request_id))
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans the removal of one application of FAST. No I/O.
    #[pyo3(signature = (tenant, application, *, owner, request_id = None))]
    fn fast_retirement(
        &self,
        py: Python<'_>,
        tenant: &str,
        application: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        core(
            py,
            self.0
                .fast_retirement(tenant, application, owner, request_id),
        )
        .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Drafts checked retirement of one Declarative API application. No I/O.
    #[pyo3(signature = (path, *, owner, request_id = None))]
    fn declared_retirement(
        &self,
        py: Python<'_>,
        path: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::declared_retirement(py, &self.0, path, owner, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans a Declarative API workload from JSON. No I/O.
    #[pyo3(signature = (document, *, owner, request_id = None))]
    fn declared_workload(
        &self,
        py: Python<'_>,
        document: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::declared_workload(py, &self.0, document, owner, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Plans a native workload document with explicit role placement. No I/O.
    #[pyo3(signature = (document, *, placement = None, request_id = None))]
    fn workload(
        &self,
        py: Python<'_>,
        document: &str,
        placement: Option<bigip_control::application::native::Placement>,
        request_id: Option<&str>,
    ) -> PyResult<AsyncTransaction> {
        crate::device::workload(py, &self.0, document, placement, request_id)
            .map(|tx| AsyncTransaction(shared(tx)))
    }

    /// Reads the state of each object of a native workload, as
    /// `Device.workload_status` does.
    #[pyo3(signature = (document, *, placement = None))]
    fn workload_status<'py>(
        &self,
        py: Python<'py>,
        document: &str,
        placement: Option<bigip_control::application::native::Placement>,
    ) -> PyResult<Bound<'py, PyAny>> {
        use crate::device::{compiled, status_list};
        let workload = compiled(py, &self.0, document, placement)?;
        let device = self.0.clone();
        if device.place() == blocking::Place::Caller {
            let report = core(py, device.workload_status(&Call::new(), &workload))?;
            return ready(py, status_list(py, report)?);
        }
        spawn(
            py,
            move |call| device.workload_status(call, &workload),
            status_list,
        )
    }

    /// Records ownership claims of existing objects, as `Device.adopt` does.
    #[pyo3(signature = (keys, *, owner, managed = Vec::new(), actor, approval, expected = None))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn adopt<'py>(
        &self,
        py: Python<'py>,
        keys: Vec<PyKey>,
        owner: String,
        managed: Vec<String>,
        actor: String,
        approval: String,
        expected: Option<PyRef<'_, PyView>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let keys: Vec<bigip_control::ObjectRef> = keys.into_iter().map(|k| k.0).collect();
        let adoption = bigip_control::Adoption {
            owner,
            managed,
            actor,
            approval,
        };
        let expected = expected.map(|view| view.0.clone());
        let device = self.0.clone();
        spawn(
            py,
            move |call| device.adopt(call, &keys, &adoption, expected.as_ref()),
            |py, claims| {
                let claims: Vec<PyClaim> = claims.into_iter().map(PyClaim).collect();
                Ok(claims.into_pyobject(py)?.into_any().unbind())
            },
        )
    }

    /// The ownership claim of each key, or `None`. Reads the journal only.
    fn claims(&self, py: Python<'_>, keys: Vec<PyKey>) -> PyResult<Vec<Option<PyClaim>>> {
        let keys: Vec<bigip_control::ObjectRef> = keys.into_iter().map(|k| k.0).collect();
        core(py, self.0.claims(&keys))
            .map(|claims| claims.into_iter().map(|c| c.map(PyClaim)).collect())
    }

    /// Ends the management of objects by their owner, as
    /// `Device.relinquish` does. Reads and writes the journal only.
    #[pyo3(signature = (keys, *, owner, actor, approval))]
    fn relinquish(
        &self,
        py: Python<'_>,
        keys: Vec<PyKey>,
        owner: String,
        actor: String,
        approval: String,
    ) -> PyResult<Vec<PyClaim>> {
        let keys: Vec<bigip_control::ObjectRef> = keys.into_iter().map(|k| k.0).collect();
        let adoption = bigip_control::Adoption {
            owner,
            managed: vec![],
            actor,
            approval,
        };
        core(py, self.0.relinquish(&keys, &adoption))
            .map(|claims| claims.into_iter().map(PyClaim).collect())
    }

    /// A transaction from the stored form of a preview. No I/O: qualify reads
    /// again.
    fn restore(&self, py: Python<'_>, stored: &Bound<'_, PyAny>) -> PyResult<AsyncTransaction> {
        let text: String = py
            .import("json")?
            .call_method1("dumps", (stored,))?
            .extract()?;
        let stored: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
        core(py, self.0.restore(&stored)).map(|tx| AsyncTransaction(shared(tx)))
    }
}

/// A transaction in the async form. The edits are the same as in `Transaction`, and
/// each method that does I/O returns an awaitable. Await one such method at a time: a
/// second one raises `ConflictError` with the code `bigip.transaction.busy`.
///
/// Before admission, a cancellation ends the request and no change is sent. After
/// admission, it ends only the wait, and the durable run goes on.
#[pyclass(frozen, module = "bigip_control._native", name = "AsyncTransaction")]
pub(crate) struct AsyncTransaction(Shared);

impl AsyncTransaction {
    fn io<'py, T, W, A>(&self, py: Python<'py>, work: W, answer: A) -> PyResult<Bound<'py, PyAny>>
    where
        T: Send + 'static,
        W: FnOnce(&Shared, &Call) -> Result<T, CoreError> + Send + 'static,
        A: FnOnce(Python<'_>, T) -> PyResult<Py<PyAny>> + Send + 'static,
    {
        let tx = Arc::clone(&self.0);
        spawn(py, move |call| work(&tx, call), answer)
    }
}

draft_methods!(AsyncTransaction {
    /// The run, from admission.
    #[getter]
    fn run(&self) -> Option<AsyncRun> {
        run_of(&self.0).map(AsyncRun)
    }

    /// Reads the baseline of each object that the edits name. It changes nothing
    /// on the device. A cancellation leaves the draft, so you can await `load`
    /// again.
    fn load<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            |tx, call| with_draft(tx, call, blocking::Transaction::load),
            |py, ()| Ok(py.None()),
        )
    }

    /// Compares each AS3 tenant with the device, and reads the baselines. This is
    /// not only a read: AS3 makes and removes objects of its own and keeps a record
    /// of the comparison. Await it only with permission to change the device. A
    /// cancellation does not undo what AS3 already did.
    fn compare<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            |tx, call| with_draft(tx, call, blocking::Transaction::compare),
            |py, ()| Ok(py.None()),
        )
    }

    /// Reads the footprint again and checks it. It changes nothing on the device
    /// and admits no run. A baseline that changed raises `StaleError`.
    fn qualify<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            |tx, call| with_draft(tx, call, blocking::Transaction::qualify),
            |py, preview| object(py, PyPreview(preview)),
        )
    }

    /// Qualifies, records the run in the journal with the request ID, and returns
    /// its handle. It sends no change: `await run.outcome()` starts the run or
    /// continues it. After a cancellation, look at `tx.run` or call
    /// `adaptor.run_for_request(tx.request_id)`. A second `submit` with the same
    /// request ID and preview gives the same run.
    fn submit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(py, submit, |py, run| object(py, AsyncRun(run)))
    }

    /// Submits, then waits for the outcome. A cancellation before the
    /// admission ends the request. After it, the cancellation stops only the
    /// wait: the run continues on its own call, and `tx.run` has its handle.
    /// Await `tx.run.outcome()` to wait for the same run again. A lost reply that
    /// the run cannot resolve raises `InDoubtError` with the run.
    fn commit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            |tx, call| submit(tx, call)?.outcome(&Call::new()),
            |py, outcome| object(py, AsyncOutcome::new(outcome)),
        )
    }

    /// Locks, runs each step before the switch, and stops before it. This changes
    /// the device, such as the staged copies, but not what traffic uses. End it with
    /// `commit` or `stop` of the handle.
    ///
    /// A cancellation asks the preparation to end at its next step, and you get no
    /// handle. Find the run with `adaptor.run_for_request(tx.request_id)`, read its
    /// status, and call its `stop` if the state is `prepared`.
    fn prepare<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            prepare,
            |py, prepared| object(py, AsyncPrepared(PyPrepared::new(prepared))),
        )
    }

    fn __aenter__(slf: Py<Self>, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        ready(py, slf.into_any())
    }

    #[expect(clippy::unused_self, reason = "the protocol of a context manager")]
    fn __aexit__<'py>(
        &self,
        py: Python<'py>,
        _kind: Option<&Bound<'py, PyAny>>,
        _value: Option<&Bound<'py, PyAny>>,
        _trace: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        ready(py, false.into_pyobject(py)?.to_owned().into_any().unbind())
    }
});

/// A durable run in the async form.
#[pyclass(frozen, module = "bigip_control._native", name = "AsyncRun")]
pub(crate) struct AsyncRun(blocking::Run);

#[pymethods]
impl AsyncRun {
    #[getter]
    fn id(&self) -> String {
        self.0.id().into()
    }

    /// The status. It reads only the journal, so it answers while the device does not.
    /// The status is the record of this moment, and a run that goes on can change it.
    fn status<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let run = self.0.clone();
        spawn(
            py,
            move |_| run.status(),
            |py, status| object(py, PyRunStatus(status)),
        )
    }

    /// Returns the recorded outcome, or continues the run until it has one. This can
    /// send the change for the first time, or read the device to find what an earlier
    /// attempt did. It never sends again a change that the device possibly has.
    ///
    /// A cancellation ends only the wait: the run goes on, and you can await `outcome`
    /// again. A run without a known result raises `InDoubtError`. A later call can
    /// settle it.
    fn outcome<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let run = self.0.clone();
        spawn(
            py,
            // A cancellation stops the wait, never the run.
            move |_| run.outcome(&Call::new()),
            |py, outcome| object(py, AsyncOutcome::new(outcome)),
        )
    }

    /// The temporary files that an AS3 deployment made. It reads only the journal.
    fn temporary_files<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let run = self.0.clone();
        spawn(
            py,
            move |_| run.temporary_files(),
            |py, files| {
                let files = crate::as3::temporary_files(files);
                Ok(files.into_pyobject(py)?.unbind())
            },
        )
    }

    /// Stops the run if nothing of it possibly reached traffic, and returns the
    /// status. A prepared run removes what it staged and gives up its locks, which
    /// changes the device. If the device possibly has the change, this stops nothing:
    /// read the state, and await `outcome`. A cancellation of the wait does not take the
    /// request back.
    fn stop<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let run = self.0.clone();
        spawn(
            py,
            move |_| run.stop(),
            |py, status| object(py, PyRunStatus(status)),
        )
    }
}

/// A prepared transaction in the async form.
#[pyclass(frozen, module = "bigip_control._native", name = "AsyncPrepared")]
pub(crate) struct AsyncPrepared(PyPrepared);

#[pymethods]
impl AsyncPrepared {
    /// The run.
    #[getter]
    fn run(&self) -> AsyncRun {
        AsyncRun(self.0.run.clone())
    }

    /// The qualified preview that the run prepared.
    #[getter]
    fn preview(&self) -> PyPreview {
        PyPreview(self.0.preview.clone())
    }

    /// Sends the switch, then waits for the outcome. It uses up the handle. A
    /// cancellation ends only the wait: await `prepared.run.outcome()` to wait for the
    /// same run again.
    fn commit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let prepared = core(py, self.0.take())?;
        spawn(
            py,
            move |_| prepared.commit(&Call::new()),
            |py, outcome| object(py, AsyncOutcome::new(outcome)),
        )
    }

    /// Aborts before the switch, removes what was staged and gives up the locks. It
    /// uses up the handle. Traffic sees no change. A cancellation of the wait does not
    /// take the request back.
    fn stop<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let prepared = core(py, self.0.take())?;
        spawn(
            py,
            move |_| prepared.stop(),
            |py, status| object(py, PyRunStatus(status)),
        )
    }
}

/// The outcome of a run in the async form.
#[pyclass(frozen, module = "bigip_control._native", name = "AsyncOutcome")]
pub(crate) struct AsyncOutcome(std::sync::Mutex<blocking::CommitOutcome>);

impl AsyncOutcome {
    fn new(outcome: blocking::CommitOutcome) -> Self {
        Self(std::sync::Mutex::new(outcome))
    }

    fn get(&self) -> std::sync::MutexGuard<'_, blocking::CommitOutcome> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[pymethods]
impl AsyncOutcome {
    #[getter]
    fn committed(&self) -> bool {
        self.get().is_committed()
    }

    #[getter]
    fn attempt(&self) -> Option<String> {
        self.get().attempt().map(str::to_owned)
    }

    /// The audit of the commit, as `CommitOutcome.audit`.
    #[getter]
    fn audit<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.get()
            .audit()
            .map(|a| crate::preview::audit(py, a))
            .transpose()
    }

    #[getter]
    fn run(&self) -> AsyncRun {
        AsyncRun(self.get().run().clone())
    }

    /// Accepts the steps of the revert that have no inverse.
    fn accept_irreversible(&self) {
        self.get().accept_irreversible();
    }

    /// Refuses every step of the revert that has no inverse, also after an
    /// accept.
    fn forbid_irreversible(&self) {
        self.get().forbid_irreversible();
    }

    /// Accepts a revert that runs as ordered groups.
    fn accept_ordered(&self) {
        self.get().accept_ordered();
    }

    /// Commits a new transaction that restores the values from before the run, and
    /// waits for its outcome. It has its own request ID and run. After a cancellation,
    /// the revert can still go on, so read the device or call `adaptor.recover()` before
    /// you change the same objects.
    fn revert<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let outcome = self.get().clone();
        spawn(
            py,
            move |_| outcome.revert(&Call::new()),
            |py, outcome| object(py, Self::new(outcome)),
        )
    }
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<AsyncAdaptor>()?;
    module.add_class::<AsyncEstate>()?;
    module.add_class::<AsyncDevice>()?;
    module.add_class::<AsyncTransaction>()?;
    module.add_class::<AsyncRun>()?;
    module.add_class::<AsyncPrepared>()?;
    module.add_class::<AsyncOutcome>()?;
    module.add_class::<Canceller>()?;
    Ok(())
}

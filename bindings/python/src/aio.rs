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
use pyo3::prelude::*;

use crate::connection::{PyProviders, drivers_of};
use crate::device::{PyClaim, read_of};
use crate::error::{core, raise};
use crate::key::PyKey;
use crate::preview::PyPreview;
use crate::run::PyRunStatus;
use crate::source::{PyPlace, add_source};
use crate::transaction::{PyPrepared, Shared, draft_methods, run_of, shared, submit, with_draft};
use crate::view::PyView;

/// Cancels the call of a future that the program cancels. Work before an
/// admission stops at its next check; a run continues on its own call.
#[pyclass(frozen, module = "bigip_control._native", name = "_Canceller")]
struct Canceller(Call);

#[pymethods]
impl Canceller {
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
    let event_loop = py.import("asyncio")?.call_method0("get_running_loop")?;
    let future = event_loop.call_method0("create_future")?;
    let call = Call::new();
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
    /// Opens an adaptor for the drivers of each authority: one driver, or a
    /// list in order. No I/O on a device.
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

    /// Finds a run by its ID, from this or another process.
    fn run<'py>(&self, py: Python<'py>, id: String) -> PyResult<Bound<'py, PyAny>> {
        let adaptor = self.0.clone();
        spawn(
            py,
            move |_| adaptor.run(&id),
            |py, run| object(py, AsyncRun(run)),
        )
    }

    /// Finds the runs that have no outcome and continues them.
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
}

/// The device of an authority in the async form.
#[pyclass(frozen, module = "bigip_control._native", name = "AsyncDevice")]
pub(crate) struct AsyncDevice(blocking::Device);

#[pymethods]
impl AsyncDevice {
    #[getter]
    fn authority(&self) -> String {
        self.0.authority().into()
    }

    /// The key of an object of a kind that the program does not know.
    fn key(&self, py: Python<'_>, kind: &str, path: &str) -> PyResult<PyKey> {
        core(py, self.0.key(kind, path)).map(PyKey)
    }

    /// Loads objects into an immutable view, as `Device.load` does.
    #[pyo3(signature = (kind = None, name = None, *, keys = None, follow = Vec::new(), whole = false))]
    fn load<'py>(
        &self,
        py: Python<'py>,
        kind: Option<&str>,
        name: Option<&str>,
        keys: Option<Vec<PyKey>>,
        follow: Vec<String>,
        whole: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        let read = read_of(py, &self.0, kind, name, keys, follow, whole)?;
        let device = self.0.clone();
        spawn(
            py,
            move |call| device.load(call, read),
            |py, view| object(py, PyView(view)),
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

/// A transaction in the async form. The edits are the same as in
/// `Transaction`, and each method that does I/O returns an awaitable.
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

    /// Reads the baseline of each object that the edits name.
    fn load<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            |tx, call| with_draft(tx, call, blocking::Transaction::load),
            |py, ()| Ok(py.None()),
        )
    }

    /// Reads the footprint again and checks it. No effect.
    fn qualify<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            |tx, call| with_draft(tx, call, blocking::Transaction::qualify),
            |py, preview| object(py, PyPreview(preview)),
        )
    }

    /// Qualifies, admits with the request ID, and returns the run without a
    /// wait.
    fn submit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(py, submit, |py, run| object(py, AsyncRun(run)))
    }

    /// Submits, then waits for the outcome. A cancellation before the
    /// admission ends the request. After it, the cancellation stops only the
    /// wait: the run continues on its own call, and `tx.run` has its handle.
    fn commit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            |tx, call| submit(tx, call)?.outcome(&Call::new()),
            |py, outcome| object(py, AsyncOutcome::new(outcome)),
        )
    }

    /// Locks, runs each step before the switch, and stops before it.
    fn prepare<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.io(
            py,
            |tx, call| with_draft(tx, call, blocking::Transaction::prepare),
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

    /// The status. It reads only the journal.
    fn status<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let run = self.0.clone();
        spawn(
            py,
            move |_| run.status(),
            |py, status| object(py, PyRunStatus(status)),
        )
    }

    /// Continues the run until it has an outcome or is in doubt.
    fn outcome<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let run = self.0.clone();
        spawn(
            py,
            // A cancellation stops the wait, never the run.
            move |_| run.outcome(&Call::new()),
            |py, outcome| object(py, AsyncOutcome::new(outcome)),
        )
    }

    /// Stops the run at the next safe point.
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

    /// Sends the switch, then waits for the outcome. A cancellation stops
    /// the wait, never the run.
    fn commit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let prepared = core(py, self.0.take())?;
        spawn(
            py,
            move |_| prepared.commit(&Call::new()),
            |py, outcome| object(py, AsyncOutcome::new(outcome)),
        )
    }

    /// Aborts before the switch and gives up the locks.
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
            .map(|a| crate::value::py_json(py, a))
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

    /// A new transaction that restores the values before the run.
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
    module.add_class::<AsyncDevice>()?;
    module.add_class::<AsyncTransaction>()?;
    module.add_class::<AsyncRun>()?;
    module.add_class::<AsyncPrepared>()?;
    module.add_class::<AsyncOutcome>()?;
    module.add_class::<Canceller>()?;
    Ok(())
}

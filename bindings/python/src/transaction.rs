// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The transaction: its draft, its methods and the prepared form.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bigip_control::blocking::{self, Place as CorePlace};
use bigip_control::{Call, Class, Error as CoreError, Problem};
use pyo3::prelude::*;

use crate::call::wait;
use crate::error::{core, raise};
use crate::preview::PyPreview;
use crate::run::{PyCommitOutcome, PyRun, PyRunStatus};

pub(crate) fn audit_policy(name: &str) -> PyResult<bigip_control::AuditPolicy> {
    bigip_control::AuditPolicy::parse(name).ok_or_else(|| {
        pyo3::exceptions::PyValueError::new_err(format!(
            "no audit policy {name:?}: 'on-recovery' or 'always'"
        ))
    })
}

/// A draft bound to one device. One owner; an edit does no I/O.
#[pyclass(frozen, module = "bigip_control._native", name = "Transaction")]
pub(crate) struct PyTransaction(pub(crate) Shared);

impl PyTransaction {
    fn io<T: Send + 'static>(
        &self,
        py: Python<'_>,
        timeout: Option<f64>,
        work: impl FnOnce(&Shared, &Call) -> Result<T, CoreError> + Send + 'static,
    ) -> PyResult<T> {
        let tx = Arc::clone(&self.0);
        let caller = locked(&tx)?.device().place() == CorePlace::Caller;
        let owner = Arc::clone(&self.0);
        wait(
            py,
            timeout,
            caller,
            move || run_of(&owner),
            move |call| work(&tx, call),
        )
    }
}

/// The methods of a draft that do no I/O, the same in the sync and the async
/// transaction, with the methods of each form after them.
macro_rules! draft_methods {
    ($ty:ident { $($extra:tt)* }) => {
        #[pymethods]
        impl $ty {
            #[getter]
            fn request_id(&self) -> PyResult<String> {
                Ok($crate::transaction::locked(&self.0)?.request_id().into())
            }

            /// Chooses when the result is audited.
            fn set_audit(&self, audit: &str) -> PyResult<()> {
                $crate::transaction::locked(&self.0)?
                    .set_audit($crate::transaction::audit_policy(audit)?);
                Ok(())
            }

            /// Accepts the steps of the plan that have no inverse, which
            /// `preview().irreversible` lists. Without this, a commit
            /// refuses them with `bigip.qualify.irreversible`.
            fn accept_irreversible(&self) -> PyResult<()> {
                $crate::transaction::locked(&self.0)?.accept_irreversible();
                Ok(())
            }

            /// What the last `compare` found, by the name of the tenant.
            #[getter]
            fn tenant_reviews(
                &self,
            ) -> PyResult<std::collections::BTreeMap<String, $crate::as3::TenantReview>> {
                let reviews = $crate::transaction::locked(&self.0)?.tenant_reviews();
                Ok($crate::as3::reviews(reviews))
            }

            /// Refuses every step that has no inverse, also after an accept,
            /// with `bigip.call.irreversible`.
            fn forbid_irreversible(&self) -> PyResult<()> {
                $crate::transaction::locked(&self.0)?.forbid_irreversible();
                Ok(())
            }

            /// Accepts an ordered plan: a change that no single driver
            /// carries runs as the groups that `preview().groups` lists,
            /// each in its own native transaction. Without this, a commit
            /// refuses it with `bigip.plan.ordered`.
            fn accept_ordered(&self) -> PyResult<()> {
                $crate::transaction::locked(&self.0)?.accept_ordered();
                Ok(())
            }

            /// Sets how long a prepared transaction waits for the program
            /// before it aborts, in seconds.
            fn set_hold_limit(&self, seconds: f64) -> PyResult<()> {
                let limit = std::time::Duration::try_from_secs_f64(seconds).map_err(|_| {
                    pyo3::exceptions::PyValueError::new_err(
                        "a hold limit is a positive number of seconds",
                    )
                })?;
                $crate::transaction::locked(&self.0)?.set_hold_limit(limit);
                Ok(())
            }

            /// The edit of one object: an object of a view, or a key. The class
            /// is that of the kind, such as `ltm.PoolEdit`.
            fn edit(slf: Bound<'_, Self>, target: $crate::key::PyKey) -> PyResult<Bound<'_, PyAny>> {
                let kinds = slf.py().import("bigip_control.model._kinds")?;
                kinds.call_method1("edit", (slf, target))
            }

            /// The value that this transaction sets at a path, or `None`.
            fn edited<'py>(
                &self,
                py: Python<'py>,
                key: $crate::key::PyKey,
                path: Vec<String>,
            ) -> PyResult<Option<Bound<'py, PyAny>>> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                let value = $crate::edit::edited(&*$crate::transaction::locked(&self.0)?, &key.0, &path);
                value.map(|value| $crate::value::py_value(py, &value)).transpose()
            }

            /// The generic edit, for a kind that the program does not know.
            fn set(
                &self,
                key: $crate::key::PyKey,
                path: Vec<String>,
                value: &Bound<'_, PyAny>,
            ) -> PyResult<()> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                let value = $crate::value::value_of(value)?;
                $crate::transaction::locked(&self.0)?.set(&key.0, &path, value);
                Ok(())
            }

            /// Gives a field back its default.
            fn clear(&self, key: $crate::key::PyKey, path: Vec<String>) -> PyResult<()> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                $crate::transaction::locked(&self.0)?.clear(&key.0, &path);
                Ok(())
            }

            /// A value that is known only after another resource applies.
            /// Qualify refuses until a later edit gives the value.
            fn pending(
                &self,
                key: $crate::key::PyKey,
                path: Vec<String>,
                source: &str,
            ) -> PyResult<()> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                $crate::transaction::locked(&self.0)?.pending(&key.0, &path, source);
                Ok(())
            }

            /// Creates an object with these fields.
            fn add(&self, key: $crate::key::PyKey, fields: &Bound<'_, pyo3::types::PyDict>) -> PyResult<()> {
                let mut values = Vec::new();
                for (name, value) in fields.iter() {
                    values.push((name.extract::<String>()?, $crate::value::value_of(&value)?));
                }
                $crate::transaction::locked(&self.0)?.add(&key.0, values);
                Ok(())
            }

            /// Deletes an object.
            fn delete(&self, key: $crate::key::PyKey) -> PyResult<()> {
                $crate::transaction::locked(&self.0)?.delete(&key.0);
                Ok(())
            }

            /// Sets how the change of an owner that traffic uses, a WAF
            /// policy or an access profile, goes into effect: `copy` or
            /// `in-place`. With `in-place` the store and the apply run
            /// before the switch, and `preview().in_place` lists the owner.
            fn activation(&self, key: $crate::key::PyKey, mode: &str) -> PyResult<()> {
                let mode = bigip_control::Activation::parse(mode).ok_or_else(|| {
                    pyo3::exceptions::PyValueError::new_err(format!(
                        "no activation {mode}: copy or in-place"
                    ))
                })?;
                $crate::transaction::locked(&self.0)?.activation(&key.0, mode);
                Ok(())
            }

            /// Lets an edit of an original change the copy that a switch put in
            /// its place. Without it, such a change is the blocker
            /// `bigip.copy.superseded`. `load` gives the edits the names of
            /// the copy, and the preview has the warning
            /// `bigip.copy.followed`. No I/O.
            fn follow_copies(&self) -> PyResult<()> {
                $crate::transaction::locked(&self.0)?.follow_copies();
                Ok(())
            }

            /// Makes each field in `managed` have its value in `desired`: a
            /// value, `None` for a null, or a `Pending`. A managed field with
            /// no value is cleared, and a field that is not managed does not
            /// change.
            #[pyo3(signature = (key, desired, managed = None))]
            fn converge(
                &self,
                key: $crate::key::PyKey,
                desired: &Bound<'_, pyo3::types::PyDict>,
                managed: Option<Vec<String>>,
            ) -> PyResult<()> {
                let mut fields = Vec::new();
                for (name, value) in desired.iter() {
                    fields.push((name.extract::<String>()?, $crate::value::desired_of(&value)?));
                }
                let managed = managed
                    .unwrap_or_else(|| fields.iter().map(|(name, _)| name.clone()).collect());
                $crate::transaction::locked(&self.0)?.converge(&key.0, fields, managed);
                Ok(())
            }

            /// Sets a field for a secret to a token. The value exists only in
            /// the driver, which gets it from the resolver of the providers.
            fn secret(
                &self,
                key: $crate::key::PyKey,
                path: Vec<String>,
                token: &Bound<'_, PyAny>,
            ) -> PyResult<()> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                let token = $crate::secret::token_of(token)?;
                $crate::transaction::locked(&self.0)?.secret(&key.0, &path, token);
                Ok(())
            }

            /// The stored form of the preview: its edits, its units and its
            /// digest. It holds no secret. `device.restore()` qualifies it
            /// again in another process.
            fn stored<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
                let stored = $crate::transaction::locked(&self.0)?.stored();
                $crate::value::py_json(py, &stored)
            }

            /// Every reason why the end result of the edits is not valid.
            /// Pure.
            fn check(&self, py: Python<'_>) -> PyResult<Vec<PyErr>> {
                let problems = $crate::transaction::locked(&self.0)?.check();
                Ok(problems
                    .into_iter()
                    .map(|p| $crate::error::raise(py, &bigip_control::Error::from(p)))
                    .collect())
            }

            /// The pure preview. It does no I/O.
            fn preview(&self) -> PyResult<$crate::preview::PyPreview> {
                Ok($crate::preview::PyPreview($crate::transaction::locked(&self.0)?.preview()))
            }

            $($extra)*
        }
    };
}
pub(crate) use draft_methods;

draft_methods!(PyTransaction {
    /// The run, from admission.
    #[getter]
    fn run(&self) -> Option<PyRun> {
        run_of(&self.0).map(PyRun)
    }

    /// Reads the baseline of each object that the edits name. `timeout`
    /// is a limit in seconds on each wait here: it ends the wait with
    /// `TimeoutError`, never the run.
    #[pyo3(signature = (*, timeout = None))]
    fn load(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<()> {
        self.io(py, timeout, |tx, call| with_draft(tx, call, blocking::Transaction::load))
    }

    /// Compares each AS3 tenant with the device, and reads the baselines. This is
    /// not only a read: AS3 makes and removes objects of its own and keeps a record
    /// of the comparison. Call it only with permission to change the device. A
    /// `TimeoutError` does not undo what AS3 already did.
    #[pyo3(signature = (*, timeout = None))]
    fn compare(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<()> {
        self.io(py, timeout, |tx, call| with_draft(tx, call, blocking::Transaction::compare))
    }

    /// Reads the footprint again and checks it. It changes nothing on the device
    /// and admits no run. A baseline that changed raises `StaleError`.
    #[pyo3(signature = (*, timeout = None))]
    fn qualify(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyPreview> {
        self.io(py, timeout, |tx, call| with_draft(tx, call, blocking::Transaction::qualify))
            .map(PyPreview)
    }

    /// Qualifies, records the run in the journal with the request ID, and returns
    /// its handle. It sends no change: `run.outcome()` starts the run or continues
    /// it. After a `TimeoutError`, look at `tx.run` or call
    /// `adaptor.run_for_request(tx.request_id)`. A second `submit` with the same
    /// request ID and preview gives the same run.
    #[pyo3(signature = (*, timeout = None))]
    fn submit(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyRun> {
        self.io(py, timeout, submit).map(PyRun)
    }

    /// Submits, then waits for the outcome. A limit that passes before the
    /// admission ends the request, and no change is sent. After the admission it ends
    /// only the wait: the run continues, and `tx.run` and the `run` of the
    /// `TimeoutError` have its handle. Call `outcome` on it to wait again. A lost reply
    /// that the run cannot resolve raises `InDoubtError` with the run.
    #[pyo3(signature = (*, timeout = None))]
    fn commit(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyCommitOutcome> {
        self.io(py, timeout, commit).map(PyCommitOutcome::new)
    }

    /// Locks, runs each step before the switch, and stops before it. This changes
    /// the device, such as the staged copies, but not what traffic uses. The
    /// handle renews the locks until `commit`, `stop`, its release or the
    /// hold limit.
    ///
    /// A `TimeoutError` asks the preparation to end at its next step, and you get no
    /// handle. Find the run with `adaptor.run_for_request(tx.request_id)`, read its
    /// status, and call its `stop` if the state is `prepared`.
    #[pyo3(signature = (*, timeout = None))]
    fn prepare(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyPrepared> {
        self.io(py, timeout, prepare)
            .map(PyPrepared::new)
    }


    fn __enter__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    #[expect(clippy::unused_self, reason = "the protocol of a context manager")]
    fn __exit__(
        &self,
        _kind: Option<&Bound<'_, PyAny>>,
        _value: Option<&Bound<'_, PyAny>>,
        _trace: Option<&Bound<'_, PyAny>>,
    ) -> bool {
        false
    }
});

/// The draft that a transaction, its async form and its edit handles share,
/// and its run from admission. The draft is locked only while it changes, so
/// `tx.run` answers during a wait.
pub(crate) struct Draft {
    pub(crate) tx: Mutex<blocking::Transaction>,
    run: Mutex<Option<blocking::Run>>,
}

/// A shared draft.
pub(crate) type Shared = Arc<Draft>;

/// Shares a new draft.
pub(crate) fn shared(tx: blocking::Transaction) -> Shared {
    let run = tx.run().cloned();
    Arc::new(Draft {
        tx: Mutex::new(tx),
        run: Mutex::new(run),
    })
}

/// The draft, for one user at a time: a transaction has one owner, and a
/// second concurrent user gets `bigip.transaction.busy`.
///
/// # Errors
/// `conflict` while another call uses the draft.
pub(crate) fn draft(tx: &Shared) -> Result<MutexGuard<'_, blocking::Transaction>, CoreError> {
    match tx.tx.try_lock() {
        Ok(guard) => Ok(guard),
        Err(std::sync::TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => Err(Problem::new(
            Class::Conflict,
            "bigip.transaction.busy",
            "another call uses this transaction: a transaction has one owner",
        )
        .into()),
    }
}

/// The draft, with the error of the binding.
pub(crate) fn locked(tx: &Shared) -> PyResult<MutexGuard<'_, blocking::Transaction>> {
    draft(tx).map_err(|error| Python::attach(|py| raise(py, &error)))
}

/// The run from admission. It never waits for the draft.
pub(crate) fn run_of(tx: &Shared) -> Option<blocking::Run> {
    tx.run
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Qualifies and admits, and keeps the run.
pub(crate) fn submit(tx: &Shared, call: &Call) -> Result<blocking::Run, CoreError> {
    let run = draft(tx)?.submit(call)?;
    *tx.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(run.clone());
    Ok(run)
}

/// Submits, then waits for the outcome without the draft locked. The call
/// ends only the work before the admission: the run drives with its own, so
/// a cancelled wait never stops it.
pub(crate) fn commit(tx: &Shared, call: &Call) -> Result<blocking::CommitOutcome, CoreError> {
    submit(tx, call)?.outcome(&Call::new())
}

/// Prepares, and keeps the run also when a step before the switch failed.
pub(crate) fn prepare(tx: &Shared, call: &Call) -> Result<blocking::Prepared, CoreError> {
    let mut guard = draft(tx)?;
    let prepared = guard.prepare(call);
    let run = guard.run().cloned();
    *tx.run.lock().unwrap_or_else(PoisonError::into_inner) = run;
    prepared
}

/// Runs I/O on the draft and keeps it locked for the call.
pub(crate) fn with_draft<T>(
    tx: &Shared,
    call: &Call,
    work: impl FnOnce(&mut blocking::Transaction, &Call) -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    let mut guard = draft(tx)?;
    work(&mut guard, call)
}

/// A transaction that ran each step before its switch and holds its locks.
/// `commit` or `stop` uses it up.
#[pyclass(frozen, module = "bigip_control._native", name = "Prepared")]
pub(crate) struct PyPrepared {
    prepared: Mutex<Option<blocking::Prepared>>,
    pub(crate) run: blocking::Run,
    pub(crate) preview: bigip_control::Preview,
}

impl PyPrepared {
    pub(crate) fn new(prepared: blocking::Prepared) -> Self {
        Self {
            run: prepared.run().clone(),
            preview: prepared.preview().clone(),
            prepared: Mutex::new(Some(prepared)),
        }
    }

    pub(crate) fn take(&self) -> Result<blocking::Prepared, CoreError> {
        self.prepared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .ok_or_else(|| {
                bigip_control::Problem::new(
                    bigip_control::Class::Conflict,
                    "bigip.prepare.done",
                    "the prepared transaction was committed or stopped already",
                )
                .into()
            })
    }
}

#[pymethods]
impl PyPrepared {
    /// The run.
    #[getter]
    fn run(&self) -> PyRun {
        PyRun(self.run.clone())
    }

    /// The qualified preview that the run prepared.
    #[getter]
    fn preview(&self) -> PyPreview {
        PyPreview(self.preview.clone())
    }

    /// Sends the switch, then waits for the outcome. It uses up the handle. A
    /// `TimeoutError` ends only the wait: call `prepared.run.outcome()` to wait for the
    /// same run again.
    #[pyo3(signature = (*, timeout = None))]
    fn commit(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyCommitOutcome> {
        let prepared = core(py, self.take())?;
        let handle = self.run.clone();
        wait(
            py,
            timeout,
            false,
            move || Some(handle),
            move |_| prepared.commit(&Call::new()),
        )
        .map(PyCommitOutcome::new)
    }

    /// Aborts before the switch, removes what was staged and gives up the locks. It
    /// uses up the handle. Traffic sees no change. It waits for the device without a
    /// limit.
    fn stop(&self, py: Python<'_>) -> PyResult<PyRunStatus> {
        let prepared = core(py, self.take())?;
        wait(py, None, false, || None, move |_| prepared.stop()).map(PyRunStatus)
    }
}

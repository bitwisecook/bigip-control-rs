// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Calls into the program, and the waits of the sync form.

use bigip_control::blocking;
use bigip_control::{Call, Class, Error as CoreError, Problem};
use pyo3::exceptions::{PyTimeoutError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyTuple};

use crate::error::{core, raise};
use crate::run::PyRun;

/// Runs the I/O of a sync call. With no limit, the work runs on this thread
/// for a source of the caller place, and without the interpreter lock for
/// the others. With a limit in seconds, the work runs on a thread of the
/// library, and the limit ends the wait with the `TimeoutError` of Python,
/// never the run: work before the admission ends, and a run that was
/// admitted continues. `run` gives the run for the field `run` of the error.
pub(crate) fn wait<T: Send + 'static>(
    py: Python<'_>,
    timeout: Option<f64>,
    caller: bool,
    run: impl FnOnce() -> Option<blocking::Run>,
    work: impl FnOnce(&Call) -> Result<T, CoreError> + Send + 'static,
) -> PyResult<T> {
    refuse_in_loop(py)?;
    let Some(seconds) = timeout else {
        let result = if caller {
            work(&Call::new())
        } else {
            py.detach(move || work(&Call::new()))
        };
        return core(py, result);
    };
    let limit = std::time::Duration::try_from_secs_f64(seconds)
        .map_err(|_| PyValueError::new_err("timeout is a number of seconds, 0 or more"))?;
    if caller {
        return core(
            py,
            Err(Problem::new(
                Class::Unsupported,
                "bigip.wait.caller-place",
                "a source of the caller place runs on the thread of the call, so a wait with \
                 a limit needs the async form",
            )
            .into()),
        );
    }
    let call = Call::new();
    let worker = call.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("bigip-wait".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&worker)))
                .unwrap_or_else(|_| {
                    Err(Problem::new(
                        Class::Internal,
                        "bigip.python.panic",
                        "a fault in the library",
                    )
                    .into())
                });
            let _ = sender.send(result);
        })
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    if let Ok(result) = py.detach(move || receiver.recv_timeout(limit)) {
        core(py, result)
    } else {
        {
            call.cancel();
            let error = PyTimeoutError::new_err(
                "the wait ended at its limit; a run that was admitted continues",
            );
            let value = error.value(py);
            match run() {
                Some(handle) => value.setattr("run", PyRun(handle))?,
                None => value.setattr("run", py.None())?,
            }
            Err(error)
        }
    }
}

/// Calls a function of the program from a thread of the core: a coroutine on
/// the loop of an async call, and a sync function where its place permits.
pub(crate) fn call_program<'py>(
    function: &Bound<'py, PyAny>,
    arguments: &[Bound<'py, PyAny>],
    caller: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let py = function.py();
    let mut all = vec![function.clone()];
    all.extend(arguments.iter().cloned());
    let kwargs = PyDict::new(py);
    kwargs.set_item("caller", caller)?;
    py.import("bigip_control._calls")?
        .getattr("call")?
        .call(PyTuple::new(py, all)?, Some(&kwargs))
}

/// Says whether a function of the program is a coroutine function: the
/// method `name` of an object, or the object itself when it has no such
/// method.
pub(crate) fn is_async(object: &Bound<'_, PyAny>, name: &str) -> PyResult<bool> {
    let function = object.getattr(name).unwrap_or_else(|_| object.clone());
    object
        .py()
        .import("bigip_control._calls")?
        .call_method1("is_async", (function,))?
        .extract()
}

/// The refusal of an async function in the sync form.
pub(crate) fn async_in_sync(py: Python<'_>) -> PyErr {
    raise(
        py,
        &Problem::new(
            Class::Unsupported,
            "bigip.call.async-in-sync",
            "the sync form cannot call an async function of the program: use AsyncAdaptor",
        )
        .into(),
    )
}

/// Refuses a sync wait in a thread with a running event loop.
pub(crate) fn refuse_in_loop(py: Python<'_>) -> PyResult<()> {
    py.import("bigip_control._calls")?
        .call_method0("refuse_in_loop")
        .map(drop)
}

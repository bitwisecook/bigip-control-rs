// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The front door in Python: adaptor, device, transaction and run. A driver and
//! a source of the customer run in Python through this native module.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bigip_control::Desired;
use bigip_control::blocking::{
    self, Entry, Place as CorePlace, Profile as CoreProfile, Providers as CoreProviders,
};
use bigip_control::secret::{
    ResolverError, SecretLookup, SecretResolver, SecretToken as CoreToken, SecretValue,
};
use bigip_control::transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_control::{
    Call, Class, Error as CoreError, FieldState as CoreState, Kind, ObjectRef,
    Observation as CoreObservation, ObservationSource, Origin, Presence, Problem, Provenance, Read,
    UnreadReason, Value,
};
use pyo3::exceptions::{PyTimeoutError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyTuple};

// Errors. The classes are in `bigip_control.errors`, because a native
// subclass of an exception needs Python 3.12 with the stable ABI.

pub(crate) fn raise(py: Python<'_>, error: &CoreError) -> PyErr {
    // The record of the core, as every binding has it: one format.
    let text = bigip_control::record::record(error).to_string();
    let made = py
        .import("json")
        .and_then(|json| json.getattr("loads")?.call1((text,)))
        .and_then(|fields| {
            py.import("bigip_control.errors")?
                .getattr("_make")?
                .call1((fields,))
        });
    match made {
        Ok(value) => PyErr::from_value(value),
        Err(error) => error,
    }
}

fn problem_of_raised(py: Python<'_>, error: &PyErr, code: &str) -> Problem {
    let value = error.value(py);
    let ours = py
        .import("bigip_control.errors")
        .and_then(|m| m.getattr("BigipError"))
        .is_ok_and(|class| value.is_instance(&class).unwrap_or(false));
    if ours {
        let text = |name: &str| {
            value
                .getattr(name)
                .and_then(|v| v.extract::<String>())
                .unwrap_or_default()
        };
        let message = value
            .str()
            .map_or_else(|_| String::new(), |s| s.to_string());
        return Problem::new(Class::parse(&text("class_")), &text("code"), message);
    }
    let kind = error
        .get_type(py)
        .name()
        .map_or_else(|_| "an exception".into(), |name| name.to_string());
    Problem::new(Class::Unknown, code, format!("the program raised {kind}"))
}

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

pub(crate) fn core<T>(py: Python<'_>, result: Result<T, CoreError>) -> PyResult<T> {
    result.map_err(|error| raise(py, &error))
}

// Values.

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

pub(crate) fn value_of(value: &Bound<'_, PyAny>) -> PyResult<Value> {
    if let Ok(flag) = value.cast::<pyo3::types::PyBool>() {
        return Ok(Value::Flag(flag.is_true()));
    }
    if let Ok(number) = value.extract::<i64>() {
        return Ok(Value::Integer(number));
    }
    if let Ok(text) = value.extract::<String>() {
        return Ok(Value::Text(text.into()));
    }
    // A list of names, such as the iRules of a virtual or the members of a pool.
    if let Ok(items) = value.cast::<pyo3::types::PyList>() {
        let items = items.iter().map(|item| value_of(&item));
        return Ok(Value::List(items.collect::<PyResult<_>>()?));
    }
    Err(PyTypeError::new_err(
        "a value is an int, a str, a bool or a list of them",
    ))
}

fn py_value<'py>(py: Python<'py>, value: &Value) -> PyResult<Bound<'py, PyAny>> {
    Ok(match value {
        Value::Integer(n) => n.into_pyobject(py)?.into_any(),
        Value::Flag(f) => pyo3::types::PyBool::new(py, *f).to_owned().into_any(),
        Value::List(items) => {
            let items = items.iter().map(|item| py_value(py, item));
            pyo3::types::PyList::new(py, items.collect::<PyResult<Vec<_>>>()?)?.into_any()
        }
        other => other.to_string().into_pyobject(py)?.into_any(),
    })
}

pub(crate) fn audit_policy(name: &str) -> PyResult<bigip_control::AuditPolicy> {
    bigip_control::AuditPolicy::parse(name).ok_or_else(|| {
        pyo3::exceptions::PyValueError::new_err(format!(
            "no audit policy {name:?}: 'on-recovery' or 'always'"
        ))
    })
}

pub(crate) fn py_json<'py>(
    py: Python<'py>,
    value: &serde_json::Value,
) -> PyResult<Bound<'py, PyAny>> {
    py.import("json")?
        .call_method1("loads", (value.to_string(),))
}

// Keys and observations.

/// The key of an object: its kind, its full name and its parent.
#[pyclass(frozen, from_py_object, module = "bigip_control._native", name = "Key")]
#[derive(Clone)]
pub(crate) struct PyKey(pub(crate) ObjectRef);

#[pymethods]
impl PyKey {
    #[getter]
    fn kind(&self) -> String {
        self.0.kind.path()
    }

    #[getter]
    fn name(&self) -> Option<String> {
        self.0.name.as_deref().map(str::to_owned)
    }

    #[getter]
    fn parent(&self) -> Option<Self> {
        self.0.parent.as_deref().map(|p| Self(p.clone()))
    }

    /// The key of a part, such as a member of a pool.
    fn part(&self, kind: &str, name: &str) -> Self {
        Self(self.0.clone().part(kind, name))
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn __hash__(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.0.hash(&mut hasher);
        hasher.finish()
    }

    fn __repr__(&self) -> String {
        format!(
            "Key({:?}, {:?})",
            self.0.kind.path(),
            self.0.name.as_deref().unwrap_or_default()
        )
    }
}

/// The key of a pool.
#[pyfunction]
pub(crate) fn pool(path: &str) -> PyResult<PyKey> {
    if !path.starts_with('/') {
        return Err(PyValueError::new_err(
            "a pool key is a full path, such as /Common/web",
        ));
    }
    Ok(PyKey(bigip_control::pool(path)))
}

/// The state of one field: known with its origin, null, unset, unread or
/// opaque.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "FieldState"
)]
#[derive(Clone)]
pub(crate) struct PyFieldState(CoreState);

#[pymethods]
impl PyFieldState {
    /// A value that the configuration gives.
    #[staticmethod]
    fn explicit(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(CoreState::explicit(value_of(value)?)))
    }

    /// A default value of a version of the pack.
    #[staticmethod]
    fn default(value: &Bound<'_, PyAny>, version: &str) -> PyResult<Self> {
        Ok(Self(CoreState::default_value(value_of(value)?, version)))
    }

    /// A value that the device calculated.
    #[staticmethod]
    fn calculated(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(CoreState::Known {
            value: value_of(value)?,
            origin: Origin::Calculated,
        }))
    }

    /// An explicit null.
    #[staticmethod]
    fn null() -> Self {
        Self(CoreState::ExplicitNull)
    }

    /// No value.
    #[staticmethod]
    fn unset() -> Self {
        Self(CoreState::Unset)
    }

    /// Not read, with a reason: not-requested, not-visible, truncated,
    /// unsupported, or another text for a failure.
    #[staticmethod]
    fn unread(reason: &str) -> Self {
        Self(CoreState::Unread(reason_of(reason)))
    }

    /// A value that the source cannot decode.
    #[staticmethod]
    fn opaque(text: &str) -> Self {
        Self(CoreState::Opaque(text.into()))
    }

    /// `known`, `null`, `unset`, `unread` or `opaque`.
    #[getter]
    fn state(&self) -> &'static str {
        match &self.0 {
            CoreState::Known { .. } => "known",
            CoreState::ExplicitNull => "null",
            CoreState::Unset => "unset",
            CoreState::Unread(_) => "unread",
            CoreState::Opaque(_) => "opaque",
        }
    }

    #[getter]
    fn value<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0.value().map(|v| py_value(py, v)).transpose()
    }

    /// `explicit`, `default`, `inherited` or `calculated` for a known value.
    #[getter]
    fn origin(&self) -> Option<&'static str> {
        match &self.0 {
            CoreState::Known { origin, .. } => Some(match origin {
                Origin::Explicit => "explicit",
                Origin::Default { .. } => "default",
                Origin::Inherited { .. } => "inherited",
                Origin::Calculated => "calculated",
            }),
            _ => None,
        }
    }

    fn __repr__(&self) -> String {
        format!("FieldState({:?})", self.0)
    }
}

fn reason_of(text: &str) -> UnreadReason {
    match text {
        "not-requested" => UnreadReason::NotRequested,
        "not-visible" => UnreadReason::NotVisible,
        "truncated" => UnreadReason::Truncated,
        "unsupported" => UnreadReason::Unsupported,
        other => UnreadReason::Failed(other.into()),
    }
}

/// The canonical observation of one object, in the form of the catalogue.
#[pyclass(from_py_object, module = "bigip_control._native", name = "Observation")]
#[derive(Clone)]
pub(crate) struct PyObservation(pub(crate) CoreObservation);

#[pymethods]
impl PyObservation {
    /// An observation of a key. `presence` is `present`, `absent` or
    /// `unknown`. `revision` is the revision of the device, when the source
    /// has it, and `complete` says that every part was read.
    #[new]
    #[pyo3(signature = (key, *, source, revision = None, complete = true, presence = "present"))]
    fn new(
        key: &PyKey,
        source: &str,
        revision: Option<u64>,
        complete: bool,
        presence: &str,
    ) -> PyResult<Self> {
        let provenance = Provenance {
            source: source.into(),
            revision,
            complete,
        };
        let mut observation = CoreObservation::present("", key.0.clone(), provenance);
        observation.presence = match presence {
            "present" => Presence::Present,
            "absent" => Presence::Absent,
            "unknown" => Presence::Unknown(UnreadReason::NotVisible),
            other => {
                return Err(PyValueError::new_err(format!(
                    "{other} is not present, absent or unknown"
                )));
            }
        };
        Ok(Self(observation))
    }

    #[getter]
    fn key(&self) -> PyKey {
        PyKey(self.0.key.clone())
    }

    #[getter]
    fn presence(&self) -> &'static str {
        match self.0.presence {
            Presence::Present => "present",
            Presence::Absent => "absent",
            Presence::Unknown(_) => "unknown",
        }
    }

    #[getter]
    fn source(&self) -> String {
        self.0.provenance.source.to_string()
    }

    #[getter]
    fn revision(&self) -> Option<u64> {
        self.0.provenance.revision
    }

    #[getter]
    fn complete(&self) -> bool {
        self.0.provenance.complete
    }

    /// The fields, by name.
    #[getter]
    fn fields(&self) -> BTreeMap<String, PyFieldState> {
        self.0
            .fields
            .iter()
            .map(|(k, v)| (k.to_string(), PyFieldState(v.clone())))
            .collect()
    }

    /// The parts, such as the members of a pool, by name.
    #[getter]
    fn parts(&self) -> BTreeMap<String, Self> {
        self.0
            .parts
            .iter()
            .map(|(k, v)| (k.to_string(), Self(v.clone())))
            .collect()
    }

    /// The state of a field. A field that is not there is not requested.
    fn field(&self, name: &str) -> PyFieldState {
        PyFieldState(self.0.field(name))
    }

    /// The driver of each field that another driver of the device gave,
    /// because the driver of `source` does not give it.
    #[getter]
    fn sources(&self) -> BTreeMap<String, String> {
        self.0
            .sources
            .iter()
            .map(|(k, v)| (k.to_string(), v.source.to_string()))
            .collect()
    }

    /// The driver that gave a field.
    fn source_of(&self, name: &str) -> String {
        self.0.source_of(name).source.to_string()
    }

    /// Each field that another driver gives with a different value: the
    /// driver and its value. The field keeps the value of the first driver.
    #[getter]
    fn differences(&self) -> BTreeMap<String, Vec<(String, PyFieldState)>> {
        self.0
            .differences
            .iter()
            .map(|(k, others)| {
                let others = others
                    .iter()
                    .map(|(p, s)| (p.source.to_string(), PyFieldState(s.clone())))
                    .collect();
                (k.to_string(), others)
            })
            .collect()
    }

    /// Sets the state of a field.
    fn set(&mut self, name: &str, state: &PyFieldState) {
        self.0.fields.insert(name.into(), state.0.clone());
    }

    /// Adds a part. Its name is the name of its key.
    fn add_part(&mut self, part: &Self) -> PyResult<()> {
        let name = part
            .0
            .key
            .name
            .as_deref()
            .ok_or_else(|| PyValueError::new_err("a part has a name"))?;
        self.0.parts.insert(name.into(), part.0.clone());
        Ok(())
    }

    /// True when both give the same facts, whatever their sources.
    fn same_facts(&self, other: &Self) -> bool {
        self.0.same_facts(&other.0)
    }

    fn __repr__(&self) -> String {
        format!(
            "Observation({:?}, {})",
            self.0.key.name.as_deref().unwrap_or_default(),
            self.presence()
        )
    }
}

fn with_authority(observation: &mut CoreObservation, authority: &str) {
    observation.authority = authority.into();
    for part in observation.parts.values_mut() {
        with_authority(part, authority);
    }
}

/// Registers a source of the customer for the reads of an authority.
pub(crate) fn add_source(
    adaptor: &blocking::Adaptor,
    authority: &str,
    source: &Bound<'_, PyAny>,
    place: PyPlace,
) -> PyResult<()> {
    let name: String = source.getattr("name")?.extract()?;
    let source = PySource {
        object: source.clone().unbind(),
        name,
        authority: authority.into(),
        caller: place == PyPlace::Caller,
    };
    let place = match place {
        PyPlace::Caller => CorePlace::Caller,
        PyPlace::Any => CorePlace::Any,
    };
    adaptor.add_source(authority, Entry::Observations(Arc::new(source)), place);
    Ok(())
}

/// A source of the customer, written in Python: an object with `name` and
/// `observe(keys)`.
struct PySource {
    object: Py<PyAny>,
    name: String,
    authority: String,
    caller: bool,
}

impl ObservationSource for PySource {
    fn name(&self) -> &str {
        &self.name
    }

    fn observe(&self, _call: &Call, keys: &[ObjectRef]) -> Result<Vec<CoreObservation>, Problem> {
        Python::attach(|py| {
            let keys: Vec<PyKey> = keys.iter().cloned().map(PyKey).collect();
            let answer = self
                .object
                .bind(py)
                .getattr("observe")
                .and_then(|observe| {
                    let keys = keys.into_pyobject(py)?.into_any();
                    call_program(&observe, &[keys], self.caller)
                })
                .map_err(|e| problem_of_raised(py, &e, "bigip.source.raised"))?;
            let mut out = Vec::new();
            for item in answer
                .try_iter()
                .map_err(|e| problem_of_raised(py, &e, "bigip.source.answer"))?
            {
                let item = item.map_err(|e| problem_of_raised(py, &e, "bigip.source.answer"))?;
                let observation = item.extract::<PyObservation>().map_err(|_| {
                    Problem::new(
                        Class::Invalid,
                        "bigip.observation.invalid",
                        "observe gives Observation records",
                    )
                })?;
                let mut observation = observation.0;
                with_authority(&mut observation, &self.authority);
                out.push(observation);
            }
            Ok(out)
        })
    }
}

// Drivers.

/// A driver of iControl REST, written in Python: `send(request)` with the
/// `Request` and `Response` of `bigip_control.transport`.
struct PyExchange(Py<PyAny>);

impl HttpExchange for PyExchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        Python::attach(|py| {
            let raised = |e: PyErr| {
                problem_of_raised(py, &e, "bigip.driver.raised")
                    .delivered(bigip_control::Delivery::MaybeDelivered)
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

/// A simulated device for tests and examples. It answers iControl REST and
/// tmsh `list`, and keeps a log of each request.
#[pyclass(frozen, module = "bigip_control._native", name = "FixtureDevice")]
#[derive(Clone)]
pub(crate) struct PyFixture(bigip_transport_fixture::Device);

#[pymethods]
impl PyFixture {
    /// A device with one pool and its members, as `(name, ratio)` pairs.
    #[staticmethod]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a Python list arrives by value"
    )]
    fn with_pool(pool: &str, members: Vec<(String, i64)>) -> Self {
        let members: Vec<(&str, i64)> = members.iter().map(|(n, r)| (n.as_str(), *r)).collect();
        Self(bigip_transport_fixture::Device::with_pool(pool, &members))
    }

    /// Adds a user with a login shell and one role in a partition, such as
    /// `all-partitions`.
    fn add_user(&self, name: &str, shell: &str, partition: &str, role: &str) {
        self.0.add_user(name, shell, partition, role);
    }

    /// The ratio of a member, if the pool has it.
    fn ratio(&self, pool: &str, member: &str) -> Option<i64> {
        self.0.ratio(pool, member)
    }

    /// The members of a pool: name, ratio, session and generation.
    fn members(&self, pool: &str) -> Vec<(String, i64, String, u64)> {
        let state = self.0.state();
        state.pools.get(pool).map_or_else(Vec::new, |p| {
            p.members
                .iter()
                .map(|(n, m)| (n.clone(), m.ratio, m.session.clone(), m.generation))
                .collect()
        })
    }

    /// The generation of a pool.
    fn generation(&self, pool: &str) -> Option<u64> {
        self.0.state().pools.get(pool).map(|p| p.generation)
    }

    /// A change by another writer.
    #[pyo3(signature = (pool, member, ratio = None, session = None))]
    fn operator_edit(&self, pool: &str, member: &str, ratio: Option<i64>, session: Option<&str>) {
        self.0.operator_edit(pool, member, ratio, session);
    }

    /// The next request with this method and a path that contains `path`
    /// fails: after it is applied when `lose_reply`, before it is sent if not.
    fn fault(&self, method: &str, path: &str, lose_reply: bool) {
        self.0.fault(method, path, lose_reply);
    }

    /// Adds an HTTP monitor with no password.
    fn add_monitor(&self, name: &str, interval: i64) {
        self.0.add_monitor(name, interval);
    }

    /// Adds an access profile, applied, with a policy of two items:
    /// `<profile>_ent` with the caption `Start`, and `<profile>_end` with
    /// `Allow`. A change of an item is an apply cycle, so with another
    /// change it makes a switch.
    fn add_portal(&self, profile: &str) {
        let (entry, end) = (format!("{profile}_ent"), format!("{profile}_end"));
        self.0.add_access_profile(profile, 1);
        self.0.add_access_policy(
            profile,
            &format!("{profile}_ap"),
            &[(&entry, "Start"), (&end, "Allow")],
        );
    }

    /// Adds a virtual server that uses `profile`, so traffic uses it.
    fn serve(&self, virtual_server: &str, profile: &str) {
        self.0.add_virtual(virtual_server, &["/Common/http", profile]);
    }

    /// The profiles of a virtual server.
    fn virtual_profiles(&self, virtual_server: &str) -> Vec<String> {
        self.0.virtual_profiles(virtual_server)
    }

    /// The caption of an access policy item.
    fn caption(&self, item: &str) -> Option<String> {
        self.0.state().access_objects.items.get(item).cloned()
    }

    /// Adds a wide IP of type A with global availability and pools of type
    /// A in this order, each (name, enabled).
    #[expect(
        clippy::needless_pass_by_value,
        reason = "pyo3 extracts a list by value"
    )]
    fn add_wide_ip(&self, name: &str, pools: Vec<(String, bool)>) {
        let pools: Vec<(&str, bool)> = pools.iter().map(|(p, e)| (p.as_str(), *e)).collect();
        self.0.add_wide_ip(name, &pools);
    }

    /// True when the GTM pool of type A is enabled.
    fn gtm_pool_enabled(&self, name: &str) -> bool {
        self.0.gtm_pool_enabled(name)
    }

    /// The number of lock and token data groups on the device.
    #[getter]
    fn locks(&self) -> usize {
        self.0
            .state()
            .data_groups
            .keys()
            .filter(|n| n.contains("bigip_lock_") || n.contains("bigip_held_"))
            .count()
    }

    /// The device as if its transport verified it, so a secret can go
    /// through it.
    fn verified(&self) -> Self {
        Self(self.0.clone().verified())
    }

    /// True once a monitor has a password. The fixture never gives it.
    fn has_password(&self, monitor: &str) -> bool {
        self.0
            .state()
            .monitors
            .get(monitor)
            .is_some_and(|m| m.password.is_some())
    }

    /// The commits that the device applied.
    #[getter]
    fn commits(&self) -> u32 {
        self.0.state().commits
    }

    /// Each request: method and path.
    #[getter]
    fn log(&self) -> Vec<(String, String)> {
        self.0.state().log.clone()
    }

    /// Answers one request, as a driver of the program would send it.
    fn send<'py>(
        &self,
        py: Python<'py>,
        request: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let method: String = request.getattr("method")?.extract()?;
        let target: String = request.getattr("target")?.extract()?;
        let headers: Vec<(String, String)> = request.getattr("headers")?.extract()?;
        let body: Vec<u8> = request.getattr("content")?.extract()?;
        let request = HttpRequest {
            method,
            path: target,
            headers,
            body,
        };
        let device = self.0.clone();
        let reply = py.detach(move || device.exchange(&Call::new(), &request));
        let reply = reply.map_err(|p| raise(py, &CoreError::from(p)))?;
        py.import("bigip_control.transport")?
            .getattr("Response")?
            .call1((
                reply.status,
                PyTuple::new(py, reply.headers)?,
                PyBytes::new(py, &reply.body),
            ))
    }
}

/// How to reach one device.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "Profile"
)]
#[derive(Clone)]
pub(crate) struct PyProfile(pub(crate) CoreProfile, pub(crate) bool);

#[pymethods]
impl PyProfile {
    /// iControl REST through a driver: a `FixtureDevice`, or an object of
    /// the program with `send(request)`. With `account`, the first qualify
    /// reads the roles of that user, and refuses what they do not permit.
    #[staticmethod]
    #[pyo3(signature = (driver, *, account = None))]
    fn rest(driver: &Bound<'_, PyAny>, account: Option<&str>) -> PyResult<Self> {
        let with = |profile: CoreProfile| match account {
            Some(name) => profile.account(name),
            None => profile,
        };
        if let Ok(fixture) = driver.cast::<PyFixture>() {
            return Ok(Self(
                with(CoreProfile::rest(fixture.get().0.clone())),
                false,
            ));
        }
        Ok(Self(
            with(CoreProfile::rest(PyExchange(driver.clone().unbind()))),
            is_async(driver, "send")?,
        ))
    }

    /// tmsh `list` of a `FixtureDevice`, for reads. With `account`, as for
    /// `rest`.
    #[staticmethod]
    #[pyo3(signature = (fixture, *, account = None))]
    fn tmsh(fixture: &PyFixture, account: Option<&str>) -> Self {
        let profile = CoreProfile::tmsh(fixture.0.clone());
        Self(
            match account {
                Some(name) => profile.account(name),
                None => profile,
            },
            false,
        )
    }

    /// One device through more than one driver, in this order, such as
    /// `Profile.ordered([Profile.rest(driver), Profile.tmsh(fixture)])`. A
    /// read uses the next driver only when the one before it did not send.
    /// A write goes through the first driver that carries the whole change;
    /// when none does, it runs as ordered groups, which need
    /// `accept_ordered()`.
    #[staticmethod]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "pyo3 extracts a list by value"
    )]
    fn ordered(parts: Vec<PyRef<'_, Self>>) -> Self {
        let blocking = parts.iter().any(|p| p.1);
        Self(
            CoreProfile::ordered(parts.iter().map(|p| p.0.clone())),
            blocking,
        )
    }

    /// An archive (UCS or SCF) from bytes, read-only.
    #[staticmethod]
    fn archive(name: &str, content: Vec<u8>) -> Self {
        Self(
            CoreProfile::archive(bigip_control::transport::file::Bytes::new(name, content)),
            false,
        )
    }
}

/// The providers of an adaptor: the journal.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "Providers"
)]
#[derive(Clone)]
pub(crate) struct PyProviders(pub(crate) CoreProviders, pub(crate) bool);

#[pymethods]
impl PyProviders {
    /// A journal in memory, for previews, tests and examples.
    #[staticmethod]
    fn in_memory() -> Self {
        Self(CoreProviders::in_memory(), false)
    }

    /// A durable journal in a directory. Every live write has one.
    #[staticmethod]
    fn journal(py: Python<'_>, directory: std::path::PathBuf) -> PyResult<Self> {
        core(py, CoreProviders::journal(directory)).map(|p| Self(p, false))
    }

    /// The providers with a secret resolver: an object with
    /// `resolve(lookup)`, or a function. The driver calls it in this process
    /// just before it sends a change with a token.
    fn secrets(&self, resolver: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(
            self.0
                .clone()
                .secrets(Arc::new(PyResolver(resolver.clone().unbind()))),
            self.1 || is_async(resolver, "resolve")?,
        ))
    }
}

/// A resolver of the program, called with the interpreter lock.
struct PyResolver(Py<PyAny>);

impl SecretResolver for PyResolver {
    fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
        Python::attach(|py| {
            // The error of the program can repeat a part of the answer of its
            // store, so it is not kept.
            let failed =
                |_: PyErr| -> ResolverError { "the resolver of the program raised".into() };
            let secret = py.import("bigip_control.secret").map_err(failed)?;
            let settings = PyDict::new(py);
            for (name, value) in &lookup.settings {
                settings.set_item(name, value).map_err(failed)?;
            }
            let kwargs = PyDict::new(py);
            kwargs.set_item("source", &lookup.source).map_err(failed)?;
            kwargs
                .set_item("version", &lookup.version)
                .map_err(failed)?;
            kwargs.set_item("kind", &lookup.kind).map_err(failed)?;
            kwargs.set_item("settings", settings).map_err(failed)?;
            kwargs
                .set_item("application", &lookup.application)
                .map_err(failed)?;
            let lookup = secret
                .getattr("SecretLookup")
                .and_then(|class| class.call((&lookup.location,), Some(&kwargs)))
                .map_err(failed)?;
            let resolver = self.0.bind(py);
            let function = resolver
                .getattr("resolve")
                .unwrap_or_else(|_| resolver.clone());
            let found = call_program(&function, &[lookup], false).map_err(failed)?;
            if found.is_none() {
                return Ok(None);
            }
            let value = secret.getattr("SecretValue").map_err(failed)?;
            let found = if found.is_instance(&value).map_err(failed)? {
                found
            } else {
                value.call1((found,)).map_err(failed)?
            };
            let bytes: Vec<u8> = found
                .call_method0("reveal_bytes")
                .and_then(|b| b.extract())
                .map_err(failed)?;
            found.call_method0("clear").map_err(failed)?;
            Ok(Some(bytes.into()))
        })
    }
}

/// A field value that is known only after another resource applies, such as
/// an address from a cloud provider. `source` says where it comes from.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "Pending"
)]
#[derive(Clone)]
pub(crate) struct PyPending {
    #[pyo3(get)]
    source: String,
}

#[pymethods]
impl PyPending {
    #[new]
    fn new(source: String) -> Self {
        Self { source }
    }

    fn __repr__(&self) -> String {
        format!("Pending({:?})", self.source)
    }
}

/// The token of a Python `SecretToken`.
pub(crate) fn token_of(token: &Bound<'_, PyAny>) -> PyResult<CoreToken> {
    let class = token
        .py()
        .import("bigip_control.secret")?
        .getattr("SecretToken")?;
    if !token.is_instance(&class)? {
        return Err(PyTypeError::new_err(format!(
            "a secret field takes a SecretToken, not {}",
            token.get_type().name()?
        )));
    }
    let secret: String = token.getattr("secret")?.extract()?;
    let source: Option<String> = token.getattr("source")?.extract()?;
    let version: Option<String> = token.getattr("version")?.extract()?;
    let invalid = |e: bigip_control::secret::FormatError| PyValueError::new_err(e.to_string());
    let core = match source {
        Some(source) => CoreToken::at(source, secret).map_err(invalid)?,
        None => CoreToken::new(secret).map_err(invalid)?,
    };
    match version {
        Some(version) => core.with_version(version).map_err(invalid),
        None => Ok(core),
    }
}

/// The desired state of one field: a value, `None` for an explicit null, or
/// a `Pending`.
pub(crate) fn desired_of(value: &Bound<'_, PyAny>) -> PyResult<Desired> {
    if value.is_none() {
        return Ok(Desired::Null);
    }
    if let Ok(pending) = value.cast::<PyPending>() {
        return Ok(Desired::Pending(pending.get().source.clone().into()));
    }
    value_of(value).map(Desired::Value)
}

/// Where the core can call a function of the program.
#[pyclass(
    eq,
    eq_int,
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "Place"
)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PyPlace {
    /// Only on the thread of the caller.
    #[pyo3(name = "CALLER")]
    Caller,
    /// On any thread. The library takes the interpreter lock for each call.
    #[pyo3(name = "ANY")]
    Any,
}

// The adaptor.

/// The one front door: devices, providers and the journal.
#[pyclass(frozen, module = "bigip_control._native", name = "Adaptor")]
pub(crate) struct PyAdaptor(pub(crate) blocking::Adaptor);

#[pymethods]
impl PyAdaptor {
    /// Opens an adaptor for profiles keyed by authority.
    #[staticmethod]
    #[pyo3(signature = (profiles, providers = None))]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a Python dict arrives by value"
    )]
    fn open(
        py: Python<'_>,
        profiles: BTreeMap<String, PyProfile>,
        providers: Option<PyProviders>,
    ) -> PyResult<Self> {
        if profiles.values().any(|p| p.1) || providers.as_ref().is_some_and(|p| p.1) {
            return Err(async_in_sync(py));
        }
        let providers = providers.map_or_else(CoreProviders::in_memory, |p| p.0);
        core(
            py,
            blocking::Adaptor::open(
                profiles.iter().map(|(a, p)| (a.as_str(), p.0.clone())),
                providers,
            ),
        )
        .map(Self)
    }

    /// Registers a source of the customer for the reads of an authority: an
    /// object with `name` and `observe(keys)`.
    #[pyo3(signature = (authority, source, place = PyPlace::Any))]
    fn add_source(
        &self,
        authority: &str,
        source: &Bound<'_, PyAny>,
        place: PyPlace,
    ) -> PyResult<()> {
        if is_async(source, "observe")? {
            return Err(async_in_sync(source.py()));
        }
        add_source(&self.0, authority, source, place)
    }

    /// The device of an authority. No I/O.
    fn device(&self, py: Python<'_>, authority: &str) -> PyResult<PyDevice> {
        core(py, self.0.device(authority)).map(PyDevice)
    }

    /// Finds a run by its ID, from this or another process.
    fn run(&self, py: Python<'_>, id: &str) -> PyResult<PyRun> {
        core(py, self.0.run(id)).map(PyRun)
    }

    /// Continues each run without a final outcome, and releases what
    /// committed runs left once no late commit can use it.
    #[pyo3(signature = (*, timeout = None))]
    fn recover(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<Vec<PyRunStatus>> {
        let adaptor = self.0.clone();
        wait(
            py,
            timeout,
            false,
            || None,
            move |call| adaptor.recover(call),
        )
        .map(|v| v.into_iter().map(PyRunStatus).collect())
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
}

/// One device. Every verb for one device is on it.
#[pyclass(frozen, module = "bigip_control._native", name = "Device")]
pub(crate) struct PyDevice(blocking::Device);

#[pymethods]
impl PyDevice {
    #[getter]
    fn authority(&self) -> String {
        self.0.authority().into()
    }

    /// The key of an object of a kind that the program does not know.
    fn key(&self, py: Python<'_>, kind: &str, path: &str) -> PyResult<PyKey> {
        core(py, self.0.key(kind, path)).map(PyKey)
    }

    /// Loads objects into an immutable view: every object of `kind`, or the
    /// one named `name`, or the `keys`, and every object of each kind that a
    /// `follow` path reaches. `whole` says that the account sees every
    /// partition, so a missing object of a kind read in full is not there.
    #[pyo3(signature = (kind = None, name = None, *, keys = None, follow = Vec::new(), whole = false, timeout = None))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn load(
        &self,
        py: Python<'_>,
        kind: Option<&str>,
        name: Option<&str>,
        keys: Option<Vec<PyKey>>,
        follow: Vec<String>,
        whole: bool,
        timeout: Option<f64>,
    ) -> PyResult<PyView> {
        let read = read_of(py, &self.0, kind, name, keys, follow, whole)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.load(call, read),
        )
        .map(PyView)
    }

    /// A transaction: a draft bound to this device and its journal. No I/O.
    /// With `owner`, it changes objects for that owner; a claim of another
    /// owner is a blocker. Without one, it changes only unclaimed objects.
    /// `audit` is `"on-recovery"`, the default, or `"always"`, which also
    /// audits a commit with no failure; `CommitOutcome.audit` gives it.
    #[pyo3(signature = (request_id = None, *, owner = None, audit = "on-recovery"))]
    fn transaction(
        &self,
        request_id: Option<&str>,
        owner: Option<&str>,
        audit: &str,
    ) -> PyResult<PyTransaction> {
        let mut tx = self.0.transaction(request_id);
        if let Some(owner) = owner {
            tx.set_owner(owner);
        }
        tx.set_audit(audit_policy(audit)?);
        Ok(PyTransaction(shared(tx)))
    }

    /// Records ownership claims of existing objects, with no change to their
    /// fields: the live revision, the managed fields, the actor and the
    /// approval. With `expected`, each object must be as that view read it.
    #[pyo3(signature = (keys, *, owner, managed = Vec::new(), actor, approval, expected = None, timeout = None))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn adopt(
        &self,
        py: Python<'_>,
        keys: Vec<PyKey>,
        owner: String,
        managed: Vec<String>,
        actor: String,
        approval: String,
        expected: Option<PyRef<'_, PyView>>,
        timeout: Option<f64>,
    ) -> PyResult<Vec<PyClaim>> {
        let keys: Vec<ObjectRef> = keys.into_iter().map(|k| k.0).collect();
        let adoption = bigip_control::Adoption {
            owner,
            managed,
            actor,
            approval,
        };
        let expected = expected.map(|view| view.0.clone());
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.adopt(call, &keys, &adoption, expected.as_ref()),
        )
        .map(|claims| claims.into_iter().map(PyClaim).collect())
    }

    /// The ownership claim of each key, or `None`. Reads the journal only.
    fn claims(&self, py: Python<'_>, keys: Vec<PyKey>) -> PyResult<Vec<Option<PyClaim>>> {
        let keys: Vec<ObjectRef> = keys.into_iter().map(|k| k.0).collect();
        core(py, self.0.claims(&keys))
            .map(|claims| claims.into_iter().map(|c| c.map(PyClaim)).collect())
    }

    /// Ends the management of objects by their owner, and leaves the objects
    /// in place. Refused while a run that is not final changes one.
    #[pyo3(signature = (keys, *, owner, actor, approval))]
    fn relinquish(
        &self,
        py: Python<'_>,
        keys: Vec<PyKey>,
        owner: String,
        actor: String,
        approval: String,
    ) -> PyResult<Vec<PyClaim>> {
        let keys: Vec<ObjectRef> = keys.into_iter().map(|k| k.0).collect();
        let adoption = bigip_control::Adoption {
            owner,
            managed: vec![],
            actor,
            approval,
        };
        core(py, self.0.relinquish(&keys, &adoption))
            .map(|claims| claims.into_iter().map(PyClaim).collect())
    }

    /// A transaction from the stored form of a preview, such as `terraform
    /// apply` after `terraform plan`. Qualify reads again and refuses with
    /// `StaleError` if a baseline changed.
    fn restore(&self, py: Python<'_>, stored: &Bound<'_, PyAny>) -> PyResult<PyTransaction> {
        let text: String = py
            .import("json")?
            .call_method1("dumps", (stored,))?
            .extract()?;
        let stored: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| PyValueError::new_err(e.to_string()))?;
        core(py, self.0.restore(&stored)).map(|tx| PyTransaction(shared(tx)))
    }
}

/// An ownership claim of one object, in the journal of the adaptor.
#[pyclass(frozen, module = "bigip_control._native", name = "Claim")]
pub(crate) struct PyClaim(pub(crate) bigip_control::journal::Claim);

#[pymethods]
impl PyClaim {
    #[getter]
    fn authority(&self) -> String {
        self.0.authority.clone()
    }

    /// The key of the object.
    #[getter]
    fn key(&self) -> Option<PyKey> {
        self.0.object().map(PyKey)
    }

    #[getter]
    fn owner(&self) -> String {
        self.0.owner.clone()
    }

    /// The fields that the owner manages. Empty for the full object.
    #[getter]
    fn managed(&self) -> Vec<String> {
        self.0.managed.clone()
    }

    /// The revision of the object when the owner adopted it.
    #[getter]
    fn revision(&self) -> Option<u64> {
        self.0.revision
    }

    /// The digest of the object when the owner adopted it.
    #[getter]
    fn digest(&self) -> String {
        self.0.digest.clone()
    }

    #[getter]
    fn actor(&self) -> String {
        self.0.actor.clone()
    }

    #[getter]
    fn approval(&self) -> String {
        self.0.approval.clone()
    }

    /// Seconds since 1970 of the adoption.
    #[getter]
    fn at(&self) -> u64 {
        self.0.at
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn __repr__(&self) -> String {
        format!(
            "Claim({}, owner={:?})",
            self.0
                .object()
                .map_or_else(|| self.0.key.to_string(), |k| k.to_string()),
            self.0.owner
        )
    }
}

/// What a load reads: every object of `kind`, the one named `name`, or the
/// `keys`, with each `follow` path.
pub(crate) fn read_of(
    py: Python<'_>,
    device: &blocking::Device,
    kind: Option<&str>,
    name: Option<&str>,
    keys: Option<Vec<PyKey>>,
    follow: Vec<String>,
    whole: bool,
) -> PyResult<Read> {
    let mut read = Read {
        names: keys.unwrap_or_default().into_iter().map(|k| k.0).collect(),
        follow,
        whole,
        ..Read::default()
    };
    match (kind, name) {
        (Some(kind), Some(name)) => read.names.push(core(py, device.key(kind, name))?),
        (Some(kind), None) => read.kind = Some(Kind::new(kind)),
        (None, Some(_)) => {
            return Err(PyValueError::new_err("a name needs its kind"));
        }
        (None, None) if read.names.is_empty() => {
            return Err(PyValueError::new_err("give a kind or keys"));
        }
        (None, None) => {}
    }
    Ok(read)
}

/// The observations of one load. It never changes, and access does no I/O.
#[pyclass(frozen, module = "bigip_control._native", name = "View")]
pub(crate) struct PyView(pub(crate) bigip_control::View);

#[pymethods]
impl PyView {
    #[getter]
    fn authority(&self) -> String {
        self.0.authority().into()
    }

    /// The observation of a key, or `None`.
    fn get(&self, key: &PyKey) -> Option<PyObservation> {
        self.0.observation(&key.0).cloned().map(PyObservation)
    }

    /// Every key.
    fn keys(&self) -> Vec<PyKey> {
        self.0.observations().keys().cloned().map(PyKey).collect()
    }

    /// True when both give the same facts, whatever their sources.
    fn same_facts(&self, other: &Self) -> bool {
        self.0.same_facts(&other.0)
    }

    /// Each field that two drivers of the device give with different
    /// values, in key order, the parts after their object.
    fn differences(&self) -> Vec<PySourceDifference> {
        self.0
            .differences()
            .iter()
            .map(|d| PySourceDifference {
                key: PyKey(d.key.clone()),
                field: d.field.to_owned(),
                kept: d.kept.cloned().map(PyFieldState),
                source: d.source.source.to_string(),
                others: d
                    .others
                    .iter()
                    .map(|(p, s)| (p.source.to_string(), PyFieldState(s.clone())))
                    .collect(),
            })
            .collect()
    }

    fn __len__(&self) -> usize {
        self.0.observations().len()
    }
}

/// One field that two drivers of a device give with different values. The
/// view keeps the value of the first driver in the order of the profile.
#[pyclass(frozen, module = "bigip_control._native", name = "SourceDifference")]
pub(crate) struct PySourceDifference {
    /// The object or the part.
    #[pyo3(get)]
    key: PyKey,
    /// The catalogue name of the field.
    #[pyo3(get)]
    field: String,
    /// The value that the view keeps.
    #[pyo3(get)]
    kept: Option<PyFieldState>,
    /// The driver of the kept value.
    #[pyo3(get)]
    source: String,
    /// The driver and the value of each other driver.
    #[pyo3(get)]
    others: Vec<(String, PyFieldState)>,
}

#[pymethods]
impl PySourceDifference {
    fn __repr__(&self) -> String {
        format!(
            "SourceDifference({:?}, {:?}, {})",
            self.key.0.to_string(),
            self.field,
            self.source
        )
    }
}

/// The pure preview of a transaction.
#[pyclass(frozen, module = "bigip_control._native", name = "Preview")]
pub(crate) struct PyPreview(pub(crate) bigip_control::Preview);

#[pymethods]
impl PyPreview {
    /// The changes: each object, path, value before and desired value.
    #[getter]
    fn changes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json()["differences"])
    }

    /// The units: footprint, writes, guarantee, route and native form.
    #[getter]
    fn units<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let items = self
            .0
            .units
            .iter()
            .map(|u| {
                let item = PyDict::new(py);
                item.set_item("footprint", &u.footprint)?;
                item.set_item("writes", &u.writes)?;
                item.set_item("guarantee", &u.guarantee)?;
                item.set_item("route", &u.route)?;
                item.set_item("native", &u.native)?;
                Ok(item)
            })
            .collect::<PyResult<Vec<_>>>()?;
        PyList::new(py, items)
    }

    /// The inputs that `load` must read.
    #[getter]
    fn requirements(&self) -> Vec<String> {
        self.0
            .requirements
            .iter()
            .map(|bigip_control::Requirement::Read(key)| key.to_string())
            .collect()
    }

    /// The reasons that the change cannot go on, as errors.
    #[getter]
    fn blockers(&self, py: Python<'_>) -> Vec<PyErr> {
        self.0
            .blockers
            .iter()
            .map(|p| raise(py, &CoreError::from(p.clone())))
            .collect()
    }

    /// The steps that have no inverse, each a dict with `code`, `target`
    /// and `reason`. A commit refuses them until `accept_irreversible()`.
    #[getter]
    fn irreversible<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json()["irreversible"])
    }

    /// Each owner that traffic uses and that changes in place, before the
    /// switch: a dict with `target` and `reason`.
    #[getter]
    fn in_place<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json()["in_place"])
    }

    /// The ordered groups, each a dict with `driver` and `keys`: empty when
    /// one driver carries the whole change as one switch. A commit refuses
    /// groups until `accept_ordered()`.
    #[getter]
    fn groups<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json()["groups"])
    }

    /// The codes of the blockers.
    #[getter]
    fn blocker_codes(&self) -> Vec<String> {
        self.0.blockers.iter().map(|p| p.code.clone()).collect()
    }

    /// True with no requirement and no blocker.
    fn is_ready(&self) -> bool {
        self.0.is_ready()
    }

    /// The digest that admission binds.
    #[getter]
    fn digest(&self) -> String {
        self.0.digest()
    }

    /// The whole preview, as JSON values.
    fn as_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        py_json(py, &self.0.to_json())
    }
}

// The transaction.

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
                Ok($crate::front::locked(&self.0)?.request_id().into())
            }

            /// Accepts the steps of the plan that have no inverse, which
            /// `preview().irreversible` lists. Without this, a commit
            /// refuses them with `bigip.qualify.irreversible`.
            fn accept_irreversible(&self) -> PyResult<()> {
                $crate::front::locked(&self.0)?.accept_irreversible();
                Ok(())
            }

            /// Refuses every step that has no inverse, also after an accept,
            /// with `bigip.call.irreversible`.
            fn forbid_irreversible(&self) -> PyResult<()> {
                $crate::front::locked(&self.0)?.forbid_irreversible();
                Ok(())
            }

            /// Accepts an ordered plan: a change that no single driver
            /// carries runs as the groups that `preview().groups` lists,
            /// each in its own native transaction. Without this, a commit
            /// refuses it with `bigip.plan.ordered`.
            fn accept_ordered(&self) -> PyResult<()> {
                $crate::front::locked(&self.0)?.accept_ordered();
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
                $crate::front::locked(&self.0)?.set_hold_limit(limit);
                Ok(())
            }

            /// The typed edit handle of a pool.
            fn edit(&self, key: &$crate::front::PyKey) -> PyResult<$crate::front::PyPoolEdit> {
                $crate::front::pool_edit(&self.0, key)
            }

            /// The generic edit, for a kind that the program does not know.
            fn set(
                &self,
                key: &$crate::front::PyKey,
                path: Vec<String>,
                value: &Bound<'_, PyAny>,
            ) -> PyResult<()> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                let value = $crate::front::value_of(value)?;
                $crate::front::locked(&self.0)?.set(&key.0, &path, value);
                Ok(())
            }

            /// Gives a field back its default.
            fn clear(&self, key: &$crate::front::PyKey, path: Vec<String>) -> PyResult<()> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                $crate::front::locked(&self.0)?.clear(&key.0, &path);
                Ok(())
            }

            /// A value that is known only after another resource applies.
            /// Qualify refuses until a later edit gives the value.
            fn pending(
                &self,
                key: &$crate::front::PyKey,
                path: Vec<String>,
                source: &str,
            ) -> PyResult<()> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                $crate::front::locked(&self.0)?.pending(&key.0, &path, source);
                Ok(())
            }

            /// Creates an object with these fields.
            fn add(&self, key: &$crate::front::PyKey, fields: &Bound<'_, pyo3::types::PyDict>) -> PyResult<()> {
                let mut values = Vec::new();
                for (name, value) in fields.iter() {
                    values.push((name.extract::<String>()?, $crate::front::value_of(&value)?));
                }
                $crate::front::locked(&self.0)?.add(&key.0, values);
                Ok(())
            }

            /// Deletes an object.
            fn delete(&self, key: &$crate::front::PyKey) -> PyResult<()> {
                $crate::front::locked(&self.0)?.delete(&key.0);
                Ok(())
            }

            /// Sets how the change of an owner that traffic uses, a WAF
            /// policy or an access profile, goes into effect: `copy` or
            /// `in-place`. With `in-place` the store and the apply run
            /// before the switch, and `preview().in_place` lists the owner.
            fn activation(&self, key: &$crate::front::PyKey, mode: &str) -> PyResult<()> {
                let mode = bigip_control::Activation::parse(mode).ok_or_else(|| {
                    pyo3::exceptions::PyValueError::new_err(format!(
                        "no activation {mode}: copy or in-place"
                    ))
                })?;
                $crate::front::locked(&self.0)?.activation(&key.0, mode);
                Ok(())
            }

            /// Makes each field in `managed` have its value in `desired`: a
            /// value, `None` for a null, or a `Pending`. A managed field with
            /// no value is cleared, and a field that is not managed does not
            /// change.
            #[pyo3(signature = (key, desired, managed = None))]
            fn converge(
                &self,
                key: &$crate::front::PyKey,
                desired: &Bound<'_, pyo3::types::PyDict>,
                managed: Option<Vec<String>>,
            ) -> PyResult<()> {
                let mut fields = Vec::new();
                for (name, value) in desired.iter() {
                    fields.push((name.extract::<String>()?, $crate::front::desired_of(&value)?));
                }
                let managed = managed
                    .unwrap_or_else(|| fields.iter().map(|(name, _)| name.clone()).collect());
                $crate::front::locked(&self.0)?.converge(&key.0, fields, managed);
                Ok(())
            }

            /// Sets a field for a secret to a token. The value exists only in
            /// the driver, which gets it from the resolver of the providers.
            fn secret(
                &self,
                key: &$crate::front::PyKey,
                path: Vec<String>,
                token: &Bound<'_, PyAny>,
            ) -> PyResult<()> {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                let token = $crate::front::token_of(token)?;
                $crate::front::locked(&self.0)?.secret(&key.0, &path, token);
                Ok(())
            }

            /// The stored form of the preview: its edits, its units and its
            /// digest. It holds no secret. `device.restore()` qualifies it
            /// again in another process.
            fn stored<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
                let stored = $crate::front::locked(&self.0)?.stored();
                $crate::front::py_json(py, &stored)
            }

            /// Every reason why the end result of the edits is not valid.
            /// Pure.
            fn check(&self, py: Python<'_>) -> PyResult<Vec<PyErr>> {
                let problems = $crate::front::locked(&self.0)?.check();
                Ok(problems
                    .into_iter()
                    .map(|p| $crate::front::raise(py, &bigip_control::Error::from(p)))
                    .collect())
            }

            /// The pure preview. It does no I/O.
            fn preview(&self) -> PyResult<$crate::front::PyPreview> {
                Ok($crate::front::PyPreview($crate::front::locked(&self.0)?.preview()))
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

    /// Reads the footprint again and checks it. No effect.
    #[pyo3(signature = (*, timeout = None))]
    fn qualify(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyPreview> {
        self.io(py, timeout, |tx, call| with_draft(tx, call, blocking::Transaction::qualify))
            .map(PyPreview)
    }

    /// Qualifies, admits with the request ID, and returns the run without a
    /// wait.
    #[pyo3(signature = (*, timeout = None))]
    fn submit(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyRun> {
        self.io(py, timeout, submit).map(PyRun)
    }

    /// Submits, then waits for the outcome. After the limit, `tx.run` has
    /// the run, which continues.
    #[pyo3(signature = (*, timeout = None))]
    fn commit(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyCommitOutcome> {
        self.io(py, timeout, commit).map(PyCommitOutcome::new)
    }

    /// Locks, runs each step before the switch, and stops before it. The
    /// handle renews the locks until `commit`, `stop`, its release or the
    /// hold limit.
    #[pyo3(signature = (*, timeout = None))]
    fn prepare(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyPrepared> {
        self.io(py, timeout, |tx, call| with_draft(tx, call, blocking::Transaction::prepare))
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

/// The typed edit handle of a pool in a draft.
pub(crate) fn pool_edit(tx: &Shared, key: &PyKey) -> PyResult<PyPoolEdit> {
    if key.0.kind.path() != "ltm/pool" {
        return Err(PyValueError::new_err(format!(
            "{} has no typed edit handle yet",
            key.0.kind.path()
        )));
    }
    Ok(PyPoolEdit {
        tx: Arc::clone(tx),
        key: key.0.clone(),
    })
}

/// The edit handle of a pool.
#[pyclass(frozen, module = "bigip_control._native", name = "PoolEdit")]
pub(crate) struct PyPoolEdit {
    tx: Shared,
    key: ObjectRef,
}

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
pub(crate) fn draft(
    tx: &Shared,
) -> Result<MutexGuard<'_, blocking::Transaction>, CoreError> {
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

/// Runs I/O on the draft and keeps it locked for the call.
pub(crate) fn with_draft<T>(
    tx: &Shared,
    call: &Call,
    work: impl FnOnce(&mut blocking::Transaction, &Call) -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    let mut guard = draft(tx)?;
    work(&mut guard, call)
}

#[pymethods]
impl PyPoolEdit {
    /// The members, by full name or by a short name in the partition of the
    /// pool.
    #[getter]
    fn members(&self) -> PyMembers {
        PyMembers {
            tx: Arc::clone(&self.tx),
            key: self.key.clone(),
        }
    }
}

/// The members of a pool edit.
#[pyclass(frozen, module = "bigip_control._native", name = "MemberEdits")]
pub(crate) struct PyMembers {
    tx: Shared,
    key: ObjectRef,
}

#[pymethods]
impl PyMembers {
    fn __getitem__(&self, name: &str) -> PyMemberEdit {
        PyMemberEdit {
            tx: Arc::clone(&self.tx),
            key: self.key.clone(),
            name: blocking::member_name(&self.key, name),
        }
    }
}

/// The edit handle of one member.
#[pyclass(frozen, module = "bigip_control._native", name = "MemberEdit")]
pub(crate) struct PyMemberEdit {
    tx: Shared,
    key: ObjectRef,
    name: String,
}

#[pymethods]
impl PyMemberEdit {
    #[getter]
    fn name(&self) -> String {
        self.name.clone()
    }

    /// The ratio that this transaction sets, or `None`.
    #[getter]
    fn ratio(&self) -> PyResult<Option<i64>> {
        let tx = locked(&self.tx)?;
        Ok(tx
            .edits()
            .filter_map(|edit| {
                let bigip_control::Edit::Set { key, path, value } = edit else {
                    return None;
                };
                (key == &self.key
                    && path.0.iter().map(AsRef::as_ref).eq([
                        "members",
                        self.name.as_str(),
                        "ratio",
                    ]))
                .then_some(value)
            })
            .last()
            .and_then(|v| {
                if let Value::Integer(n) = v {
                    Some(*n)
                } else {
                    None
                }
            }))
    }

    #[setter]
    fn set_ratio(&self, ratio: i64) -> PyResult<()> {
        locked(&self.tx)?.set(
            &self.key,
            &["members", self.name.as_str(), "ratio"],
            Value::Integer(ratio),
        );
        Ok(())
    }
}

// Runs.

/// The status of a run, from the journal.
#[pyclass(frozen, module = "bigip_control._native", name = "RunStatus")]
pub(crate) struct PyRunStatus(pub(crate) blocking::RunStatus);

#[pymethods]
impl PyRunStatus {
    #[getter]
    fn id(&self) -> String {
        self.0.id.clone()
    }

    #[getter]
    fn state(&self) -> String {
        self.0.state.clone()
    }

    #[getter]
    fn attempts(&self) -> usize {
        self.0.attempts
    }
}

/// The handle of a durable run.
#[pyclass(frozen, module = "bigip_control._native", name = "Run")]
pub(crate) struct PyRun(pub(crate) blocking::Run);

#[pymethods]
impl PyRun {
    #[getter]
    fn id(&self) -> String {
        self.0.id().into()
    }

    /// The status. It reads only the journal.
    fn status(&self, py: Python<'_>) -> PyResult<PyRunStatus> {
        core(py, self.0.status()).map(PyRunStatus)
    }

    /// Continues the run until it has an outcome or is in doubt.
    #[pyo3(signature = (*, timeout = None))]
    fn outcome(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyCommitOutcome> {
        let run = self.0.clone();
        let handle = self.0.clone();
        wait(
            py,
            timeout,
            false,
            move || Some(handle),
            move |_| run.outcome(&Call::new()),
        )
        .map(PyCommitOutcome::new)
    }

    /// Stops the run at the next safe point.
    fn stop(&self, py: Python<'_>) -> PyResult<PyRunStatus> {
        core(py, self.0.stop()).map(PyRunStatus)
    }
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

    /// Sends the switch, then waits for the outcome.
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

    /// Aborts before the switch and gives up the locks.
    fn stop(&self, py: Python<'_>) -> PyResult<PyRunStatus> {
        let prepared = core(py, self.take())?;
        core(py, prepared.stop()).map(PyRunStatus)
    }
}

/// The outcome of a commit: committed, or satisfied with nothing to own.
#[pyclass(frozen, module = "bigip_control._native", name = "CommitOutcome")]
pub(crate) struct PyCommitOutcome(Mutex<blocking::CommitOutcome>);

impl PyCommitOutcome {
    pub(crate) fn new(outcome: blocking::CommitOutcome) -> Self {
        Self(Mutex::new(outcome))
    }

    fn get(&self) -> MutexGuard<'_, blocking::CommitOutcome> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[pymethods]
impl PyCommitOutcome {
    #[getter]
    fn committed(&self) -> bool {
        self.get().is_committed()
    }

    #[getter]
    fn attempt(&self) -> Option<String> {
        self.get().attempt().map(str::to_owned)
    }

    /// The audit of the commit, or `None`: the unit, the attempt, the
    /// verdict, the read, and the three images of each field.
    #[getter]
    fn audit<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.get().audit().map(|a| py_json(py, a)).transpose()
    }

    #[getter]
    fn run(&self) -> PyRun {
        PyRun(self.get().run().clone())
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
    #[pyo3(signature = (*, timeout = None))]
    fn revert(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<Self> {
        let outcome = self.get().clone();
        wait(
            py,
            timeout,
            false,
            || None,
            move |call| outcome.revert(call),
        )
        .map(Self::new)
    }
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(pool, module)?)?;
    module.add_class::<PyKey>()?;
    module.add_class::<PyFieldState>()?;
    module.add_class::<PyObservation>()?;
    module.add_class::<PyFixture>()?;
    module.add_class::<PyProfile>()?;
    module.add_class::<PyProviders>()?;
    module.add_class::<PyPending>()?;
    module.add_class::<PyPlace>()?;
    module.add_class::<PyAdaptor>()?;
    module.add_class::<PyDevice>()?;
    module.add_class::<PyView>()?;
    module.add_class::<PyClaim>()?;
    module.add_class::<PySourceDifference>()?;
    module.add_class::<PyPreview>()?;
    module.add_class::<PyTransaction>()?;
    module.add_class::<PyPoolEdit>()?;
    module.add_class::<PyMembers>()?;
    module.add_class::<PyMemberEdit>()?;
    module.add_class::<PyRunStatus>()?;
    module.add_class::<PyRun>()?;
    module.add_class::<PyPrepared>()?;
    module.add_class::<PyCommitOutcome>()?;
    Ok(())
}

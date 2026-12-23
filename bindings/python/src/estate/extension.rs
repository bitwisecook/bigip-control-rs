// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The extension of a customer: an allocator, a naming policy, and an estate
//! definition with kinds and functions of the program. The data goes over as
//! JSON values, with the types of `bigip_control.extension`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};

use bigip_control::allocation::{
    Allocation, AllocationProvider, Binding, Candidates, Identity, Proof, Proposal, Query,
};
use bigip_control::application::native::{
    Document, NameFacts, NameRequest, Names, NamingPolicy, PlacementAuthorities, ProposedName,
    compile_for_placement, names_for_placement as names_of,
};
use bigip_control::blocking::Allocations;
use bigip_control::estate::{
    Answer, Change, Demand, Error as EstateError, Estate, Functions, Placement, Snapshot,
};
use bigip_control::{Call, Class, Delivery, Error as CoreError, Problem};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyTuple};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::PyEstateTransaction;
use crate::adaptor::PyAdaptor;
use crate::call::{async_in_sync, call_program, is_async, wait};
use crate::connection::PyProviders;
use crate::error::{core, problem_of_raised};
use crate::fixture::PyFixture;
use crate::value::py_json;

pub(super) fn input<T: DeserializeOwned>(value: &Bound<'_, PyAny>) -> PyResult<T> {
    let text: String = value
        .py()
        .import("bigip_control.extension")?
        .call_method1("_dumps", (value,))?
        .extract()?;
    serde_json::from_str(&text).map_err(|error| PyValueError::new_err(error.to_string()))
}

fn optional<T: DeserializeOwned + Default>(value: Option<&Bound<'_, PyAny>>) -> PyResult<T> {
    value.map_or_else(|| Ok(T::default()), input)
}

pub(super) fn output<'py>(py: Python<'py>, value: &impl Serialize) -> PyResult<Bound<'py, PyAny>> {
    py_json(py, &json!(value))
}

/// What the program raised. A request that raised was possibly delivered,
/// unless an error of the library says that it was not.
pub(super) fn raised(py: Python<'_>, error: &PyErr) -> Problem {
    let problem = problem_of_raised(py, error, "bigip.source.raised");
    let known = py
        .import("bigip_control.errors")
        .and_then(|errors| errors.getattr("BigipError"))
        .and_then(|class| error.value(py).is_instance(&class))
        .unwrap_or(false);
    let delivery = error
        .value(py)
        .getattr("delivery")
        .and_then(|delivery| delivery.extract::<String>());
    problem.delivered(match delivery.as_deref() {
        Ok("not-sent") if known => Delivery::NotSent,
        Ok("answered") if known => Delivery::Answered,
        _ => Delivery::MaybeDelivered,
    })
}

/// An allocator of the program.
struct PyAllocator {
    object: Py<PyAny>,
    identity: Identity,
    repeats: bool,
}

impl PyAllocator {
    fn ask<T: DeserializeOwned>(&self, method: &str, arguments: &[Value]) -> Result<T, Problem> {
        Python::attach(|py| {
            let answer = arguments
                .iter()
                .map(|argument| py_json(py, argument))
                .collect::<PyResult<Vec<_>>>()
                .and_then(|arguments| {
                    let method = self.object.bind(py).getattr(method)?;
                    call_program(&method, &arguments, false)
                })
                .map_err(|error| raised(py, &error))?;
            input(&answer).map_err(|error| {
                Problem::new(
                    Class::Invalid,
                    "bigip.source.answer",
                    format!(
                        "{method} of the allocator {}: {}",
                        self.identity.name,
                        error.value(py)
                    ),
                )
                .delivered(Delivery::MaybeDelivered)
            })
        })
    }
}

impl AllocationProvider for PyAllocator {
    fn identity(&self) -> Identity {
        self.identity.clone()
    }

    fn accepts(&self, version: &str) -> bool {
        version == self.identity.version
            || Python::attach(|py| {
                let accepts = self.object.bind(py).getattr("accepts")?;
                accepts.call1((version,))?.is_truthy()
            })
            .unwrap_or(false)
    }

    fn repeats(&self) -> bool {
        self.repeats
    }

    fn candidates(&self, _: &Call, query: &Query) -> Result<Candidates, Problem> {
        self.ask("candidates", &[json!(query)])
    }

    fn reserve(
        &self,
        _: &Call,
        proposal: &Proposal,
        revision: &str,
        operation: &str,
    ) -> Result<Allocation, Problem> {
        self.ask(
            "reserve",
            &[json!(proposal), json!(revision), json!(operation)],
        )
    }

    fn inspect(&self, _: &Call, operation: &str) -> Result<Allocation, Problem> {
        self.ask("inspect", &[json!(operation)])
    }

    fn renew(&self, _: &Call, held: &Allocation, until: u64) -> Result<Allocation, Problem> {
        self.ask("renew", &[json!(held), json!(until)])
    }

    fn commit(&self, _: &Call, held: &Allocation, to: &Binding) -> Result<Allocation, Problem> {
        self.ask("commit", &[json!(held), json!(to)])
    }

    fn release(&self, _: &Call, held: &Allocation, proof: &Proof) -> Result<Allocation, Problem> {
        self.ask("release", &[json!(held), json!(proof)])
    }
}

#[pymethods]
impl PyProviders {
    /// The providers with an allocator of the program: an object with the
    /// methods of `bigip_control.extension.Allocator`. Each method is sync.
    fn allocator(&self, allocator: &Bound<'_, PyAny>) -> PyResult<Self> {
        for method in [
            "candidates",
            "reserve",
            "inspect",
            "renew",
            "commit",
            "release",
        ] {
            if is_async(&allocator.getattr(method)?, method)? {
                return Err(async_in_sync(allocator.py()));
            }
        }
        let provider = PyAllocator {
            identity: Identity {
                name: allocator.getattr("name")?.extract()?,
                version: allocator.getattr("version")?.extract()?,
            },
            repeats: allocator
                .getattr_opt("repeats")?
                .map_or(Ok(false), |repeats| repeats.is_truthy())?,
            object: allocator.clone().unbind(),
        };
        Ok(Self(self.0.clone().allocator(Arc::new(provider)), self.1))
    }
}

/// The reservations of one allocator, in the journal of the adaptor.
#[pyclass(frozen, module = "bigip_control._native", name = "Allocations")]
pub(crate) struct PyAllocations(Allocations);

impl PyAllocations {
    fn run<'py, T: Serialize + Send + 'static>(
        &self,
        py: Python<'py>,
        timeout: Option<f64>,
        work: impl FnOnce(&Allocations, &Call) -> Result<T, CoreError> + Send + 'static,
    ) -> PyResult<Bound<'py, PyAny>> {
        let allocations = self.0.clone();
        let result = wait(
            py,
            timeout,
            false,
            || None,
            move |call| work(&allocations, call),
        )?;
        output(py, &result)
    }
}

#[pymethods]
impl PyAllocations {
    /// Reads the candidates. It changes nothing.
    #[pyo3(signature = (query, *, timeout = None))]
    fn candidates<'py>(
        &self,
        query: &Bound<'py, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let wanted = input(query)?;
        self.run(query.py(), timeout, move |all, call| {
            all.candidates(call, &wanted)
        })
    }

    /// Reserves the approved allocation, or gives the reservation that this
    /// request already has.
    #[pyo3(signature = (request_id, proposal, revision, *, timeout = None))]
    fn reserve<'py>(
        &self,
        request_id: String,
        proposal: &Bound<'py, PyAny>,
        revision: String,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let wanted = input(proposal)?;
        self.run(proposal.py(), timeout, move |all, call| {
            all.reserve(call, &request_id, &wanted, &revision)
        })
    }

    /// Makes sure that the allocator still has the reservation.
    #[pyo3(signature = (id, *, timeout = None))]
    fn check<'py>(
        &self,
        py: Python<'py>,
        id: String,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, timeout, move |all, call| all.check(call, &id))
    }

    /// Moves the expiry of a tentative reservation to `until`, in seconds
    /// since 1970.
    #[pyo3(signature = (id, until, *, timeout = None))]
    fn renew<'py>(
        &self,
        py: Python<'py>,
        id: String,
        until: u64,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, timeout, move |all, call| all.renew(call, &id, until))
    }

    /// Keeps a reservation until its release. A stage does this itself for
    /// each allocation of `EstateTransaction.use_allocation`.
    #[pyo3(signature = (id, binding, *, timeout = None))]
    fn commit<'py>(
        &self,
        id: String,
        binding: &Bound<'py, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let to = input(binding)?;
        self.run(binding.py(), timeout, move |all, call| {
            all.commit(call, &id, &to)
        })
    }

    /// Inspects each reservation without a proved outcome.
    #[pyo3(signature = (*, timeout = None))]
    fn recover<'py>(&self, py: Python<'py>, timeout: Option<f64>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, timeout, Allocations::recover)
    }

    /// Records the drain if each virtual server that uses the address is
    /// disabled and has no connection.
    #[pyo3(signature = (id, *, timeout = None))]
    fn drain<'py>(
        &self,
        py: Python<'py>,
        id: String,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, timeout, move |all, call| all.drain(call, &id))
    }

    /// Releases a reservation after a read shows that no object has the
    /// address.
    #[pyo3(signature = (id, *, timeout = None))]
    fn release<'py>(
        &self,
        py: Python<'py>,
        id: String,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, timeout, move |all, call| all.release(call, &id))
    }
}

#[pymethods]
impl PyAdaptor {
    /// The reservations of the allocator with this name. No I/O.
    fn allocations(&self, py: Python<'_>, name: &str) -> PyResult<PyAllocations> {
        core(py, self.0.allocations(name)).map(PyAllocations)
    }
}

#[pymethods]
impl PyEstateTransaction {
    /// Compiles a native workload for the units of an estate placement. No
    /// I/O. `authorities` maps each role and unit to its reviewed authority.
    /// `names` has the names from `names_for_placement`, and `values` has the
    /// deferred inputs.
    #[pyo3(signature = (document, placement, authorities, *, names = None, values = None, request_scope = None, accept_irreversible = false))]
    #[expect(
        clippy::too_many_arguments,
        reason = "each is a keyword argument in Python"
    )]
    fn use_placement(
        &self,
        document: &str,
        placement: &Bound<'_, PyAny>,
        authorities: &Bound<'_, PyAny>,
        names: Option<&Bound<'_, PyAny>>,
        values: Option<&Bound<'_, PyAny>>,
        request_scope: Option<String>,
        accept_irreversible: bool,
    ) -> PyResult<()> {
        let py = placement.py();
        let (names, values): (Names, BTreeMap<String, Value>) =
            (optional(names)?, optional(values)?);
        let (placement, authorities) = (input(placement)?, input(authorities)?);
        let workloads = Document::parse(document)
            .and_then(|document| document.supply(&values))
            .and_then(|document| {
                compile_for_placement(&document.with_names(names), &placement, &authorities)
            });
        let mut tx = self.tx.lock().unwrap_or_else(PoisonError::into_inner);
        let used = workloads.map_err(CoreError::from).and_then(|workloads| {
            if request_scope.is_none() && !accept_irreversible {
                return tx.use_workload(&workloads);
            }
            let scope = request_scope.unwrap_or_default();
            tx.use_scoped_workload(&workloads, scope, accept_irreversible)
        });
        core(py, used)
    }

    /// Uses a reservation in this stage, for the objects that get its
    /// address. The stage commits the reservation just before its decision.
    fn use_allocation(&self, id: &str, binding: &Bound<'_, PyAny>) -> PyResult<()> {
        let to = input(binding)?;
        let mut tx = self.tx.lock().unwrap_or_else(PoisonError::into_inner);
        core(binding.py(), tx.use_allocation(id, to))
    }
}

/// An estate definition, with the functions of the program that it names.
#[pyclass(frozen, module = "bigip_control._native", name = "EstateDefinition")]
pub(crate) struct PyDefinition(Estate);

#[pymethods]
impl PyDefinition {
    /// Reads the text form. The definition calls a function by its
    /// `__name__`, with the fixed arguments first and then the question.
    #[staticmethod]
    #[pyo3(signature = (text, *, functions = None))]
    fn loads(
        py: Python<'_>,
        text: &str,
        functions: Option<Vec<Bound<'_, PyAny>>>,
    ) -> PyResult<Self> {
        let mut known = Functions::new();
        for function in functions.unwrap_or_default() {
            let name: String = function.getattr("__name__")?.extract()?;
            if is_async(&function, "__call__")? {
                return Err(async_in_sync(py));
            }
            let function = function.unbind();
            known = known.try_with(name, move |arguments: &[String], question: Value| {
                Python::attach(|py| {
                    let arguments = arguments.iter().map(|argument| json!(argument));
                    let arguments = arguments
                        .chain([question])
                        .map(|argument| py_json(py, &argument))
                        .collect::<PyResult<Vec<_>>>()?;
                    let answer = function.bind(py).call1(PyTuple::new(py, arguments)?)?;
                    input::<Value>(&answer)
                })
            });
        }
        estate(py, Estate::from_text(text, &known)).map(Self)
    }

    /// Writes the text form, without the functions.
    fn dumps(&self, py: Python<'_>) -> PyResult<String> {
        estate(py, self.0.to_text())
    }

    /// Asks the functions about the devices. `answers` has the answers of an
    /// earlier snapshot, which need no function.
    #[pyo3(signature = (*, answers = None))]
    fn snapshot(&self, py: Python<'_>, answers: Option<&Bound<'_, PyAny>>) -> PyResult<PySnapshot> {
        let answers: Vec<Answer> = optional(answers)?;
        let snapshot = py.detach(|| self.0.snapshot(answers));
        estate(py, snapshot).map(PySnapshot)
    }
}

/// An estate after its functions gave an answer.
#[pyclass(frozen, module = "bigip_control._native", name = "EstateSnapshot")]
pub(crate) struct PySnapshot(Snapshot);

#[pymethods]
impl PySnapshot {
    /// Selects the units for the roles of one application. The other fields
    /// of the demand are keyword arguments, such as `labels` and `addresses`.
    #[pyo3(signature = (application, *roles, **demand))]
    fn place<'py>(
        &self,
        py: Python<'py>,
        application: &str,
        roles: &Bound<'py, PyTuple>,
        demand: Option<&Bound<'py, PyDict>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let fields = demand.map_or_else(|| Ok(PyDict::new(py)), PyDictMethods::copy)?;
        fields.set_item("application", application)?;
        fields.set_item("roles", roles)?;
        let demand: Demand = input(&fields)?;
        let placement = py.detach(|| self.0.place(&demand));
        output(py, &estate(py, placement)?)
    }

    /// Compares the changes of a plan with the placement and with the rules.
    fn check(&self, placement: &Bound<'_, PyAny>, changes: &Bound<'_, PyAny>) -> PyResult<()> {
        let py = placement.py();
        let (placement, changes): (Placement, Vec<Change>) = (input(placement)?, input(changes)?);
        let result = py.detach(|| self.0.check(&placement, &changes));
        estate(py, result)
    }

    /// The things of one kind of the program, such as `acme/vip-pool`.
    fn customs<'py>(&self, py: Python<'py>, kind: &str) -> PyResult<Bound<'py, PyAny>> {
        output(py, &self.0.customs(kind).collect::<Vec<_>>())
    }

    /// All answers so far, for `EstateDefinition.snapshot`.
    fn answers<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        output(py, &self.0.answers())
    }
}

/// The exception of a function of the program arrives as it is, with a note.
fn estate<T>(py: Python<'_>, result: Result<T, EstateError>) -> PyResult<T> {
    let error = match result {
        Ok(value) => return Ok(value),
        Err(EstateError::Function {
            name,
            point,
            source,
        }) => match source.downcast::<PyErr>() {
            Ok(error) => {
                let note = format!("in the function {name} ({point}) of the estate");
                error.value(py).call_method1("add_note", (note,))?;
                return Err(*error);
            }
            Err(source) => format!("function {name} ({point}): {source}"),
        },
        Err(error) => error.to_string(),
    };
    let problem = Problem::new(Class::Invalid, "bigip.estate.violations", error);
    core(py, Err(problem.into()))
}

/// The names of the program. Its exception arrives as it is.
struct Policy<'py> {
    object: &'py Bound<'py, PyAny>,
    version: String,
    raised: RefCell<Option<PyErr>>,
}

impl NamingPolicy for Policy<'_> {
    fn version(&self) -> String {
        self.version.clone()
    }

    fn render(&self, request: &NameRequest) -> Result<Option<ProposedName>, Problem> {
        let py = self.object.py();
        output(py, request)
            .and_then(|request| self.object.call_method1("render", (request,)))
            .and_then(|name| input(&name))
            .map_err(|error| {
                let problem = raised(py, &error);
                self.raised.replace(Some(error));
                problem
            })
    }
}

/// Names the components of a document on the selected units of a placement.
/// Give the result to `EstateTransaction.use_placement`, and keep it as
/// `bound` for the next release: a name that is bound does not change with
/// the policy.
#[pyfunction]
#[pyo3(signature = (document, placement, authorities, policy, *, facts = None, bound = None))]
fn names_for_placement<'py>(
    document: &str,
    placement: &Bound<'py, PyAny>,
    authorities: &Bound<'py, PyAny>,
    policy: &Bound<'py, PyAny>,
    facts: Option<&Bound<'py, PyAny>>,
    bound: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let py = policy.py();
    let (facts, bound): (NameFacts, Names) = (optional(facts)?, optional(bound)?);
    let (placement, authorities): (Placement, PlacementAuthorities) =
        (input(placement)?, input(authorities)?);
    let policy = Policy {
        object: policy,
        version: policy.getattr("version")?.extract()?,
        raised: RefCell::default(),
    };
    let names = Document::parse(document).and_then(|document| {
        names_of(&document, &placement, &authorities, &policy, &facts, &bound)
    });
    if let Some(error) = policy.raised.take() {
        return Err(error);
    }
    output(py, &core(py, names.map_err(Into::into))?)
}

#[pymethods]
impl PyFixture {
    /// Adds a virtual server without a pool.
    fn add_listener(&self, name: &str, destination: &str) {
        self.0.add_listener(name, destination);
    }

    /// Sets the state of a virtual server, with the connections of each row
    /// of its statistics.
    fn set_listener(&self, name: &str, enabled: bool, connections: Vec<u64>) -> PyResult<()> {
        let mut state = self.0.state();
        let listener = state
            .listeners
            .get_mut(name)
            .ok_or_else(|| PyValueError::new_err(format!("no virtual server {name}")))?;
        listener.enabled = enabled;
        listener.connections = connections;
        Ok(())
    }

    /// The address and the port of a virtual server.
    fn destination(&self, name: &str) -> Option<String> {
        let state = self.0.state();
        Some(state.listeners.get(name)?.destination.clone())
    }
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<PyAllocations>()?;
    module.add_class::<PyDefinition>()?;
    module.add_class::<PySnapshot>()?;
    module.add_function(wrap_pyfunction!(names_for_placement, module)?)?;
    Ok(())
}

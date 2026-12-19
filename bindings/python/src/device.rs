// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One device and its ownership claims.

use bigip_control::blocking::{self, Place as CorePlace};
use bigip_control::{Kind, ObjectRef, Read};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::call::wait;
use crate::error::core;
use crate::key::PyKey;
use crate::transaction::{PyTransaction, audit_policy, shared};
use crate::view::PyView;

/// One device. Every verb for one device is on it.
#[pyclass(frozen, module = "bigip_control._native", name = "Device")]
pub(crate) struct PyDevice(pub(crate) blocking::Device);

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

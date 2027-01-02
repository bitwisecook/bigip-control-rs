// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One device and its ownership claims.

use std::collections::BTreeMap;

use bigip_control::application::native::{Document, Placement, Workload, compile};
use bigip_control::baseline::ProvisionLevel;
use bigip_control::blocking::{self, Place as CorePlace};
use bigip_control::{Call, Kind, ObjectRef, Read};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::cache::PyCacheStatus;
use crate::call::wait;
use crate::connection::cache_age;
use crate::error::core;
use crate::key::{KindName, Kinds, PyKey};
use crate::report::{baseline, config_sync, made};
use crate::rrd_archive;
use crate::statistics::PyStatistics;
use crate::transaction::{PyTransaction, audit_policy, shared};
use crate::ucs_download::{self, Receipt, Request, Staging};
use crate::view::PyView;

/// The version of a device, as the device gave it.
#[pyclass(frozen, eq, module = "bigip_control._native", name = "DeviceIdentity")]
#[derive(PartialEq)]
pub(crate) struct PyDeviceIdentity(pub(crate) bigip_adaptor::DeviceIdentity);

#[pymethods]
impl PyDeviceIdentity {
    #[getter]
    fn version(&self) -> &str {
        &self.0.version
    }

    #[getter]
    fn build(&self) -> &str {
        &self.0.build
    }

    fn __repr__(&self) -> String {
        format!("DeviceIdentity({:?}, {:?})", self.0.version, self.0.build)
    }
}

/// The copy that traffic uses in the place of an original.
#[pyclass(frozen, eq, module = "bigip_control._native", name = "PresentCopy")]
#[derive(PartialEq)]
pub(crate) struct PyPresentCopy(pub(crate) blocking::PresentCopy);

#[pymethods]
impl PyPresentCopy {
    #[getter]
    fn key(&self) -> PyKey {
        PyKey(self.0.key.clone())
    }

    /// The digest of its state, which changes with each change of the copy.
    #[getter]
    fn version(&self) -> &str {
        &self.0.version
    }

    fn __repr__(&self) -> String {
        format!("PresentCopy({}, {:?})", self.0.key, self.0.version)
    }
}

/// What the account of a device can see.
#[pyclass(frozen, module = "bigip_control._native", name = "Access")]
pub(crate) struct PyAccess(pub(crate) bigip_control::access::Access);

#[pymethods]
impl PyAccess {
    #[getter]
    fn account(&self) -> &str {
        &self.0.account.name
    }

    /// `bash`, `tmsh` or `none`.
    #[getter]
    fn shell(&self) -> &'static str {
        self.0.shell.as_str()
    }

    /// The role in each partition. `all-partitions` is every partition.
    #[getter]
    fn roles(&self) -> BTreeMap<String, String> {
        let roles = self.0.roles.iter();
        roles
            .map(|(partition, role)| (partition.to_string(), role.to_string()))
            .collect()
    }

    #[getter]
    fn sees_all_partitions(&self) -> bool {
        self.0.sees_all_partitions()
    }

    fn __repr__(&self) -> String {
        format!("Access({:?}, {:?})", self.account(), self.roles())
    }
}

/// Selected fields of the running licence report.
#[derive(Debug)]
#[pyclass(frozen, module = "bigip_control._native", name = "LicenseStatus")]
pub(crate) struct PyLicenseStatus(pub(crate) bigip_control::baseline::LicenseStatus);

#[pymethods]
impl PyLicenseStatus {
    #[getter]
    fn licensed_version(&self) -> Option<&str> {
        self.0.licensed_version.as_deref()
    }

    #[getter]
    fn platform_id(&self) -> Option<&str> {
        self.0.platform_id.as_deref()
    }

    #[getter]
    fn license_end_date(&self) -> Option<&str> {
        self.0.license_end_date.as_deref()
    }

    #[getter]
    fn service_check_date(&self) -> Option<&str> {
        self.0.service_check_date.as_deref()
    }
}

/// The state that the device reports for one object of a workload.
#[derive(Debug)]
#[pyclass(frozen, module = "bigip_control._native", name = "ObjectStatus")]
pub(crate) struct PyObjectStatus(bigip_control::status::ObjectStatus);

#[pymethods]
impl PyObjectStatus {
    #[getter]
    fn key(&self) -> PyKey {
        PyKey(self.0.object.clone())
    }

    #[getter]
    fn state(&self) -> &'static str {
        self.0.state.as_str()
    }

    #[getter]
    fn no_status(&self) -> Option<&'static str> {
        self.0
            .state
            .no_status()
            .map(bigip_control::status::NoStatus::as_str)
    }

    #[getter]
    fn availability(&self) -> Option<&str> {
        self.0.availability.as_deref()
    }

    #[getter]
    fn enabled(&self) -> Option<&str> {
        self.0.enabled.as_deref()
    }

    #[getter]
    fn reason(&self) -> Option<&str> {
        self.0.reason.as_deref()
    }

    fn __repr__(&self) -> String {
        format!("<ObjectStatus {} {}>", self.0.object, self.state())
    }
}

/// The report of a workload as a list.
pub(crate) fn status_list(
    py: Python<'_>,
    report: Vec<bigip_control::status::ObjectStatus>,
) -> PyResult<Py<PyAny>> {
    let report = report
        .into_iter()
        .map(|status| Py::new(py, PyObjectStatus(status)))
        .collect::<PyResult<Vec<_>>>()?;
    Ok(report.into_pyobject(py)?.into_any().unbind())
}

/// The device's local readiness evidence.
#[derive(Debug)]
#[pyclass(frozen, module = "bigip_control._native", name = "BaselineReadiness")]
pub(crate) struct PyBaselineReadiness(pub(crate) bigip_control::baseline::Readiness);

#[pymethods]
impl PyBaselineReadiness {
    #[getter]
    fn mcp_phase(&self) -> Option<&str> {
        self.0.mcp_phase.as_deref()
    }

    #[getter]
    fn config(&self) -> Option<bool> {
        self.0.config
    }

    #[getter]
    fn license(&self) -> Option<bool> {
        self.0.license
    }

    #[getter]
    fn provision(&self) -> Option<bool> {
        self.0.provision
    }

    #[getter]
    fn configuration_ready(&self) -> bool {
        self.0.configuration_ready()
    }
}

/// One device. Every verb for one device is on it.
///
/// A method that reads the device waits on the thread of the caller. In a thread
/// with a running event loop it raises `RuntimeError` and sends nothing: use
/// `AsyncDevice` there. `timeout` is a limit in seconds on the wait. At the limit,
/// the method raises `TimeoutError` and the read stops at its next step. A read
/// makes no run, so you can call it again. The methods that make a draft do no I/O.
#[pyclass(frozen, module = "bigip_control._native", name = "Device")]
pub(crate) struct PyDevice(pub(crate) blocking::Device);

#[pymethods]
impl PyDevice {
    #[getter]
    fn authority(&self) -> String {
        self.0.authority().into()
    }

    /// The key of an object of a kind that the program does not know.
    #[expect(clippy::needless_pass_by_value, reason = "PyO3 extracts an owned kind")]
    fn key(&self, py: Python<'_>, kind: KindName, path: &str) -> PyResult<PyKey> {
        core(py, self.0.key(&kind.0, path)).map(PyKey)
    }

    /// The version and the build of the device. It is one small read, so it
    /// also shows whether the device answers.
    #[pyo3(signature = (*, timeout = None))]
    fn identity(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyDeviceIdentity> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let work = move |call: &Call| device.identity(call);
        wait(py, timeout, caller, || None, work).map(PyDeviceIdentity)
    }

    /// Exports verified original RRD bytes from an explicitly qualified provider.
    #[pyo3(signature = (expected, request, provider, *, timeout = None))]
    fn rrd_archive(
        &self,
        py: Python<'_>,
        expected: &Bound<'_, PyAny>,
        request: &Bound<'_, PyAny>,
        provider: Py<PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<Py<PyAny>> {
        let (expected, request) = rrd_archive::arguments(expected, request)?;
        for name in ["origin", "open"] {
            if crate::call::is_async(provider.bind(py), name)? {
                return Err(crate::call::async_in_sync(py));
            }
        }
        let device = self.0.clone();
        let provider = rrd_archive::PythonProvider(provider);
        let archive = wait(
            py,
            timeout,
            false,
            || None,
            move |call| device.rrd_archive_with(call, &expected, request, &provider),
        )?;
        rrd_archive::result(py, &archive)
    }

    /// Streams an acknowledged encrypted UCS into caller-owned private staging.
    #[pyo3(signature = (request, staging, *, max_bytes, timeout = None))]
    fn download_encrypted_ucs(
        &self,
        py: Python<'_>,
        request: &Request,
        staging: &Bound<'_, PyAny>,
        max_bytes: u64,
        timeout: Option<f64>,
    ) -> PyResult<Receipt> {
        crate::call::refuse_in_loop(py)?;
        let call = ucs_download::transfer_call(timeout)?;
        let staging = Staging::new(staging)?;
        let work = || staging.download(&self.0, &call, request, max_bytes);
        if self.0.place() == CorePlace::Caller {
            work()
        } else {
            py.detach(work)
        }
    }

    /// What the account of the first connection can see, or `None` for a device
    /// without an account, such as an archive.
    #[pyo3(signature = (*, timeout = None))]
    fn access(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<Option<PyAccess>> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let work = move |call: &Call| device.access(call);
        Ok(wait(py, timeout, caller, || None, work)?.map(PyAccess))
    }

    /// Loads objects into an immutable view: every object of `kind`, or the
    /// one named `name`, or the `keys`, and every object of each kind that a
    /// `follow` path reaches. `whole` says that the account sees every
    /// partition, so a missing object of a kind read in full is not there.
    /// Reads the source even with a cached driver.
    #[pyo3(signature = (kind = None, name = None, *, keys = None, follow = Vec::new(), whole = false, partial = false, timeout = None))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn load(
        &self,
        py: Python<'_>,
        kind: Option<Kinds>,
        name: Option<&str>,
        keys: Option<Vec<PyKey>>,
        follow: Vec<String>,
        whole: bool,
        partial: bool,
        timeout: Option<f64>,
    ) -> PyResult<PyView> {
        self.load_kept(py, kind, name, 0.0, keys, follow, whole, partial, timeout)
    }

    /// Loads a view allowing kept answers less than `max_age` seconds old.
    /// The cache's own age limit still applies. Zero always reads the source.
    #[pyo3(signature = (kind = None, name = None, *, max_age, keys = None, follow = Vec::new(), whole = false, partial = false, timeout = None))]
    #[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
    fn load_kept(
        &self,
        py: Python<'_>,
        kind: Option<Kinds>,
        name: Option<&str>,
        max_age: f64,
        keys: Option<Vec<PyKey>>,
        follow: Vec<String>,
        whole: bool,
        partial: bool,
        timeout: Option<f64>,
    ) -> PyResult<PyView> {
        let max_age = cache_age(max_age)?;
        let read = read_of(py, &self.0, kind, name, keys, follow, whole, partial)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.load_kept(call, read, max_age),
        )
        .map(PyView)
    }

    /// The key of each object of a kind, without its settings. It reads the
    /// source even with a cached driver.
    #[pyo3(signature = (kind, *, timeout = None))]
    fn names(&self, py: Python<'_>, kind: KindName, timeout: Option<f64>) -> PyResult<Vec<PyKey>> {
        self.names_kept(py, kind, 0.0, timeout)
    }

    /// The key of each object of a kind, allowing kept answers as `load_kept`
    /// does.
    #[pyo3(signature = (kind, *, max_age, timeout = None))]
    fn names_kept(
        &self,
        py: Python<'_>,
        kind: KindName,
        max_age: f64,
        timeout: Option<f64>,
    ) -> PyResult<Vec<PyKey>> {
        let max_age = cache_age(max_age)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let work = move |call: &Call| device.names_kept(call, &kind.0, max_age);
        let keys = wait(py, timeout, caller, || None, work)?;
        Ok(keys.into_iter().map(PyKey).collect())
    }

    /// The copy that traffic uses in the place of a WAF policy or an access
    /// profile, after a change through a copy: its key and its version.
    /// `None` when traffic uses the object itself, or neither.
    #[pyo3(signature = (original, *, timeout = None))]
    fn present_copy(
        &self,
        py: Python<'_>,
        original: PyKey,
        timeout: Option<f64>,
    ) -> PyResult<Option<PyPresentCopy>> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let work = move |call: &Call| device.present_copy(call, &original.0);
        let copy = wait(py, timeout, caller, || None, work)?;
        Ok(copy.map(PyPresentCopy))
    }

    /// What each cache of the device holds, with an inner cache before the
    /// outer one. No I/O to the device.
    fn caches(&self, py: Python<'_>) -> PyResult<Vec<PyCacheStatus>> {
        let caches = core(py, self.0.caches())?;
        Ok(caches.into_iter().map(PyCacheStatus::from).collect())
    }

    /// Empties each cache of the device.
    fn clear_caches(&self, py: Python<'_>) -> PyResult<()> {
        core(py, self.0.clear_caches())
    }

    /// Reads a statistics facet for a kind in the supplied configuration view.
    #[pyo3(signature = (view, kind, *, timeout = None))]
    fn statistics(
        &self,
        py: Python<'_>,
        view: &PyView,
        kind: String,
        timeout: Option<f64>,
    ) -> PyResult<PyStatistics> {
        let (device, view) = (self.0.clone(), view.0.clone());
        let caller = device.place() == CorePlace::Caller;
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.statistics(call, &view, &kind),
        )
        .map(PyStatistics)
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

    /// Probes the configured management account using a bootstrap credential token.
    #[pyo3(signature = (current, *, timeout = None))]
    fn first_contact(
        &self,
        py: Python<'_>,
        current: &Bound<'_, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<(&'static str, u16)> {
        let token = crate::secret::token_of(current)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.first_contact(call, &token),
        )
        .map(bigip_control::baseline::first_contact::CredentialState::parts)
    }

    /// Reads the local MCP phase and readiness flags.
    #[pyo3(signature = (*, timeout = None))]
    fn baseline_readiness(
        &self,
        py: Python<'_>,
        timeout: Option<f64>,
    ) -> PyResult<PyBaselineReadiness> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.baseline_readiness(call),
        )
        .map(PyBaselineReadiness)
    }

    /// Reads a scoped, fresh persistence count over protected tmsh.
    #[pyo3(signature = (query, *, timeout = None))]
    fn persistence_count(
        &self,
        py: Python<'_>,
        query: &crate::persistence::PyPersistenceQuery,
        timeout: Option<f64>,
    ) -> PyResult<crate::persistence::PyPersistenceCount> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let query = query.0.clone();
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.persistence_count(call, &query),
        )
        .map(crate::persistence::PyPersistenceCount)
    }

    /// Reads the running licence report through a protected carrier.
    #[pyo3(signature = (*, timeout = None))]
    fn license_status(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<PyLicenseStatus> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.license_status(call),
        )
        .map(PyLicenseStatus)
    }

    /// Reads this endpoint's view of a `ConfigSync` group.
    #[pyo3(signature = (group, *, timeout = None))]
    fn config_sync_group<'py>(
        &self,
        py: Python<'py>,
        group: String,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let report = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.config_sync_group(call, &group),
        )?;
        config_sync(py, "ConfigSyncGroup", &report)
    }

    /// Reads the management DNS or NTP lists through tmsh.
    #[pyo3(signature = (service, *, timeout = None))]
    fn network_settings<'py>(
        &self,
        py: Python<'py>,
        service: &str,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let service = network_service(service)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let report = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.network_settings(call, service),
        )?;
        baseline(py, "_network_settings", &report)
    }

    /// Drafts replacements of the supplied management DNS or NTP lists. No I/O.
    #[pyo3(signature = (settings, request_id = None))]
    fn network_baseline(
        &self,
        py: Python<'_>,
        settings: &Bound<'_, PyAny>,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        network_baseline(py, &self.0, settings, request_id).map(|tx| PyTransaction(shared(tx)))
    }

    /// Reads the staged image and boot volume inventory through tmsh.
    #[pyo3(signature = (*, timeout = None))]
    fn software_inventory<'py>(
        &self,
        py: Python<'py>,
        timeout: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let report = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.software_inventory(call),
        )?;
        baseline(py, "_software_inventory", &report)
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
    ) -> PyResult<PyTransaction> {
        core(
            py,
            self.0.software_install(image, sha256, volume, request_id),
        )
        .map(|tx| PyTransaction(shared(tx)))
    }

    /// Plans a device baseline provisioning change. No I/O.
    #[pyo3(signature = (module, level, request_id = None))]
    fn provisioning(
        &self,
        py: Python<'_>,
        module: &str,
        level: &str,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        provisioning(py, &self.0, module, level, request_id).map(|tx| PyTransaction(shared(tx)))
    }

    /// Drafts an expired management password replacement. No I/O.
    #[pyo3(signature = (current, replacement, request_id = None))]
    fn first_contact_password(
        &self,
        py: Python<'_>,
        current: &Bound<'_, PyAny>,
        replacement: &Bound<'_, PyAny>,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        first_contact_password(py, &self.0, current, replacement, request_id)
            .map(|tx| PyTransaction(shared(tx)))
    }

    /// Reads the extension and its schema range.
    #[pyo3(signature = (*, timeout = None))]
    fn onboarding_extension(&self, py: Python<'_>, timeout: Option<f64>) -> PyResult<Py<PyAny>> {
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let report = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.onboarding_extension(call),
        )?;
        crate::onboarding::extension(py, report)
    }

    /// Reads the scope of a deployment. It changes nothing.
    #[pyo3(signature = (document, *, timeout = None))]
    fn onboarding_preview(
        &self,
        py: Python<'_>,
        document: &Bound<'_, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<Py<PyAny>> {
        let document = crate::onboarding::document(py, document)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let report = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.onboarding_preview(call, &document),
        )?;
        crate::onboarding::preview(py, report)
    }

    /// Compares the native fields that a document sets with the device.
    #[pyo3(signature = (document, *, timeout = None))]
    fn onboarding_changes(
        &self,
        py: Python<'_>,
        document: &Bound<'_, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<Py<PyAny>> {
        let document = crate::onboarding::document(py, document)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let report = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.onboarding_changes(call, &document),
        )?;
        crate::onboarding::changes(py, report)
    }

    /// Reads one task. It starts no task.
    #[pyo3(signature = (id, *, timeout = None))]
    fn onboarding_task(
        &self,
        py: Python<'_>,
        id: &str,
        timeout: Option<f64>,
    ) -> PyResult<Py<PyAny>> {
        let id = crate::onboarding::task_id(py, id)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let report = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.onboarding_task(call, &id),
        )?;
        crate::onboarding::task(py, report)
    }

    /// Plans a Declarative Onboarding deployment from reviewed JSON and a
    /// versioned document token. No I/O.
    #[pyo3(signature = (reviewed, document, request_id = None))]
    fn onboarding(
        &self,
        py: Python<'_>,
        reviewed: &Bound<'_, PyAny>,
        document: &Bound<'_, PyAny>,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        onboarding(py, &self.0, reviewed, document, request_id).map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        crate::device::extension_package(py, &self.0, action, package, request_id, sha256)
            .map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        crate::device::extension_upgrade(py, &self.0, previous, replacement, request_id, sha256)
            .map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        crate::device::iapps_lx_creation(py, &self.0, name, template, inputs, owner, request_id)
            .map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        crate::device::iapps_lx_input_update(py, &self.0, block_id, inputs, owner, request_id)
            .map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        crate::device::iapps_lx_lifecycle(py, &self.0, block_id, action, owner, request_id)
            .map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        crate::device::iapp_deployment(
            py,
            &self.0,
            name,
            (template, parameters),
            owner,
            request_id,
            false,
        )
        .map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        crate::device::iapp_deployment(
            py,
            &self.0,
            name,
            (template, parameters),
            owner,
            request_id,
            true,
        )
        .map(|tx| PyTransaction(shared(tx)))
    }

    /// Drafts irreversible retirement of one classic iApp service.
    #[pyo3(signature = (name, *, owner, request_id = None))]
    fn iapp_retirement(
        &self,
        py: Python<'_>,
        name: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        iapp_retirement(py, &self.0, name, owner, request_id).map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        crate::as3::workload(py, &self.0, document, tenant, owner, request_id)
            .map(|tx| PyTransaction(shared(tx)))
    }

    /// Plans the removal of an AS3 tenant with its partition. No I/O.
    #[pyo3(signature = (tenant, *, owner, request_id = None))]
    fn as3_retirement(
        &self,
        py: Python<'_>,
        tenant: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        core(py, self.0.as3_retirement(tenant, owner, request_id))
            .map(|tx| PyTransaction(shared(tx)))
    }

    /// Renders a template of FAST on the device. FAST makes no application.
    #[pyo3(signature = (request, *, timeout = None))]
    fn fast_render(
        &self,
        py: Python<'_>,
        request: &Bound<'_, PyAny>,
        timeout: Option<f64>,
    ) -> PyResult<crate::as3::FastApplication> {
        let request = crate::as3::request(py, request)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.fast_render(call, &request),
        )
        .map(crate::as3::FastApplication)
    }

    /// Plans the deployment of an application that FAST rendered. No I/O.
    #[pyo3(signature = (application, *, owner, request_id = None))]
    fn fast_workload(
        &self,
        py: Python<'_>,
        application: &crate::as3::FastApplication,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        core(py, self.0.fast_workload(&application.0, owner, request_id))
            .map(|tx| PyTransaction(shared(tx)))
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
    ) -> PyResult<PyTransaction> {
        core(
            py,
            self.0
                .fast_retirement(tenant, application, owner, request_id),
        )
        .map(|tx| PyTransaction(shared(tx)))
    }

    /// Drafts checked retirement of one Declarative API application. No I/O.
    #[pyo3(signature = (path, *, owner, request_id = None))]
    fn declared_retirement(
        &self,
        py: Python<'_>,
        path: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        crate::device::declared_retirement(py, &self.0, path, owner, request_id)
            .map(|tx| PyTransaction(shared(tx)))
    }

    /// Plans a Declarative API workload from JSON. No I/O.
    #[pyo3(signature = (document, *, owner, request_id = None))]
    fn declared_workload(
        &self,
        py: Python<'_>,
        document: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        crate::device::declared_workload(py, &self.0, document, owner, request_id)
            .map(|tx| PyTransaction(shared(tx)))
    }

    /// Plans a native workload in YAML or JSON with explicit role placement.
    /// The document supplies the workload owner. No I/O.
    #[pyo3(signature = (document, *, placement = None, request_id = None))]
    fn workload(
        &self,
        py: Python<'_>,
        document: &str,
        placement: Option<Placement>,
        request_id: Option<&str>,
    ) -> PyResult<PyTransaction> {
        workload(py, &self.0, document, placement, request_id).map(|tx| PyTransaction(shared(tx)))
    }

    /// Reads the state that the device reports for each object and entry that
    /// a native workload writes. It changes no run.
    #[pyo3(signature = (document, *, placement = None, timeout = None))]
    fn workload_status(
        &self,
        py: Python<'_>,
        document: &str,
        placement: Option<Placement>,
        timeout: Option<f64>,
    ) -> PyResult<Py<PyAny>> {
        let workload = compiled(py, &self.0, document, placement)?;
        let device = self.0.clone();
        let caller = device.place() == CorePlace::Caller;
        let report = wait(
            py,
            timeout,
            caller,
            || None,
            move |call| device.workload_status(call, &workload),
        )?;
        status_list(py, report)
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

pub(crate) fn first_contact_password(
    py: Python<'_>,
    device: &blocking::Device,
    current: &Bound<'_, PyAny>,
    replacement: &Bound<'_, PyAny>,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let current = crate::secret::token_of(current)?;
    let replacement = crate::secret::token_of(replacement)?;
    core(
        py,
        device.first_contact_password(current, replacement, request_id),
    )
}

pub(crate) fn network_service(
    service: &str,
) -> PyResult<bigip_control::baseline::network::Service> {
    bigip_control::baseline::network::Service::parse(service)
        .ok_or_else(|| PyValueError::new_err("the network service must be dns or ntp"))
}

pub(crate) fn network_baseline(
    py: Python<'_>,
    device: &blocking::Device,
    settings: &Bound<'_, PyAny>,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let change = made(py, "bigip_control.baseline", "_network_change", (settings,))?;
    let settings = crate::report::input(&change)?;
    core(py, device.network_baseline(&settings, request_id))
}

pub(crate) fn provisioning(
    py: Python<'_>,
    device: &blocking::Device,
    module: &str,
    level: &str,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let level = ProvisionLevel::parse(level).ok_or_else(|| {
        PyValueError::new_err("the provisioning level must be none, minimum, nominal or dedicated")
    })?;
    core(py, device.provisioning(module, level, request_id))
}

pub(crate) fn onboarding(
    py: Python<'_>,
    device: &blocking::Device,
    reviewed: &Bound<'_, PyAny>,
    document: &Bound<'_, PyAny>,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let reviewed = crate::onboarding::document(py, reviewed)?;
    let token = crate::secret::token_of(document)?;
    core(
        py,
        device.onboarding_deployment(&reviewed, token, request_id),
    )
}

pub(crate) fn extension_package(
    py: Python<'_>,
    device: &blocking::Device,
    action: &str,
    package: &str,
    request_id: Option<&str>,
    sha256: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let action = core(
        py,
        bigip_control::baseline::extensions::Action::for_package(action, package)
            .map_err(Into::into),
    )?;
    extension_draft(py, device, &action, request_id, sha256)
}

pub(crate) fn extension_upgrade(
    py: Python<'_>,
    device: &blocking::Device,
    previous: &str,
    replacement: &str,
    request_id: Option<&str>,
    sha256: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let action = core(
        py,
        bigip_control::baseline::extensions::Action::upgrade(previous, replacement)
            .map_err(Into::into),
    )?;
    extension_draft(py, device, &action, request_id, sha256)
}

fn extension_draft(
    py: Python<'_>,
    device: &blocking::Device,
    action: &bigip_control::baseline::extensions::Action,
    request_id: Option<&str>,
    sha256: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let Some(sha256) = sha256 else {
        return Ok(device.extension_package(action, request_id));
    };
    let digest = core(
        py,
        bigip_control::files::Digest::from_hex(sha256).map_err(Into::into),
    )?;
    core(
        py,
        device.extension_package_with_digest(action, &digest, request_id),
    )
}

pub(crate) fn iapps_lx_creation(
    py: Python<'_>,
    device: &blocking::Device,
    name: &str,
    template: (&str, u64),
    inputs: &Bound<'_, PyAny>,
    owner: &str,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    use bigip_control::application::iapps_lx::{BlockId, ReviewedTemplate};
    let id = core(py, BlockId::parse(template.0).map_err(Into::into))?;
    let template = ReviewedTemplate {
        id,
        generation: template.1,
    };
    let token = crate::secret::token_of(inputs)?;
    core(
        py,
        device.iapps_lx_creation(name, &template, token, owner, request_id),
    )
}

pub(crate) fn iapps_lx_input_update(
    py: Python<'_>,
    device: &blocking::Device,
    block_id: &str,
    inputs: &Bound<'_, PyAny>,
    owner: &str,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    use bigip_control::application::iapps_lx::BlockId;
    let id = core(py, BlockId::parse(block_id).map_err(Into::into))?;
    let token = crate::secret::token_of(inputs)?;
    core(
        py,
        device.iapps_lx_input_update(&id, token, owner, request_id),
    )
}

pub(crate) fn iapps_lx_lifecycle(
    py: Python<'_>,
    device: &blocking::Device,
    block_id: &str,
    action: &str,
    owner: &str,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    use bigip_control::application::iapps_lx::{BlockId, Lifecycle};
    let id = core(py, BlockId::parse(block_id).map_err(Into::into))?;
    let action = Lifecycle::parse(action).ok_or_else(|| {
        PyValueError::new_err("the iApps LX action must be activate, deactivate or delete")
    })?;
    core(
        py,
        device.iapps_lx_lifecycle(&id, action, owner, request_id),
    )
}

pub(crate) fn iapp_deployment(
    py: Python<'_>,
    device: &blocking::Device,
    name: &str,
    (template, parameters): ((&str, u64), &Bound<'_, PyAny>),
    owner: &str,
    request_id: Option<&str>,
    reconfigure: bool,
) -> PyResult<blocking::Transaction> {
    use bigip_control::application::iapps::{Name, ReviewedTemplate};
    let name = core(py, Name::parse(name).map_err(Into::into))?;
    let template = ReviewedTemplate {
        path: template.0.into(),
        generation: template.1,
    };
    let token = crate::secret::token_of(parameters)?;
    let draft = if reconfigure {
        device.iapp_reconfiguration(&name, &template, token, owner, request_id)
    } else {
        device.iapp_creation(&name, &template, token, owner, request_id)
    };
    core(py, draft)
}

pub(crate) fn iapp_retirement(
    py: Python<'_>,
    device: &blocking::Device,
    name: &str,
    owner: &str,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let name = core(
        py,
        bigip_control::application::iapps::Name::parse(name).map_err(Into::into),
    )?;
    core(py, device.iapp_retirement(&name, owner, request_id))
}

pub(crate) fn declared_retirement(
    py: Python<'_>,
    device: &blocking::Device,
    path: &str,
    owner: &str,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    use bigip_control::application::declared::ApplicationPath;
    let path = core(
        py,
        path.parse::<ApplicationPath>().map_err(|why| {
            bigip_control::Problem::new(
                bigip_control::Class::Invalid,
                "bigip.preview.path",
                why.to_string(),
            )
            .into()
        }),
    )?;
    core(py, device.declared_retirement(&path, owner, request_id))
}

pub(crate) fn declared_workload(
    py: Python<'_>,
    device: &blocking::Device,
    document: &str,
    owner: &str,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let declaration = core(
        py,
        bigip_control::application::declared::Declaration::parse(document).map_err(Into::into),
    )?;
    core(
        py,
        device.declared_workload(&declaration, owner, request_id),
    )
}

pub(crate) fn workload(
    py: Python<'_>,
    device: &blocking::Device,
    document: &str,
    placement: Option<Placement>,
    request_id: Option<&str>,
) -> PyResult<blocking::Transaction> {
    let workload = compiled(py, device, document, placement)?;
    core(py, device.workload(&workload, request_id))
}

pub(crate) fn compiled(
    py: Python<'_>,
    device: &blocking::Device,
    document: &str,
    placement: Option<Placement>,
) -> PyResult<Workload> {
    let document = core(py, Document::parse(document).map_err(Into::into))?;
    let placement = placement.unwrap_or_default();
    core(
        py,
        compile(&document, device.authority(), &placement).map_err(Into::into),
    )
}

/// What a load reads: every object of the kinds, the one named `name`, or the
/// `keys`, with each `follow` path.
#[expect(clippy::too_many_arguments, reason = "the keyword arguments of Python")]
pub(crate) fn read_of(
    py: Python<'_>,
    device: &blocking::Device,
    kind: Option<Kinds>,
    name: Option<&str>,
    keys: Option<Vec<PyKey>>,
    follow: Vec<String>,
    whole: bool,
    partial: bool,
) -> PyResult<Read> {
    let mut read = read_of_kinds(kind, keys, follow, whole, partial);
    if let Some(name) = name {
        let mut kinds = std::mem::take(&mut read.kinds).into_iter();
        let (Some(kind), None) = (kinds.next(), kinds.next()) else {
            return Err(PyValueError::new_err("a name needs its kind"));
        };
        read.names.push(core(py, device.key(&kind.path(), name))?);
    }
    if read.kinds.is_empty() && read.names.is_empty() {
        return Err(PyValueError::new_err("give a kind or keys"));
    }
    Ok(read)
}

/// A read without the name of an object, which only a device can check.
pub(crate) fn read_of_kinds(
    kinds: Option<Kinds>,
    keys: Option<Vec<PyKey>>,
    follow: Vec<String>,
    whole: bool,
    partial: bool,
) -> Read {
    let kinds = kinds.map_or_else(Vec::new, |kinds| kinds.0);
    Read {
        kinds: kinds.iter().map(|kind| Kind::new(kind)).collect(),
        names: keys.unwrap_or_default().into_iter().map(|k| k.0).collect(),
        // A program can write the Python name of a field.
        follow: follow
            .into_iter()
            .map(|path| path.replace('_', "-"))
            .collect(),
        whole,
        partial,
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use pyo3::prelude::*;

mod adaptor;
mod aio;
mod as3;
mod association;
mod cache;
mod call;
mod connection;
mod device;
mod document;
mod driver;
mod edit;
mod endpoint;
mod error;
mod estate;
mod exchange;
mod fixture;
mod http_probe;
mod interface;
mod key;
mod logout;
mod logs;
mod node;
mod objects;
mod observation;
mod onboarding;
mod persistence;
mod preview;
mod report;
mod rrd_archive;
mod run;
mod secret;
mod source;
mod statistics;
mod tcp;
mod tls;
mod tls_handshake;
mod tls_inspection;
mod tls_rollout;
mod transaction;
mod ucs_download;
mod value;
mod view;

/// The version of the interface between the package and this module, which
/// goes up with the C ABI in `bindings/c/bigip/call.h`.
const ABI_VERSION: u32 = 2;

#[pymodule(name = "_native")]
fn native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    logout::in_background();
    module.add("ABI_VERSION", ABI_VERSION)?;
    module.add_function(wrap_pyfunction!(invoke_json, module)?)?;
    module.add_function(wrap_pyfunction!(driver::invoke_drivers, module)?)?;
    module.add_function(wrap_pyfunction!(interface::interface_digest, module)?)?;
    module.add_function(wrap_pyfunction!(interface::interface_module, module)?)?;
    module.add_function(wrap_pyfunction!(interface::interface_class, module)?)?;
    module.add_function(wrap_pyfunction!(document::document_module, module)?)?;
    module.add_function(wrap_pyfunction!(document::document_natives, module)?)?;
    module.add_function(wrap_pyfunction!(document::view_named, module)?)?;
    module.add_function(wrap_pyfunction!(driver::invoke_driver, module)?)?;
    module.add_function(wrap_pyfunction!(driver::inventory_rest, module)?)?;
    module.add_function(wrap_pyfunction!(driver::rrd_history_rest, module)?)?;
    module.add_function(wrap_pyfunction!(driver::inventory_snapshot_rest, module)?)?;
    module.add_function(wrap_pyfunction!(driver::inventory_set_rest, module)?)?;
    module.add_class::<driver::PyProjectedSnapshot>()?;
    module.add_class::<driver::PyInventorySet>()?;
    module.add_class::<driver::PyInventoryScan>()?;
    module.add_class::<driver::PyInventoryPage>()?;
    module.add_class::<driver::PyInventoryCursor>()?;
    module.add_class::<objects::ObjectView>()?;
    module.add_class::<objects::ObjectDraft>()?;
    module.add_class::<endpoint::Endpoint>()?;
    module.add_function(wrap_pyfunction!(key::pool, module)?)?;
    module.add_class::<key::PyKey>()?;
    module.add_class::<logs::PyLogReader>()?;
    module.add_class::<observation::PyFieldState>()?;
    module.add_class::<observation::PyObservation>()?;
    module.add_class::<observation::PyObjectClassification>()?;
    module.add_class::<fixture::PyFixture>()?;
    module.add_class::<connection::PyConnection>()?;
    module.add_class::<connection::PyRestDriver>()?;
    module.add_class::<connection::PyListDriver>()?;
    module.add_class::<connection::PyCachedDriver>()?;
    module.add_class::<cache::PyCacheStatus>()?;
    module.add_class::<connection::PyTmshDriver>()?;
    module.add_class::<connection::PyTmctlDriver>()?;
    module.add_class::<connection::PyArchiveDriver>()?;
    module.add_class::<connection::PyTmuiDriver>()?;
    module.add_class::<connection::PyProviders>()?;
    module.add_class::<value::PyPending>()?;
    module.add_class::<source::PyPlace>()?;
    module.add_class::<adaptor::PyAdaptor>()?;
    module.add_class::<device::PyBaselineReadiness>()?;
    module.add_class::<device::PyDeviceIdentity>()?;
    module.add_class::<device::PyPresentCopy>()?;
    module.add_class::<ucs_download::Request>()?;
    module.add_class::<ucs_download::Receipt>()?;
    module.add_class::<device::PyAccess>()?;
    module.add_class::<device::PyLicenseStatus>()?;
    module.add_class::<device::PyObjectStatus>()?;
    module.add_class::<persistence::PyPersistenceQuery>()?;
    module.add_class::<persistence::PyPersistenceCount>()?;
    module.add_class::<device::PyDevice>()?;
    module.add_class::<view::PyView>()?;
    module.add_class::<statistics::PyStatistics>()?;
    module.add_class::<statistics::PyStatisticSample>()?;
    module.add_class::<statistics::PyUnjoinedStatisticRow>()?;
    module.add_class::<statistics::PyRefusedStatistic>()?;
    module.add_class::<device::PyClaim>()?;
    module.add_class::<view::PySourceDifference>()?;
    module.add_class::<preview::PyPreview>()?;
    module.add_class::<transaction::PyTransaction>()?;
    module.add_function(wrap_pyfunction!(edit::member_name, module)?)?;
    module.add_class::<node::PyNode>()?;
    module.add_class::<node::PyFollowed>()?;
    module.add_class::<run::PyRunStatus>()?;
    module.add_class::<run::PyRun>()?;
    module.add_class::<transaction::PyPrepared>()?;
    module.add_class::<run::PyCommitOutcome>()?;
    aio::register(module)?;
    as3::register(module)?;
    estate::register(module)?;
    module.add_function(wrap_pyfunction!(
        tls_handshake::probe_tls_handshake,
        module
    )?)?;
    tls_inspection::register(module)?;
    http_probe::register(module)?;
    module.add_function(wrap_pyfunction!(tcp::read_tcp_connection, module)?)?;
    module.add_function(wrap_pyfunction!(tcp::observe_tls_listener, module)?)?;
    tls_rollout::register(module)?;
    Ok(())
}

#[pyfunction]
fn invoke_json(py: Python<'_>, request: &str) -> PyResult<String> {
    // Some operations wait for a device, and other Python threads must not.
    py.detach(|| bigip_control_protocol::invoke(request))
        .map_err(adaptor::value_error)
}

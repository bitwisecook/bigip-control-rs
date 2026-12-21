// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use pyo3::prelude::*;

mod adaptor;
mod aio;
mod call;
mod connection;
mod device;
mod driver;
mod edit;
mod error;
mod estate;
mod exchange;
mod fixture;
mod graph;
mod interface;
mod key;
mod objects;
mod observation;
mod preview;
mod rollout;
mod run;
mod secret;
mod source;
mod statistics;
mod transaction;
mod value;
mod view;

#[pymodule(name = "_native")]
fn native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(invoke_json, module)?)?;
    module.add_function(wrap_pyfunction!(estate::invoke_connected, module)?)?;
    module.add_function(wrap_pyfunction!(interface::interface_digest, module)?)?;
    module.add_function(wrap_pyfunction!(interface::interface_module, module)?)?;
    module.add_function(wrap_pyfunction!(driver::inspect_rest, module)?)?;
    module.add_function(wrap_pyfunction!(driver::invoke_over, module)?)?;
    module.add_function(wrap_pyfunction!(driver::invoke_tmsh, module)?)?;
    module.add_class::<adaptor::ManagedSession>()?;
    module.add(
        "NativeDriverError",
        module.py().get_type::<adaptor::NativeDriverError>(),
    )?;
    module.add_class::<objects::ObjectView>()?;
    module.add_class::<objects::ObjectDraft>()?;
    module.add_class::<graph::Graph>()?;
    module.add_class::<graph::GraphObject>()?;
    module.add_class::<graph::VirtualServer>()?;
    module.add_class::<graph::Pool>()?;
    module.add_class::<graph::PoolMember>()?;
    module.add_class::<graph::PoolMonitorMode>()?;
    module.add_class::<graph::PoolMonitorPolicy>()?;
    module.add_class::<graph::Endpoint>()?;
    module.add_class::<graph::PoolLink>()?;
    module.add(
        "UnresolvedReferenceError",
        module.py().get_type::<graph::UnresolvedReferenceError>(),
    )?;
    module.add_class::<rollout::FixtureRollout>()?;
    module.add_class::<rollout::RolloutMode>()?;
    module.add_class::<rollout::TrafficWeights>()?;
    module.add_class::<rollout::RolloutOutcome>()?;
    module.add_class::<rollout::WriteReceipt>()?;
    module.add_class::<rollout::ManagedObjectId>()?;
    module.add_function(wrap_pyfunction!(key::pool, module)?)?;
    module.add_class::<key::PyKey>()?;
    module.add_class::<observation::PyFieldState>()?;
    module.add_class::<observation::PyObservation>()?;
    module.add_class::<fixture::PyFixture>()?;
    module.add_class::<connection::PyConnection>()?;
    module.add_class::<connection::PyRestDriver>()?;
    module.add_class::<connection::PyTmshDriver>()?;
    module.add_class::<connection::PyTmctlDriver>()?;
    module.add_class::<connection::PyArchiveDriver>()?;
    module.add_class::<connection::PyTmuiDriver>()?;
    module.add_class::<connection::PyProviders>()?;
    module.add_class::<value::PyPending>()?;
    module.add_class::<source::PyPlace>()?;
    module.add_class::<adaptor::PyAdaptor>()?;
    module.add_class::<device::PyBaselineReadiness>()?;
    module.add_class::<device::PyLicenseStatus>()?;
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
    module.add_class::<edit::PyPoolEdit>()?;
    module.add_class::<edit::PyMembers>()?;
    module.add_class::<edit::PyMemberEdit>()?;
    module.add_class::<run::PyRunStatus>()?;
    module.add_class::<run::PyRun>()?;
    module.add_class::<transaction::PyPrepared>()?;
    module.add_class::<run::PyCommitOutcome>()?;
    aio::register(module)?;
    estate::register(module)?;
    Ok(())
}

#[pyfunction]
fn invoke_json(py: Python<'_>, request: &str) -> PyResult<String> {
    // Some operations wait for a device, and other Python threads must not.
    py.detach(|| bigip_control_protocol::invoke(request))
        .map_err(adaptor::value_error)
}

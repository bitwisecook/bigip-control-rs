// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The simulated device.

use bigip_control::transport::{HttpExchange, HttpRequest};
use bigip_control::{Call, Error as CoreError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyTuple};

use crate::error::raise;
use crate::estate::extension;

/// A simulated device for tests and examples. It answers iControl REST and
/// tmsh `list`, and keeps a log of each request.
#[pyclass(frozen, module = "bigip_control._native", name = "FixtureDevice")]
#[derive(Clone)]
pub(crate) struct PyFixture(pub(crate) bigip_transport_fixture::Device);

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

    /// Adds a firewall policy that is in effect. Each rule accepts the
    /// addresses of one list, as (rule, list). With `on_demand`, the compile
    /// and the deploy each wait for a run.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a Python list arrives by value"
    )]
    fn add_firewall_policy(&self, name: &str, rules: Vec<(String, String)>, on_demand: bool) {
        let rules: Vec<_> = rules
            .iter()
            .map(|(r, l)| (r.as_str(), l.as_str()))
            .collect();
        self.0.add_firewall_policy(name, &rules);
        self.0.state().firewall.on_demand = [on_demand; 2];
    }

    /// The address lists in effect for a rule of a firewall policy.
    fn enforced_lists(&self, policy: &str, rule: &str) -> Vec<String> {
        self.0.enforced_lists(policy, rule)
    }

    /// Adds a virtual server that uses `profile`, so traffic uses it.
    fn serve(&self, virtual_server: &str, profile: &str) {
        self.0
            .add_virtual(virtual_server, &["/Common/http", profile]);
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

    /// Adds a virtual server without a pool.
    fn add_listener(&self, name: &str, destination: &str) {
        extension::add_listener(self, name, destination);
    }

    /// Sets the state of a virtual server, with the connections of each row
    /// of its statistics.
    fn set_listener(&self, name: &str, enabled: bool, connections: Vec<u64>) -> PyResult<()> {
        extension::set_listener(self, name, enabled, connections)
    }

    /// The address and the port of a virtual server.
    fn destination(&self, name: &str) -> Option<String> {
        extension::destination(self, name)
    }
}

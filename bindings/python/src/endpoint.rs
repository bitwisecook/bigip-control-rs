// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The destination of a virtual server, or the endpoint of a pool member.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use bigip_conf_tree::value::{
    Address, Destination, Endpoint as NativeEndpoint, Folder, RouteDomain,
};
use pyo3::{prelude::*, types::PyString};

use crate::adaptor::value_error;

#[pyclass(frozen, from_py_object, module = "bigip_control")]
#[derive(Clone)]
pub(crate) struct Endpoint(Destination);

impl Endpoint {
    pub(crate) fn tcp_endpoint(self) -> Result<bigip_object::Endpoint, bigip_control::Error> {
        let (port, route_domain) = (self.port(), self.route_domain());
        if let (Address::Ip(ip), Some(port), None) = (self.0.address, port, self.0.folder) {
            return Ok(bigip_object::Endpoint {
                address: bigip_object::Address {
                    ip: ip.addr,
                    route_domain,
                },
                port,
            });
        }
        Err(bigip_control::Problem::new(
            bigip_control::Class::Invalid,
            "bigip.transport.request",
            "the TCP endpoint requires a literal unqualified IP address and a port",
        )
        .into())
    }

    pub(crate) fn from_tcp_endpoint(endpoint: bigip_object::Endpoint) -> PyResult<Self> {
        Self::parse(&endpoint.to_string())
    }

    /// What two equal endpoints have in common. The spelling does not count.
    fn parts(&self) -> (Option<&Folder>, String, Option<u32>, Option<u16>) {
        let host = match &self.0.address {
            Address::Ip(ip) => ip.addr.to_string(),
            Address::Fqdn(name) => name.to_string(),
        };
        (
            self.0.folder.as_ref(),
            host,
            self.route_domain(),
            self.port(),
        )
    }
}

#[pymethods]
impl Endpoint {
    /// Return the endpoint for BIG-IP text. The route domain and the port are
    /// optional.
    #[staticmethod]
    fn parse(value: &str) -> PyResult<Self> {
        Destination::parse(value).map(Self).map_err(value_error)
    }

    /// Two endpoints are equal if the folder, the address, the route domain and
    /// the port number are equal. No route domain is not route domain 0.
    fn __eq__(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }

    fn __hash__(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.parts().hash(&mut hasher);
        hasher.finish()
    }

    fn __str__(&self) -> String {
        let wire = self.to_wire();
        match (self.port_spelling(), wire.rsplit_once(':')) {
            (Some(spelling), Some((host, _))) => format!("{host}:{spelling}"),
            _ => wire,
        }
    }

    /// Return the text that BIG-IP uses. An explicit route domain zero stays in
    /// the text.
    fn to_wire(&self) -> String {
        let mut address = self.0.address.clone();
        let scoped_domain = match &mut address {
            Address::Ip(ip) => ip.route_domain.take().map(RouteDomain::new),
            Address::Fqdn(_) => None,
        };
        NativeEndpoint {
            address,
            folder: self.0.folder.clone(),
            route_domain: scoped_domain.or_else(|| self.0.route_domain.clone()),
            port: self.port(),
        }
        .to_string()
    }

    #[getter]
    fn address<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match &self.0.address {
            Address::Ip(ip) => py
                .import("ipaddress")?
                .call_method1("ip_address", (ip.addr.to_string(),)),
            Address::Fqdn(name) => Ok(PyString::new(py, &name.to_string()).into_any()),
        }
    }

    #[getter]
    fn ip<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        match &self.0.address {
            Address::Ip(_) => self.address(py).map(Some),
            Address::Fqdn(_) => Ok(None),
        }
    }

    #[getter]
    fn hostname(&self) -> Option<String> {
        match &self.0.address {
            Address::Ip(_) => None,
            Address::Fqdn(name) => Some(name.to_string()),
        }
    }

    #[getter]
    fn route_domain(&self) -> Option<u32> {
        let scoped_domain = match &self.0.address {
            Address::Ip(ip) => ip.route_domain,
            Address::Fqdn(_) => None,
        };
        scoped_domain.or_else(|| self.0.route_domain.as_ref().map(|domain| domain.id))
    }

    #[getter]
    fn port(&self) -> Option<u16> {
        self.port_spelling().map(|_| self.0.port.port)
    }

    #[getter]
    fn port_spelling(&self) -> Option<&str> {
        (!self.0.port.spelling.is_empty()).then_some(&self.0.port.spelling)
    }

    #[getter]
    fn folder<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0
            .folder
            .as_ref()
            .map(|folder| {
                py.import("bigip_control.model")?
                    .getattr("Folder")?
                    .call1((folder.to_string(),))
            })
            .transpose()
    }

    #[getter]
    fn partition<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.folder(py)?
            .map(|folder| folder.getattr("partition"))
            .transpose()
    }
}

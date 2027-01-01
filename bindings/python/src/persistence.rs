// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{net::IpAddr, num::NonZeroU16, time::SystemTime};

use bigip_control::stats::persistence::{PersistenceAddress, PersistenceCount, PersistenceQuery};
use pyo3::prelude::*;

/// A scoped native persistence lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
#[pyclass(
    frozen,
    eq,
    module = "bigip_control._native",
    name = "PersistenceQuery"
)]
pub(crate) struct PyPersistenceQuery(pub(crate) PersistenceQuery);

fn address(ip: &Bound<'_, PyAny>, route_domain: Option<u32>) -> PyResult<PersistenceAddress> {
    let ip = ip.str()?.to_cow()?.parse().map_err(|_| {
        pyo3::exceptions::PyValueError::new_err(
            "use an IP address with route_domain as a separate argument",
        )
    })?;
    Ok(PersistenceAddress { ip, route_domain })
}

#[pymethods]
impl PyPersistenceQuery {
    #[staticmethod]
    #[pyo3(signature = (ip, *, route_domain = None))]
    fn client(ip: &Bound<'_, PyAny>, route_domain: Option<u32>) -> PyResult<Self> {
        Ok(Self(PersistenceQuery::Client {
            address: address(ip, route_domain)?,
        }))
    }

    #[staticmethod]
    #[pyo3(signature = (ip, *, route_domain = None))]
    fn node(ip: &Bound<'_, PyAny>, route_domain: Option<u32>) -> PyResult<Self> {
        Ok(Self(PersistenceQuery::Node {
            address: address(ip, route_domain)?,
        }))
    }

    #[staticmethod]
    #[pyo3(signature = (pool, ip, port, *, route_domain = None))]
    fn pool_member(
        pool: String,
        ip: &Bound<'_, PyAny>,
        port: NonZeroU16,
        route_domain: Option<u32>,
    ) -> PyResult<Self> {
        Ok(Self(PersistenceQuery::PoolMember {
            pool,
            address: address(ip, route_domain)?,
            port,
        }))
    }

    #[getter]
    fn by(&self) -> &'static str {
        match self.0 {
            PersistenceQuery::Client { .. } => "client",
            PersistenceQuery::Node { .. } => "node",
            PersistenceQuery::PoolMember { .. } => "pool_member",
        }
    }

    #[getter]
    fn ip(&self) -> IpAddr {
        self.address().ip
    }

    #[getter]
    fn route_domain(&self) -> Option<u32> {
        self.address().route_domain
    }

    #[getter]
    fn pool(&self) -> Option<&str> {
        match &self.0 {
            PersistenceQuery::PoolMember { pool, .. } => Some(pool.as_str()),
            _ => None,
        }
    }

    #[getter]
    fn port(&self) -> Option<u16> {
        match self.0 {
            PersistenceQuery::PoolMember { port, .. } => Some(port.get()),
            _ => None,
        }
    }
}

impl PyPersistenceQuery {
    fn address(&self) -> PersistenceAddress {
        match self.0 {
            PersistenceQuery::Client { address }
            | PersistenceQuery::Node { address }
            | PersistenceQuery::PoolMember { address, .. } => address,
        }
    }
}

/// A complete native summary. Persistence keys are absent from this type.
#[derive(Debug)]
#[pyclass(frozen, module = "bigip_control._native", name = "PersistenceCount")]
pub(crate) struct PyPersistenceCount(pub(crate) PersistenceCount);

#[pymethods]
impl PyPersistenceCount {
    #[getter]
    fn member(&self) -> &str {
        &self.0.device.member
    }

    #[getter]
    fn version(&self) -> &str {
        &self.0.device.version
    }

    #[getter]
    fn build(&self) -> &str {
        &self.0.device.build
    }

    #[getter]
    fn query(&self) -> PyPersistenceQuery {
        PyPersistenceQuery(self.0.query.clone())
    }

    #[getter]
    fn read_started_at(&self) -> SystemTime {
        self.0.read_started_at
    }

    #[getter]
    fn records(&self) -> u64 {
        self.0.records
    }
}

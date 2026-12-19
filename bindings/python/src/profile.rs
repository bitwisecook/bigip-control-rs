// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! How to reach a device, and the providers of an adaptor.

use std::sync::Arc;

use bigip_control::blocking::{Profile as CoreProfile, Providers as CoreProviders};
use pyo3::prelude::*;

use crate::call::is_async;
use crate::error::core;
use crate::exchange::PyExchange;
use crate::fixture::PyFixture;
use crate::secret::PyResolver;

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

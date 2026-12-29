// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Connections, the drivers over them, and the providers of an adaptor.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bigip_control::blocking::{
    CacheOptions, Driver, ListDriver, ListRule, Providers as CoreProviders,
};
use bigip_control::credential::{CredentialProvider, Password};
use bigip_control::driver::{archive, rest, tmctl, tmsh};
use bigip_control::transport::{Connection, https};
use bigip_control::{Call, Class, Problem};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

use crate::adaptor::value_error;
use crate::call::{call_program, is_async};
use crate::error::core;
use crate::estate::extension;
use crate::exchange::PyExchange;
use crate::fixture::PyFixture;
use crate::secret::{PyResolver, token_of};

/// The transport to one authority. It holds no password: at each login it
/// asks the credentials function of the providers.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "Connection"
)]
#[derive(Clone)]
pub(crate) struct PyConnection(pub(crate) Connection, pub(crate) bool);

#[pymethods]
impl PyConnection {
    /// HTTPS to a management authority, such as `bigip.example:443`, for
    /// one account.
    ///
    /// The certificate of the device must come from a public certificate
    /// authority. `ca_file` or `ca_pem` gives your own authorities, such as
    /// that of your company, as a PEM file or PEM text. Then only those are
    /// trusted. The certificate must have the name or the address that you
    /// connect to in its subject alternative name.
    #[staticmethod]
    #[pyo3(signature = (authority, account, *, verify_tls = true, ca_file = None, ca_pem = None))]
    #[expect(clippy::needless_pass_by_value, reason = "PyO3 gives an owned path")]
    fn https(
        py: Python<'_>,
        authority: &str,
        account: &str,
        verify_tls: bool,
        ca_file: Option<PathBuf>,
        ca_pem: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let pem = match ca_pem {
            None => None,
            Some(text) => Some(match text.extract::<String>() {
                Ok(text) => text.into_bytes(),
                Err(_) => text.extract::<Vec<u8>>()?,
            }),
        };
        let ca = https::CaCertificates::from_options(ca_file.as_deref(), pem.as_deref());
        let ca = core(py, ca.map_err(|error| error.problem().into()))?;
        let options = https::Options {
            verify_tls,
            ca,
            ..Default::default()
        };
        core(py, Connection::https(authority, account, &options)).map(|c| Self(c, false))
    }

    /// SSH to an authority, such as `bigip.example` or `bigip.example:2222`,
    /// for one account, with an OpenSSH known-hosts file.
    #[staticmethod]
    fn ssh(py: Python<'_>, authority: &str, account: &str, known_hosts: PathBuf) -> PyResult<Self> {
        core(py, Connection::ssh(authority, account, known_hosts)).map(|c| Self(c, false))
    }

    /// The device shell and tmsh through the iControl REST driver of an
    /// HTTPS connection.
    #[staticmethod]
    fn shell_over_rest(py: Python<'_>, https: &Self) -> PyResult<Self> {
        core(py, Connection::shell_over_rest(&https.0)).map(|c| Self(c, https.1))
    }

    /// The `/mgmt/tm/asm` routes through the device shell of a connection,
    /// for `TmshDriver(..., asm=...)`.
    #[staticmethod]
    fn asm_shell(py: Python<'_>, shell: &Self) -> PyResult<Self> {
        core(py, Connection::asm_shell(&shell.0)).map(|c| Self(c, shell.1))
    }

    /// A local file, such as a UCS or an SCF. It is read when a driver asks.
    #[staticmethod]
    fn file(path: PathBuf) -> Self {
        Self(Connection::file(path), false)
    }

    /// Bytes in memory, such as an archive, with a name for provenance.
    #[staticmethod]
    #[pyo3(name = "bytes")]
    fn from_bytes(name: &str, content: Vec<u8>) -> Self {
        Self(Connection::bytes(name, content), false)
    }

    /// The fixture device, for tests: iControl REST and tmsh.
    #[staticmethod]
    fn fixture(device: &PyFixture) -> Self {
        Self(Connection::fixture(device.0.clone()), false)
    }

    /// iControl REST through an object with `send(request)`, sync or async.
    /// Preserve any supplied Authorization header and keep it out of logs.
    /// A `FixtureDevice` gives its iControl REST.
    #[staticmethod]
    fn exchange(driver: &Bound<'_, PyAny>) -> PyResult<Self> {
        if let Ok(fixture) = driver.cast::<PyFixture>() {
            return Ok(Self(Connection::exchange(fixture.get().0.clone()), false));
        }
        Ok(Self(
            Connection::exchange(PyExchange(driver.clone().unbind())),
            is_async(driver, "send")?,
        ))
    }

    /// A copy for another account. A driver reads the roles of the account
    /// at the first qualify, and refuses what they do not permit. HTTPS and
    /// SSH log in as it.
    fn with_account(&self, account: &str) -> Self {
        Self(self.0.clone().with_account(account), self.1)
    }

    /// A copy with the management authority of a caller-supplied exchange.
    fn with_authority(&self, py: Python<'_>, authority: &str) -> PyResult<Self> {
        core(py, self.0.clone().with_authority(authority)).map(|c| Self(c, self.1))
    }

    /// The kind, such as `https`, `ssh`, `file` or `exchange`.
    #[getter]
    fn kind(&self) -> String {
        self.0.kind().to_owned()
    }

    /// The authority, if the connection has one.
    #[getter]
    fn authority(&self) -> Option<String> {
        self.0.authority().map(str::to_owned)
    }

    /// The account, if the connection has one.
    #[getter]
    fn account(&self) -> Option<String> {
        self.0.account().map(str::to_owned)
    }
}

/// A driver for the adaptor, and whether a function of it is async.
#[derive(Clone)]
pub(crate) struct Entry(Driver, bool);

fn named(driver: Driver, name: Option<&str>) -> Driver {
    match name {
        Some(name) => driver.named(name),
        None => driver,
    }
}

fn with_tmui(driver: Driver, tmui: Option<PyTmuiDriver>) -> (Driver, bool) {
    match tmui {
        Some(PyTmuiDriver(https)) => (driver.with_tmui(https.0), https.1),
        None => (driver, false),
    }
}

/// The iControl REST driver over a connection.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "RestDriver"
)]
#[derive(Clone)]
pub(crate) struct PyRestDriver(Entry, PyConnection);

impl PyRestDriver {
    pub(crate) fn primary_connection(&self) -> &PyConnection {
        &self.1
    }
}

#[pymethods]
impl PyRestDriver {
    /// Reads and writes through iControl REST. `tmui` writes the items that
    /// only the Configuration utility writes.
    #[new]
    #[pyo3(signature = (connection, *, tmui = None, name = None))]
    fn new(connection: PyConnection, tmui: Option<PyTmuiDriver>, name: Option<&str>) -> Self {
        let driver = Driver::from(rest::RestDriver::new(connection.0.clone()));
        let (driver, slow) = with_tmui(named(driver, name), tmui);
        Self(Entry(driver, connection.1 || slow), connection)
    }

    /// The connection of the driver.
    #[getter]
    fn connection(&self) -> PyConnection {
        self.1.clone()
    }
}

/// The tmsh driver over a connection.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "TmshDriver"
)]
#[derive(Clone)]
pub(crate) struct PyTmshDriver(Entry, PyConnection);

impl PyTmshDriver {
    pub(crate) fn primary_connection(&self) -> &PyConnection {
        &self.1
    }
}

#[pymethods]
impl PyTmshDriver {
    /// Reads and writes through tmsh. `asm` carries the `/mgmt/tm/asm`
    /// routes, such as `Connection.asm_shell(shell)`. `shell` is a shell of
    /// the same device, for `ZoneRunner`. `tmui` is as for `RestDriver`.
    #[new]
    #[pyo3(signature = (connection, *, tmui = None, asm = None, shell = None, name = None))]
    fn new(
        connection: PyConnection,
        tmui: Option<PyTmuiDriver>,
        asm: Option<PyConnection>,
        shell: Option<PyConnection>,
        name: Option<&str>,
    ) -> Self {
        let driver = Driver::from(tmsh::TmshDriver::new(connection.0.clone()));
        let (mut driver, mut slow) = with_tmui(named(driver, name), tmui);
        if let Some(asm) = asm {
            slow |= asm.1;
            driver = driver.with_asm(asm.0);
        }
        if let Some(shell) = shell {
            slow |= shell.1;
            driver = driver.with_shell(shell.0);
        }
        Self(Entry(driver, connection.1 || slow), connection)
    }

    /// The connection of the driver.
    #[getter]
    fn connection(&self) -> PyConnection {
        self.1.clone()
    }
}

/// The statistics-only tmctl driver over a shell connection.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "TmctlDriver"
)]
#[derive(Clone)]
pub(crate) struct PyTmctlDriver(Entry, PyConnection);

#[pymethods]
impl PyTmctlDriver {
    #[new]
    #[pyo3(signature = (connection, *, name = None))]
    fn new(connection: PyConnection, name: Option<&str>) -> Self {
        let driver = Driver::from(tmctl::TmctlDriver::new(connection.0.clone()));
        Self(Entry(named(driver, name), connection.1), connection)
    }

    #[getter]
    fn connection(&self) -> PyConnection {
        self.1.clone()
    }
}

/// The archive driver over a connection: read-only.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "ArchiveDriver"
)]
#[derive(Clone)]
pub(crate) struct PyArchiveDriver(Entry, PyConnection);

impl PyArchiveDriver {
    pub(crate) fn driver(&self) -> &Driver {
        &self.0.0
    }

    pub(crate) fn is_async(&self) -> bool {
        self.0.1
    }
}

#[pymethods]
impl PyArchiveDriver {
    /// Reads a UCS, SCF or `QKView`. A passphrase token is resolved by the adaptor's
    /// providers only when the archive is encrypted.
    #[new]
    #[pyo3(signature = (connection, *, format = None, passphrase = None, name = None))]
    fn new(
        connection: PyConnection,
        format: Option<&str>,
        passphrase: Option<&Bound<'_, PyAny>>,
        name: Option<&str>,
    ) -> PyResult<Self> {
        let format = format
            .map(archive::parse_format)
            .transpose()
            .map_err(value_error)?;
        let passphrase = passphrase.map(token_of).transpose()?;
        let driver = Driver::archive(
            &archive::ArchiveDriver::new(connection.0.clone()),
            format,
            passphrase,
        );
        Ok(Self(Entry(named(driver, name), connection.1), connection))
    }

    /// The connection of the driver.
    #[getter]
    fn connection(&self) -> PyConnection {
        self.1.clone()
    }
}

/// The tmui driver over an HTTPS connection, for `RestDriver(..., tmui=...)`
/// and `TmshDriver(..., tmui=...)`.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "TmuiDriver"
)]
#[derive(Clone)]
pub(crate) struct PyTmuiDriver(PyConnection);

#[pymethods]
impl PyTmuiDriver {
    /// Logs in to the Configuration utility with the account of the
    /// connection.
    #[new]
    fn new(connection: PyConnection) -> Self {
        Self(connection)
    }

    /// The connection of the driver.
    #[getter]
    fn connection(&self) -> PyConnection {
        self.0.clone()
    }
}

/// An ordered composition of drivers for one adaptor authority.
#[pyclass(frozen, module = "bigip_control.driver", name = "ListDriver")]
pub(crate) struct PyListDriver(Entry);

#[pymethods]
impl PyListDriver {
    /// Owns the children in the given order. A child can itself be a list or
    /// a cached driver. `Adaptor.open` checks the completed tree.
    #[new]
    #[pyo3(signature = (drivers, *, rule))]
    fn new(drivers: &Bound<'_, PyAny>, rule: &str) -> PyResult<Self> {
        let rule = match rule {
            "ordered" => ListRule::Ordered,
            _ => return Err(PyValueError::new_err("rule must be 'ordered'")),
        };
        compose(drivers, rule).map(Self)
    }
}

/// A configuration read cache for one driver or composition.
#[pyclass(frozen, module = "bigip_control.driver", name = "CachedDriver")]
pub(crate) struct PyCachedDriver(Entry);

#[pymethods]
impl PyCachedDriver {
    /// Limits cache age in seconds and optionally limits approximate memory
    /// in bytes. Use `Device.load_kept` to accept an answer from the cache.
    #[new]
    #[pyo3(signature = (driver, *, max_age, max_bytes = None))]
    fn new(driver: &Bound<'_, PyAny>, max_age: f64, max_bytes: Option<usize>) -> PyResult<Self> {
        let Entry(driver, is_async) = entry(driver)?;
        let options = CacheOptions::new(cache_age(max_age)?);
        let options = match max_bytes {
            Some(bytes) => options.max_bytes(bytes),
            None => options,
        };
        Ok(Self(Entry(driver.cached(options), is_async)))
    }
}

pub(crate) fn cache_age(seconds: f64) -> PyResult<Duration> {
    Duration::try_from_secs_f64(seconds)
        .map_err(|_| PyValueError::new_err("max_age must be a finite number of seconds, 0 or more"))
}

fn entry(value: &Bound<'_, PyAny>) -> PyResult<Entry> {
    if let Ok(d) = value.cast::<PyListDriver>() {
        return Ok(d.get().0.clone());
    }
    if let Ok(d) = value.cast::<PyCachedDriver>() {
        return Ok(d.get().0.clone());
    }
    if let Ok(d) = value.cast::<PyRestDriver>() {
        return Ok(d.get().0.clone());
    }
    if let Ok(d) = value.cast::<PyTmshDriver>() {
        return Ok(d.get().0.clone());
    }
    if let Ok(d) = value.cast::<PyTmctlDriver>() {
        return Ok(d.get().0.clone());
    }
    if let Ok(d) = value.cast::<PyArchiveDriver>() {
        return Ok(d.get().0.clone());
    }
    if let Ok(connection) = value.cast::<PyConnection>() {
        return Ok(Entry(connection.get().0.clone().into(), connection.get().1));
    }
    if value.cast::<PyTmuiDriver>().is_ok() {
        return Err(PyTypeError::new_err(
            "a TmuiDriver goes to RestDriver(..., tmui=...) or TmshDriver(..., tmui=...)",
        ));
    }
    Err(PyTypeError::new_err(format!(
        "expected a Connection, RestDriver, TmshDriver, TmctlDriver, ArchiveDriver, ListDriver or CachedDriver, not {}",
        value.get_type().name()?
    )))
}

fn compose(drivers: &Bound<'_, PyAny>, rule: ListRule) -> PyResult<Entry> {
    let entries = drivers
        .try_iter()?
        .map(|item| entry(&item?))
        .collect::<PyResult<Vec<_>>>()?;
    let is_async = entries.iter().any(|entry| entry.1);
    let list = ListDriver::new(entries.into_iter().map(|entry| entry.0), rule);
    Ok(Entry(list.into(), is_async))
}

/// The driver of one authority, including the legacy list or tuple form.
/// The flag says if any child needs asynchronous Python callbacks.
pub(crate) fn drivers_of(value: &Bound<'_, PyAny>) -> PyResult<(Driver, bool)> {
    let Entry(driver, is_async) =
        if value.is_instance_of::<PyList>() || value.is_instance_of::<PyTuple>() {
            compose(value, ListRule::Ordered)?
        } else {
            entry(value)?
        };
    Ok((driver, is_async))
}

/// A credentials function of the program: `(authority, account)` gives the
/// password, or `None`.
struct PyCredentials(Py<PyAny>);

impl CredentialProvider for PyCredentials {
    fn resolve(&self, call: &Call, authority: &str, account: &str) -> Result<Password, Problem> {
        call.check()?;
        // The error of the program can repeat the password, so it is not kept.
        let failed = || {
            Problem::new(
                Class::Unauthenticated,
                "bigip.credentials.failed",
                format!("the credentials function gave no password for {account} on {authority}"),
            )
            .device(authority)
        };
        Python::attach(|py| {
            let arguments = [
                authority
                    .into_pyobject(py)
                    .map_err(|_| failed())?
                    .into_any(),
                account.into_pyobject(py).map_err(|_| failed())?.into_any(),
            ];
            let found = call_program(self.0.bind(py), &arguments, false).map_err(|_| failed())?;
            if found.is_none() {
                return Err(failed());
            }
            let secret = py.import("bigip_control.secret").map_err(|_| failed())?;
            let value = secret.getattr("SecretValue").map_err(|_| failed())?;
            let found = if found.is_instance(&value).map_err(|_| failed())? {
                found
            } else {
                value.call1((found,)).map_err(|_| failed())?
            };
            let bytes: Vec<u8> = found
                .call_method0("reveal_bytes")
                .and_then(|b| b.extract())
                .map_err(|_| failed())?;
            found.call_method0("clear").map_err(|_| failed())?;
            let value = bigip_control::secret::SecretValue::from(bytes);
            let text = value.reveal_text().map_err(|_| failed())?;
            Ok(Password::new(text))
        })
    }
}

/// The providers of an adaptor: the journal, the resolver of secrets and the
/// credentials function.
#[pyclass(
    frozen,
    from_py_object,
    module = "bigip_control._native",
    name = "Providers"
)]
#[derive(Clone)]
pub(crate) struct PyProviders(pub(crate) CoreProviders, pub(crate) bool);

impl PyProviders {
    fn with_credentials(&self, function: &Bound<'_, PyAny>) -> PyResult<Self> {
        let provider: Arc<dyn CredentialProvider> =
            Arc::new(PyCredentials(function.clone().unbind()));
        Ok(Self(
            self.0.clone().credentials(provider),
            self.1
                || function
                    .py()
                    .import("bigip_control._calls")?
                    .call_method1("is_async", (function,))?
                    .extract::<bool>()?,
        ))
    }

    fn with_secrets(&self, resolver: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(
            self.0
                .clone()
                .secrets(Arc::new(PyResolver(resolver.clone().unbind()))),
            self.1 || is_async(resolver, "resolve")?,
        ))
    }
}

#[pymethods]
impl PyProviders {
    /// A journal in memory, with the credentials function and the secret
    /// resolver, if given.
    #[new]
    #[pyo3(signature = (*, credentials = None, secrets = None))]
    fn new(
        credentials: Option<&Bound<'_, PyAny>>,
        secrets: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let mut providers = Self(CoreProviders::in_memory(), false);
        if let Some(function) = credentials {
            providers = providers.with_credentials(function)?;
        }
        if let Some(resolver) = secrets {
            providers = providers.with_secrets(resolver)?;
        }
        Ok(providers)
    }

    /// A journal in memory, for previews, tests and examples.
    #[staticmethod]
    fn in_memory() -> Self {
        Self(CoreProviders::in_memory(), false)
    }

    /// A durable journal in a directory. Every live write has one.
    ///
    /// On Unix, `namespace` binds the journal to an existing directory outside
    /// the journal. Every participating process must see the same namespace
    /// and journal directories.
    #[staticmethod]
    #[pyo3(signature = (directory, *, namespace = None))]
    fn journal(py: Python<'_>, directory: PathBuf, namespace: Option<PathBuf>) -> PyResult<Self> {
        let providers = match namespace {
            None => CoreProviders::journal(directory),
            #[cfg(unix)]
            Some(namespace) => CoreProviders::scoped_journal(directory, namespace),
            #[cfg(not(unix))]
            Some(_) => Err(Problem::new(
                Class::Unsupported,
                "bigip.journal.estate",
                "a scoped journal requires a Unix filesystem",
            )
            .into()),
        };
        core(py, providers).map(|p| Self(p, false))
    }

    /// The providers with a secret resolver: an object with
    /// `resolve(lookup)`, or a function. The driver calls it in this process
    /// just before it sends a change with a token.
    fn secrets(&self, resolver: &Bound<'_, PyAny>) -> PyResult<Self> {
        self.with_secrets(resolver)
    }

    /// The providers with a credentials function: `(authority, account)`
    /// gives the password as a `str` or a `SecretValue`, or `None`. A
    /// connection asks it at each login, and keeps no password. When the
    /// adaptor opens, each connection without one gets it.
    fn credentials(&self, function: &Bound<'_, PyAny>) -> PyResult<Self> {
        self.with_credentials(function)
    }

    /// The providers with an allocator of the program: an object with the
    /// methods of `bigip_control.extension.Allocator`. Each method is sync.
    fn allocator(&self, allocator: &Bound<'_, PyAny>) -> PyResult<Self> {
        extension::allocator(self, allocator)
    }
}

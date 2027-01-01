// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Connections, drivers, the drivers of each authority, and providers.

use std::collections::BTreeMap;
use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bigip_control::blocking::{self, CacheOptions, DriverRoute, ListDriver, ListRule, Providers};
use bigip_control::credential::{CredentialProvider, Password};
use bigip_control::driver::{
    archive::{self, ArchiveDriver},
    bash::BashDriver,
    rest::RestDriver,
    tmsh::TmshDriver,
};
use bigip_control::transport::{Carries, Connection, https};
use bigip_control::{Call, Class, Problem};
use bigip_control_protocol::ConnectedDriver;

use crate::driver::Driver as ProgramDriver;
use crate::ffi::{Bytes, Out, array};
use crate::resolver::{Answer, Resolver};
use crate::secrets::TokenInput;

use super::call::{CallHandle, wait, wait_for_request};
use super::error::{ErrorOut, Outcome, done, invalid, json_out, status, text_out};
use super::fixture::FixtureDevice;
use super::raw::connected;
use super::value::text_in;

/// The transport to one authority. It holds no password.
pub struct ConnectionHandle(Connection);

pub(super) fn connection(connection: Option<&ConnectionHandle>) -> Outcome<Connection> {
    Ok(connection
        .ok_or_else(|| invalid("missing connection"))?
        .0
        .clone())
}

/// Whom an HTTPS connection trusts. All zero is the default: the public
/// certificate authorities.
#[repr(C)]
pub struct TlsOptions {
    insecure_skip_verify: bool,
    ca_file: *const c_char,
    ca_pem: *const c_char,
}

impl TlsOptions {
    /// # Safety
    /// Each text is NULL or a readable C string.
    unsafe fn options(&self) -> Outcome<https::Options> {
        let given = |text: *const c_char, name| {
            // SAFETY: the caller promises readable strings.
            (!text.is_null()).then(|| unsafe { text_in(text, name) })
        };
        let file = given(self.ca_file, "certificate authority file").transpose()?;
        let pem = given(self.ca_pem, "certificate authorities").transpose()?;
        let ca = https::CaCertificates::from_options(file.map(Path::new), pem.map(str::as_bytes))
            .map_err(|error| error.problem())?;
        Ok(https::Options {
            verify_tls: !self.insecure_skip_verify,
            ca,
            ..Default::default()
        })
    }
}

/// HTTPS to a management authority, such as `bigip.example:443`, for one
/// account. Each login asks the credentials function of the providers. NULL
/// options are the default.
///
/// # Safety
/// The authority, the account and the texts of the options are readable C
/// strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_https(
    authority: *const c_char,
    account: *const c_char,
    tls: Option<&TlsOptions>,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable strings.
        let (authority, account) = unsafe {
            (
                text_in(authority, "authority")?,
                text_in(account, "account")?,
            )
        };
        // SAFETY: as above.
        let options = tls.map_or_else(
            || Ok(https::Options::default()),
            |tls| unsafe { tls.options() },
        )?;
        super::logout::in_background();
        Ok(ConnectionHandle(Connection::https(
            authority, account, &options,
        )?))
    })
}

/// SSH to an authority, such as `bigip.example` or `bigip.example:2222`, for
/// one account, with an OpenSSH known-hosts file. Each connection asks the
/// credentials function of the providers.
///
/// # Safety
/// The texts are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_ssh(
    authority: *const c_char,
    account: *const c_char,
    known_hosts: *const c_char,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable strings.
        let (authority, account, known_hosts) = unsafe {
            (
                text_in(authority, "authority")?,
                text_in(account, "account")?,
                text_in(known_hosts, "known hosts")?,
            )
        };
        Ok(ConnectionHandle(Connection::ssh(
            authority,
            account,
            known_hosts,
        )?))
    })
}

/// Selects tmsh over an authenticated Bash login from native SSH.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_tmsh_over_bash(
    ssh: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let ssh = connection(ssh)?;
        Ok(ConnectionHandle(Connection::tmsh_over_bash(&ssh)?))
    })
}

/// Owns a Bash capability driver and the connection whose credential slot it uses.
pub struct BashHandle {
    driver: BashDriver,
    ssh: Connection,
}

/// Selects the Bash login from native SSH. No I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_bash_driver_new(
    ssh: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<BashHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let ssh = connection(ssh)?;
        let driver = BashDriver::new(&ssh)?;
        Ok(BashHandle { driver, ssh })
    })
}

/// Reads the Bash version and protected-input and protected-reply capabilities.
/// Free the JSON result with `bigip_text_free`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_bash_driver_capabilities(
    bash: Option<&BashHandle>,
    providers: Option<&ProvidersHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        let bash = bash.ok_or_else(|| invalid("missing Bash driver"))?;
        let driver = bash.driver.clone();
        let ssh = bash.ssh.clone();
        let providers = providers.map(|handle| handle.0.clone());
        let capabilities = wait_for_request(call, move |gate| {
            if let Some(providers) = providers {
                providers.configure_connection(&ssh);
            }
            driver.capabilities(gate.call())
        })?;
        Ok(serde_json::json!({
            "version": capabilities.version,
            "protected_input": capabilities.protected_input,
            "protected_replies": capabilities.protected_replies,
        }))
    })
}

/// Releases the Bash capability driver. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_bash_driver_free(_: Option<Box<BashHandle>>) {}

/// The device shell and tmsh through the iControl REST driver of an HTTPS
/// connection, with its login and its account.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_shell_over_rest(
    https: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        Ok(ConnectionHandle(Connection::shell_over_rest(&connection(
            https,
        )?)?))
    })
}

/// The `/mgmt/tm/asm` routes through the device shell of a connection, for
/// its account. Give it to a tmsh driver with `bigip_driver_set_asm`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_asm_shell(
    shell: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        Ok(ConnectionHandle(Connection::asm_shell(&connection(
            shell,
        )?)?))
    })
}

/// A local file, such as a UCS or an SCF. It is read when a driver asks.
///
/// # Safety
/// The path is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_file(
    path: *const c_char,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises a readable string.
        let path = unsafe { text_in(path, "path") }?;
        Ok(ConnectionHandle(Connection::file(path)))
    })
}

/// Bytes in memory, such as an archive, with a name for provenance. The
/// connection keeps a copy.
///
/// # Safety
/// The name is a readable C string, and the bytes are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_bytes(
    name: *const c_char,
    content: Bytes,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises a readable string and bytes.
        let (name, content) = unsafe {
            (
                text_in(name, "name")?,
                content.readable().map_err(|e| invalid(e.to_string()))?,
            )
        };
        Ok(ConnectionHandle(Connection::bytes(name, content.to_vec())))
    })
}

/// The fixture device, for tests: iControl REST and tmsh.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_fixture(
    device: Option<&FixtureDevice>,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        Ok(ConnectionHandle(Connection::fixture(device.0.clone())))
    })
}

/// iControl REST through a driver of the program, which adds the
/// credentials itself. The connection keeps its own copy of the driver.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_exchange(
    driver: Option<&ProgramDriver>,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let driver = driver.ok_or_else(|| invalid("missing driver"))?.clone();
        Ok(ConnectionHandle(Connection::exchange(driver)))
    })
}

/// A copy of the connection for another account. A driver reads the roles
/// of the account at the first `qualify`. HTTPS and SSH log in as it.
///
/// # Safety
/// The account is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_connection_with_account(
    connection: Option<&ConnectionHandle>,
    account: *const c_char,
    out: Out<'_, Option<Box<ConnectionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let connection = self::connection(connection)?;
        // SAFETY: the caller promises a readable string.
        let account = unsafe { text_in(account, "account") }?;
        Ok(ConnectionHandle(connection.with_account(account)))
    })
}

/// Frees a connection. A driver that uses it keeps it. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_connection_free(_: Option<Box<ConnectionHandle>>) {}

/// A driver before it goes into the drivers of an authority.
pub enum DriverHandle {
    /// A leaf driver, list or cache.
    Adaptor(blocking::Driver, Raw),
    /// A tmui driver, for `bigip_driver_set_tmui`.
    Tmui(Connection),
}

/// The raw operations that a driver runs without an adaptor.
#[derive(Clone, Copy)]
pub enum Raw {
    Rest,
    Tmsh,
    /// Only the reads of an estate.
    Archive,
    None,
    Composite,
}

fn make(
    connection: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
    driver: impl FnOnce(Connection) -> DriverHandle,
) -> u32 {
    status(out, error, || Ok(driver(self::connection(connection)?)))
}

/// The driver that suits a connection.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_of(
    connection: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    make(connection, out, error, |c| {
        let raw = match c.carries() {
            Carries::Rest => Raw::Rest,
            Carries::Tmsh => Raw::Tmsh,
            Carries::Archive => Raw::Archive,
            Carries::Shell => Raw::None,
        };
        DriverHandle::Adaptor(c.into(), raw)
    })
}

/// The iControl REST driver over a connection.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_rest(
    connection: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    make(connection, out, error, |c| {
        DriverHandle::Adaptor(RestDriver::new(c).into(), Raw::Rest)
    })
}

/// The tmsh driver over a connection.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_tmsh(
    connection: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    make(connection, out, error, |c| {
        DriverHandle::Adaptor(TmshDriver::new(c).into(), Raw::Tmsh)
    })
}

/// The statistics-only tmctl driver over a shell connection.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_tmctl(
    connection: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    make(connection, out, error, |c| {
        DriverHandle::Adaptor(
            bigip_control::driver::tmctl::TmctlDriver::new(c).into(),
            Raw::None,
        )
    })
}

/// The archive driver over a connection: read-only.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_archive(
    connection: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    make(connection, out, error, |c| {
        DriverHandle::Adaptor(ArchiveDriver::new(c).into(), Raw::Archive)
    })
}

/// The archive driver with an optional expected format and passphrase token.
///
/// # Safety
/// A non-null format and the strings of a supplied token must be readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_archive_with_options(
    connection: Option<&ConnectionHandle>,
    format: *const c_char,
    passphrase: Option<&TokenInput>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let connection = self::connection(connection)?;
        let format = if format.is_null() {
            None
        } else {
            // SAFETY: the caller passes a readable format string or NULL.
            let name = unsafe { text_in(format, "archive format") }?;
            Some(archive::parse_format(name)?)
        };
        let passphrase = passphrase
            // SAFETY: the caller passes readable fields for a supplied token.
            .map(|token| unsafe { token.token() })
            .transpose()
            .map_err(|error| invalid(error.to_string()))?;
        Ok(DriverHandle::Adaptor(
            blocking::Driver::archive(&ArchiveDriver::new(connection), format, passphrase),
            Raw::Archive,
        ))
    })
}

/// The tmui driver over an HTTPS connection. Give it to a REST or tmsh
/// driver with `bigip_driver_set_tmui`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_tmui(
    connection: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    make(connection, out, error, DriverHandle::Tmui)
}

/// Builds an ordered list that owns a copy of each child.
///
/// # Safety
/// A non-null array has `count` readable pointers, each NULL or a readable
/// driver handle. Those handles remain valid for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_list(
    children: *const *const DriverHandle,
    count: usize,
    rule: u32,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let rule = match rule {
            0 => ListRule::Ordered,
            _ => return Err(invalid("unknown driver list rule")),
        };
        if children.is_null()
            || count == 0
            || count > isize::MAX as usize / size_of::<*const DriverHandle>()
        {
            return Err(invalid("a driver list needs a non-empty array of children"));
        }
        // SAFETY: the caller supplies the array. Its checked length fits a Rust slice.
        let children = unsafe { std::slice::from_raw_parts(children, count) };
        let children = children
            .iter()
            .map(|&child| {
                // SAFETY: the caller supplies valid or null pointers for each child.
                let child = unsafe { child.as_ref() };
                adaptor_driver(child).map(|(driver, _)| driver.clone())
            })
            .collect::<Outcome<Vec<_>>>()?;
        Ok(DriverHandle::Adaptor(
            ListDriver::new(children, rule).into(),
            Raw::Composite,
        ))
    })
}

/// Retains a primary driver and specialised carrier routes for adaptor use.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_routed(
    primary: Option<&DriverHandle>,
    tmui: Option<&DriverHandle>,
    asm: Option<&ConnectionHandle>,
    shell: Option<&ConnectionHandle>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let (primary, _) = adaptor_driver(primary)?;
        let mut routes = Vec::new();
        if let Some(tmui) = tmui {
            let DriverHandle::Tmui(https) = tmui else {
                return Err(invalid("the TMUI route needs a TMUI driver"));
            };
            routes.push(DriverRoute::Tmui(https.clone()));
        }
        if let Some(asm) = asm {
            routes.push(DriverRoute::AsmShell(asm.0.clone()));
        }
        if let Some(shell) = shell {
            routes.push(DriverRoute::ZoneRunnerShell(shell.0.clone()));
        }
        let driver = blocking::Driver::routed(primary.clone(), routes)?;
        Ok(DriverHandle::Adaptor(driver, Raw::Composite))
    })
}

/// The maximum age and approximate size of the driver cache.
#[repr(C)]
pub struct CacheOptionsInput {
    max_age_ms: u64,
    max_bytes: usize,
}

fn adaptor_driver(driver: Option<&DriverHandle>) -> Outcome<(&blocking::Driver, Raw)> {
    match driver {
        Some(DriverHandle::Adaptor(driver, raw)) => Ok((driver, *raw)),
        Some(DriverHandle::Tmui(_)) => {
            Err(invalid("a TMUI driver is a route of a REST or tmsh driver"))
        }
        None => Err(invalid("missing driver")),
    }
}

/// Wraps a copy of a driver in a read cache.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_cached(
    driver: Option<&DriverHandle>,
    options: Option<&CacheOptionsInput>,
    out: Out<'_, Option<Box<DriverHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let (driver, _) = adaptor_driver(driver)?;
        let options = options.ok_or_else(|| invalid("missing cache options"))?;
        let options = CacheOptions::new(Duration::from_millis(options.max_age_ms))
            .max_bytes(options.max_bytes);
        Ok(DriverHandle::Adaptor(
            driver.clone().cached(options),
            Raw::Composite,
        ))
    })
}

pub(super) fn change(
    driver: Option<&mut DriverHandle>,
    error: ErrorOut<'_>,
    f: impl FnOnce(blocking::Driver) -> Outcome<blocking::Driver>,
) -> u32 {
    done(error, || {
        let driver = driver.ok_or_else(|| invalid("missing driver"))?;
        let inner = match driver {
            DriverHandle::Adaptor(_, Raw::Composite) => {
                return Err(invalid(
                    "set the option on a leaf driver before wrapping it",
                ));
            }
            DriverHandle::Adaptor(inner, _) => inner,
            DriverHandle::Tmui(_) => return Err(invalid("a tmui driver takes no option")),
        };
        *inner = f(inner.clone())?;
        Ok(())
    })
}

/// Gives a REST or tmsh driver the tmui driver of the same device. The tmui
/// driver stays the caller's.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_set_tmui(
    driver: Option<&mut DriverHandle>,
    tmui: Option<&DriverHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    change(driver, error, |inner| match tmui {
        Some(DriverHandle::Tmui(https)) => Ok(inner.with_tmui(https.clone())),
        _ => Err(invalid("missing tmui driver")),
    })
}

/// Gives a tmsh driver a carrier of the `/mgmt/tm/asm` routes of the same
/// device, such as `bigip_connection_asm_shell`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_set_asm(
    driver: Option<&mut DriverHandle>,
    carrier: Option<&ConnectionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    change(driver, error, |inner| {
        Ok(inner.with_asm(connection(carrier)?))
    })
}

/// Gives a tmsh driver a shell of the same device, for `ZoneRunner`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_set_shell(
    driver: Option<&mut DriverHandle>,
    shell: Option<&ConnectionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    change(driver, error, |inner| {
        Ok(inner.with_shell(connection(shell)?))
    })
}

/// Frees a driver. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_driver_free(_: Option<Box<DriverHandle>>) {}

/// The drivers of an adaptor: for each authority, its drivers in order.
#[derive(Default)]
pub struct Drivers(pub(super) Vec<(String, Vec<(blocking::Driver, Raw)>)>);

/// The connection of a real driver.
pub(super) fn connection_of(driver: &blocking::Driver) -> Outcome<Connection> {
    let connection = driver.connection().cloned();
    connection.ok_or_else(|| invalid("a cache or a list has no connection of its own"))
}

impl Drivers {
    /// One driver per authority, with implicit ordered composition for legacy lists.
    pub(super) fn adaptor_drivers(&self) -> impl Iterator<Item = (String, blocking::Driver)> + '_ {
        self.0.iter().map(|(authority, drivers)| {
            let driver = match drivers.as_slice() {
                [(driver, _)] => driver.clone(),
                _ => ListDriver::new(
                    drivers.iter().map(|(driver, _)| driver.clone()),
                    ListRule::Ordered,
                )
                .into(),
            };
            (authority.clone(), driver)
        })
    }

    /// The driver of each authority of a connected estate.
    pub(super) fn connected(&self) -> Outcome<BTreeMap<String, ConnectedDriver>> {
        self.0
            .iter()
            .map(|(authority, list)| {
                let connected = match list.as_slice() {
                    [(driver, Raw::Rest)] => ConnectedDriver::Rest(connection_of(driver)?),
                    [(driver, Raw::Tmsh)] => ConnectedDriver::Tmsh(connection_of(driver)?),
                    [(driver, Raw::Archive)] => ConnectedDriver::Archive(driver.clone()),
                    [(_, Raw::Composite)] => {
                        return Err(invalid(
                            "an estate takes a REST, tmsh or archive leaf driver",
                        ));
                    }
                    [(_, Raw::None)] => return Err(invalid("a tmctl driver has only statistics")),
                    _ => return Err(invalid("an estate takes one driver for each authority")),
                };
                Ok((authority.clone(), connected))
            })
            .collect()
    }
}

/// Makes an empty set of drivers.
#[unsafe(no_mangle)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "C gets a pointer that it frees"
)]
pub extern "C" fn bigip_drivers_new() -> Box<Drivers> {
    Box::default()
}

/// Adds a driver at the end of the drivers of an authority. The driver stays
/// the caller's.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_drivers_add(
    drivers: Option<&mut Drivers>,
    authority: *const c_char,
    driver: Option<&DriverHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let drivers = drivers.ok_or_else(|| invalid("missing drivers"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        let (driver, raw) = adaptor_driver(driver)?;
        let driver = (driver.clone(), raw);
        match drivers.0.iter_mut().find(|(a, _)| a == authority) {
            Some((_, list)) => list.push(driver),
            None => drivers.0.push((authority.into(), vec![driver])),
        }
        Ok(())
    })
}

/// Frees drivers. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_drivers_free(_: Option<Box<Drivers>>) {}

/// The providers of an adaptor: the journal, the resolver of secrets and the
/// credentials function.
pub struct ProvidersHandle(pub(super) Providers, Option<Resolver>);

impl ProvidersHandle {
    /// The resolver of secrets, for a raw tmsh change.
    pub fn resolver(&self) -> Option<&Resolver> {
        self.1.as_ref()
    }
}

/// Providers with a journal in memory, which ends with the process.
#[unsafe(no_mangle)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "C gets a pointer that it frees"
)]
pub extern "C" fn bigip_providers_in_memory() -> Box<ProvidersHandle> {
    Box::new(ProvidersHandle(Providers::in_memory(), None))
}

/// Providers with a durable journal in a directory.
///
/// # Safety
/// The directory is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_providers_journal(
    directory: *const c_char,
    out: Out<'_, Option<Box<ProvidersHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises a readable string.
        let directory = unsafe { text_in(directory, "directory") }?;
        Ok(ProvidersHandle(Providers::journal(directory)?, None))
    })
}

/// Gives the providers a resolver of secrets. The driver calls it just
/// before the send.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_providers_set_secrets(
    providers: Option<&mut ProvidersHandle>,
    resolver: Option<&Resolver>,
) -> bool {
    let (Some(providers), Some(resolver)) = (providers, resolver) else {
        return false;
    };
    providers.0 = providers.0.clone().secrets(Arc::new(resolver.clone()));
    providers.1 = Some(resolver.clone());
    true
}

type CredentialsFunction =
    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, &mut Answer) -> bool;
type ReleaseFunction = unsafe extern "C" fn(*mut c_void);

/// The credentials function of a C caller, and its context.
struct Credentials {
    function: CredentialsFunction,
    context: *mut c_void,
    release: Option<ReleaseFunction>,
}

// SAFETY: the header tells the caller that each thread that logs in can call
// the function with this context.
unsafe impl Send for Credentials {}
// SAFETY: as for `Send`.
unsafe impl Sync for Credentials {}

impl CredentialProvider for Credentials {
    fn resolve(&self, call: &Call, authority: &str, account: &str) -> Result<Password, Problem> {
        call.check()?;
        let failed = || {
            Problem::new(
                Class::Unauthenticated,
                "bigip.credentials.failed",
                format!("the credentials function gave no password for {account} on {authority}"),
            )
            .device(authority)
        };
        let (Ok(c_authority), Ok(c_account)) = (CString::new(authority), CString::new(account))
        else {
            return Err(failed());
        };
        let mut answer = Answer::default();
        // SAFETY: the caller of `bigip_providers_set_credentials` keeps the
        // context until the release, and the texts live during the call.
        let answered = unsafe {
            (self.function)(
                self.context,
                c_authority.as_ptr(),
                c_account.as_ptr(),
                &mut answer,
            )
        };
        // The value clears its bytes when it is dropped.
        let value = answer
            .into_value()
            .filter(|_| answered)
            .ok_or_else(failed)?;
        let text = value.reveal_text().map_err(|_| failed())?;
        Ok(Password::new(text))
    }
}

impl Drop for Credentials {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: the context is valid until this call, and this is the
            // last use of it.
            unsafe { release(self.context) }
        }
    }
}

/// Gives the providers the function that gives the password of an account at
/// each login. The library calls it in the thread that logs in, with the
/// authority and the account, and clears the bytes of the answer after the
/// login. `release` frees the context after the last use, or is NULL.
///
/// # Safety
/// The context must stay valid until the library calls `release`. Each
/// thread that logs in must be able to call the two functions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_providers_set_credentials(
    providers: Option<&mut ProvidersHandle>,
    function: Option<CredentialsFunction>,
    context: *mut c_void,
    release: Option<ReleaseFunction>,
) -> bool {
    let (Some(providers), Some(function)) = (providers, function) else {
        return false;
    };
    let credentials: Arc<dyn CredentialProvider> = Arc::new(Credentials {
        function,
        context,
        release,
    });
    providers.0 = providers.0.clone().credentials(credentials);
    true
}

/// Frees providers. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_providers_free(_: Option<Box<ProvidersHandle>>) {}

pub(super) fn encode(error: &serde_json::Error) -> bigip_control::Error {
    Problem::new(Class::Internal, "bigip.c.panic", error.to_string()).into()
}

/// Runs one request of the binding protocol over a driver, or with no device.
///
/// # Safety
/// The request is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_invoke(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    request: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable request.
    let request = unsafe { text_in(request, "request") };
    text_out(out, error, || {
        // It can hold a resolved secret.
        let request = zeroize::Zeroizing::new(request?.to_owned());
        let Some(driver) = driver else {
            return bigip_control_protocol::invoke(&request).map_err(|error| encode(&error));
        };
        let driver = connected(driver)?;
        let providers = providers.map_or_else(Providers::in_memory, |p| p.0.clone());
        wait_for_request(call, move |gate| {
            bigip_control_protocol::invoke_over_driver(
                request.as_bytes(),
                &driver,
                &providers,
                gate,
            )
            .map_err(|error| encode(&error))
        })
    })
}

/// Runs one device-free request of the binding protocol on a byte slice.
///
/// # Safety
/// The request points to `length` readable bytes. NULL is valid at length zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_protocol_invoke(
    request: *const u8,
    length: usize,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    text_out(out, error, || {
        // SAFETY: the caller promises a readable request slice.
        let request = unsafe { array(request, length, "invalid protocol request bytes") }
            .map_err(|error| invalid(error.to_string()))?;
        bigip_control_protocol::invoke_bytes(request).map_err(|error| encode(&error))
    })
}

/// Previews an estate over the drivers of its authorities.
///
/// # Safety
/// The request is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_drivers_invoke(
    drivers: Option<&Drivers>,
    providers: Option<&ProvidersHandle>,
    request: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    // SAFETY: the caller promises a readable request.
    let request = unsafe { text_in(request, "request") };
    text_out(out, error, || {
        let request = request?.to_owned();
        let drivers = drivers
            .ok_or_else(|| invalid("missing drivers"))?
            .connected()?;
        let providers = providers.map_or_else(Providers::in_memory, |p| p.0.clone());
        wait(
            call,
            || None,
            move |_| {
                bigip_control_protocol::invoke_with_drivers(&request, drivers, &providers)
                    .map_err(|error| encode(&error))
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: *const c_char) -> String {
        // SAFETY: the test passes a valid string.
        unsafe { std::ffi::CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    }

    unsafe extern "C" fn give(
        context: *mut c_void,
        authority: *const c_char,
        account: *const c_char,
        answer: &mut Answer,
    ) -> bool {
        assert_eq!(
            (read(authority), read(account)),
            ("bigip.example".to_owned(), "admin".to_owned())
        );
        if !context.is_null() {
            return false;
        }
        // SAFETY: the bytes are readable for their length.
        unsafe { crate::resolver::bigip_secret_answer_set(Some(answer), c"pw".as_ptr().cast(), 2) }
    }

    #[test]
    fn the_credentials_function_gives_the_password_or_a_failure() {
        let given = Credentials {
            function: give,
            context: std::ptr::null_mut(),
            release: None,
        };
        let password = given
            .resolve(&Call::new(), "bigip.example", "admin")
            .unwrap();
        assert_eq!(password.reveal(), "pw");
        let failed = Credentials {
            function: give,
            context: std::ptr::NonNull::<u8>::dangling().as_ptr().cast(),
            release: None,
        };
        let problem = failed
            .resolve(&Call::new(), "bigip.example", "admin")
            .unwrap_err();
        assert_eq!(problem.code, "bigip.credentials.failed");
    }
}

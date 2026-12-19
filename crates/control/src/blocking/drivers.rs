// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The drivers of each authority, as `Adaptor::open` takes them.

use std::sync::Arc;

use bigip_adaptor::access::{self, AccountRef};
use bigip_adaptor::appliance::AccessReader;
use bigip_adaptor::codec::archive::ArchiveCodec;
use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::codec::tmui::TmuiCodec;
use bigip_adaptor::ordered::{self, Ordered};
use bigip_adaptor::{Bound, Writes};
use bigip_call::credential::CredentialProvider;
use bigip_call::{Class, Error, Problem};
use bigip_driver_archive::ArchiveDriver;
use bigip_driver_rest::RestDriver;
use bigip_driver_tmsh::TmshDriver;

use super::Providers;
use crate::transport::Connection;

/// One driver of a device over its connection, with the carriers that it
/// needs beside its own. Make it from a driver of [`crate::driver`] over a
/// [`Connection`]: `Driver::from(TmshDriver::new(ssh)).with_shell(ssh)`.
#[derive(Clone, Debug)]
pub struct Driver {
    route: Route,
    asm: Option<Connection>,
    shell: Option<Connection>,
    tmui: Option<Connection>,
}

#[derive(Clone, Debug)]
enum Route {
    /// iControl REST, for reads and writes.
    Rest(Connection),
    /// tmsh, for reads and writes.
    Tmsh(Connection),
    /// An archive, read-only, with an offline authority.
    Archive(Connection),
}

impl Route {
    fn name(&self) -> &'static str {
        match self {
            Self::Rest(_) => "rest",
            Self::Tmsh(_) => "tmsh",
            Self::Archive(_) => "archive",
        }
    }

    fn connection(&self) -> &Connection {
        match self {
            Self::Rest(c) | Self::Tmsh(c) | Self::Archive(c) => c,
        }
    }
}

impl Driver {
    fn of(route: Route) -> Self {
        Self {
            route,
            asm: None,
            shell: None,
            tmui: None,
        }
    }

    /// The connection of the driver.
    #[must_use]
    pub fn connection(&self) -> &Connection {
        self.route.connection()
    }

    /// The tmsh driver with a carrier of the `/mgmt/tm/asm` routes of the
    /// same device, such as [`Connection::asm_shell`]. It reads and writes
    /// WAF policies through it. The REST driver carries these routes in its
    /// own session, so it refuses this option when the adaptor opens.
    #[must_use]
    pub fn with_asm(mut self, carrier: Connection) -> Self {
        self.asm = Some(carrier);
        self
    }

    /// The tmsh driver with a shell of the same device, such as SSH with a
    /// bash login, for `ZoneRunner`. Without one, the tmsh driver runs the
    /// commands of the name server through `run util bash -c`. Only an
    /// administrator has a shell. Only the tmsh driver takes it.
    #[must_use]
    pub fn with_shell(mut self, shell: Connection) -> Self {
        self.shell = Some(shell);
        self
    }

    /// The driver with the tmui driver of the same device over an HTTPS
    /// connection, for the items that only the Configuration utility writes,
    /// such as the metadata formats of PEM service chains. The tmui driver
    /// logs in through its login form as the account of the connection, and
    /// names `https://` and the authority of the connection as the referrer
    /// of each request, as a browser does. An account whose password expired
    /// is refused. Without a tmui driver, a change to such an item is
    /// refused.
    #[must_use]
    pub fn with_tmui(mut self, https: Connection) -> Self {
        self.tmui = Some(https);
        self
    }

    fn connections(&self) -> impl Iterator<Item = &Connection> {
        std::iter::once(self.connection())
            .chain(self.asm.as_ref())
            .chain(self.shell.as_ref())
            .chain(self.tmui.as_ref())
    }

    /// The codec of the tmui driver, if the driver has one.
    fn tmui_codec(&self, authority: &str) -> Result<Option<TmuiCodec>, Error> {
        let Some(https) = &self.tmui else {
            return Ok(None);
        };
        let account = https.account().ok_or_else(|| {
            invalid(format!(
                "the tmui driver of {authority} needs the account of its connection"
            ))
        })?;
        let authority = https.authority().unwrap_or(authority);
        let driver = bigip_driver_tmui::TmuiDriver::provided(
            https.plain("the tmui driver")?,
            account,
            authority,
            https.credentials().clone(),
        )
        .with_origin(format!("https://{authority}"));
        Ok(Some(TmuiCodec::new(driver)))
    }

    /// The reads and the writes of this driver.
    fn bind(
        &self,
        authority: &str,
        providers: &Providers,
    ) -> Result<(Bound, Option<Writes>), Error> {
        let name = self.route.name();
        if !matches!(self.route, Route::Tmsh(_)) && (self.asm.is_some() || self.shell.is_some()) {
            return Err(invalid(format!(
                "only a tmsh driver takes an asm carrier or a shell; the {name} driver of {authority} has one"
            )));
        }
        let tmui = self.tmui_codec(authority)?;
        Ok(match &self.route {
            Route::Rest(connection) => {
                let exchange = connection.http("the REST driver")?;
                let codec = match &providers.secrets {
                    Some(resolver) => RestCodec::with_secrets(exchange, Arc::clone(resolver)),
                    None => RestCodec::new(exchange),
                };
                let codec = match tmui {
                    Some(tmui) => codec.with_tmui(tmui),
                    None => codec,
                };
                let writes = Writes {
                    transactions: Arc::new(codec.clone()),
                    source: Arc::new(codec.clone()),
                };
                (Bound::Codec(Arc::new(codec)), Some(writes))
            }
            Route::Tmsh(connection) => {
                let codec = TmshCodec::new(connection.tmsh_carrier("the tmsh driver")?);
                let codec = match &self.shell {
                    Some(shell) => codec.with_shell(shell.shell_carrier("a shell for ZoneRunner")?),
                    None => codec,
                };
                let codec = match tmui {
                    Some(tmui) => codec.with_tmui(tmui),
                    None => codec,
                };
                let codec = Arc::new(match &self.asm {
                    Some(asm) => codec.with_asm(asm.http("the /mgmt/tm/asm routes")?),
                    None => codec,
                });
                let writes = Writes {
                    transactions: codec.clone(),
                    source: codec.clone(),
                };
                (Bound::Codec(codec), Some(writes))
            }
            Route::Archive(connection) => {
                if tmui.is_some() {
                    return Err(invalid(format!(
                        "the archive driver of {authority} is read-only, so it takes no tmui driver"
                    )));
                }
                let bytes = connection.byte_source("the archive driver")?;
                (Bound::Codec(Arc::new(ArchiveCodec::new(bytes))), None)
            }
        })
    }

    /// The reader of the access of the account, for a driver that can read it.
    fn reader(&self, authority: &str) -> Option<AccessReader> {
        let connection = self.connection();
        let account = AccountRef {
            name: connection.account()?.into(),
            authority: authority.into(),
        };
        match &self.route {
            Route::Rest(c) => c
                .http("the access of the account")
                .ok()
                .map(|exchange| access::rest_reader(exchange, account)),
            Route::Tmsh(c) => c
                .tmsh_carrier("the access of the account")
                .ok()
                .map(|carrier| access::tmsh_reader(carrier, account)),
            Route::Archive(_) => None,
        }
    }
}

fn invalid(message: String) -> Error {
    Problem::new(Class::Invalid, "bigip.adaptor.drivers", message).into()
}

impl From<RestDriver<Connection>> for Driver {
    /// The iControl REST driver, for reads and writes. The adaptor uses its
    /// connection; the resolver of secrets comes from the providers.
    fn from(driver: RestDriver<Connection>) -> Self {
        Self::of(Route::Rest(driver.exchange().clone()))
    }
}

impl From<TmshDriver<Connection>> for Driver {
    /// The tmsh driver, for reads and writes.
    fn from(driver: TmshDriver<Connection>) -> Self {
        Self::of(Route::Tmsh(driver.carrier().clone()))
    }
}

impl From<ArchiveDriver<Connection>> for Driver {
    /// The archive driver: read-only, with an offline authority.
    fn from(driver: ArchiveDriver<Connection>) -> Self {
        Self::of(Route::Archive(driver.source().clone()))
    }
}

/// The drivers of one authority, in order: one driver, or a list such as
/// REST and then tmsh. A read uses the first driver that answers, and the
/// next driver only after a failure with `NotSent`. A field that a driver
/// does not give comes from the next driver that gives it. A write goes
/// through the first driver that can carry it; a change that one driver
/// cannot carry runs as ordered groups, each with its readback. Each driver
/// keeps the account of its connection; the first account reads the roles of
/// the session. A list of more than one has only REST and tmsh drivers.
#[derive(Clone, Debug)]
pub struct Drivers(Vec<Driver>);

impl Drivers {
    /// The drivers, in order.
    #[must_use]
    pub fn drivers(&self) -> &[Driver] {
        &self.0
    }

    /// Puts the provider in each connection that has none.
    pub(super) fn fill(&self, provider: Option<&Arc<dyn CredentialProvider>>) {
        for connection in self.0.iter().flat_map(Driver::connections) {
            connection.fill(provider);
        }
    }

    /// The reader of the access of the first account.
    pub(super) fn reader(&self, authority: &str) -> Option<AccessReader> {
        self.0
            .iter()
            .find(|d| d.connection().account().is_some())
            .and_then(|d| d.reader(authority))
    }

    /// The reads and the writes of the drivers.
    pub(super) fn bind(
        &self,
        authority: &str,
        providers: &Providers,
    ) -> Result<(Bound, Option<Writes>), Error> {
        match self.0.as_slice() {
            [] => Err(invalid(format!("no driver for {authority}"))),
            [one] => one.bind(authority, providers),
            many => {
                let mut drivers = Vec::new();
                for driver in many {
                    let name = driver.route.name();
                    if matches!(driver.route, Route::Archive(_)) {
                        return Err(invalid(format!(
                            "a list of drivers of {authority} holds only REST and tmsh drivers"
                        )));
                    }
                    let (_, writes) = driver.bind(authority, providers)?;
                    let writes = writes.expect("a REST or tmsh driver writes");
                    drivers.push(ordered::Driver {
                        name: name.into(),
                        source: writes.source,
                        transactions: writes.transactions,
                    });
                }
                let ordered = Arc::new(Ordered::new(drivers)?);
                let writes = Writes {
                    transactions: ordered.clone(),
                    source: ordered.clone(),
                };
                Ok((Bound::Codec(ordered), Some(writes)))
            }
        }
    }
}

impl From<Driver> for Drivers {
    fn from(driver: Driver) -> Self {
        Self(vec![driver])
    }
}

impl From<Vec<Driver>> for Drivers {
    fn from(drivers: Vec<Driver>) -> Self {
        Self(drivers)
    }
}

impl<const N: usize> From<[Driver; N]> for Drivers {
    fn from(drivers: [Driver; N]) -> Self {
        Self(drivers.into())
    }
}

impl From<RestDriver<Connection>> for Drivers {
    fn from(driver: RestDriver<Connection>) -> Self {
        Driver::from(driver).into()
    }
}

impl From<TmshDriver<Connection>> for Drivers {
    fn from(driver: TmshDriver<Connection>) -> Self {
        Driver::from(driver).into()
    }
}

impl From<ArchiveDriver<Connection>> for Drivers {
    fn from(driver: ArchiveDriver<Connection>) -> Self {
        Driver::from(driver).into()
    }
}

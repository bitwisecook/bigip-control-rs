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
use bigip_adaptor::files::FileSession;
use bigip_adaptor::ordered::{self, Ordered};
use bigip_adaptor::{Bound, Writes, stats};
use bigip_call::credential::CredentialProvider;
use bigip_call::secret::SecretToken;
use bigip_call::{Class, Error, Problem};
use bigip_driver_archive::{ArchiveDriver, Format};
use bigip_driver_rest::RestDriver;
use bigip_driver_tmctl::TmctlDriver;
use bigip_driver_tmsh::TmshDriver;
use bigip_transport::HttpExchange;

use super::Providers;
use crate::connection::{Carries, Connection};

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
    /// tmctl, for the statistics facet only.
    Tmctl(Connection),
    /// An archive, read-only, with an offline authority.
    Archive {
        connection: Connection,
        format: Option<Format>,
        passphrase: Option<SecretToken>,
    },
}

impl Route {
    fn name(&self) -> &'static str {
        match self {
            Self::Rest(_) => "rest",
            Self::Tmsh(_) => "tmsh",
            Self::Tmctl(_) => "tmctl",
            Self::Archive { .. } => "archive",
        }
    }

    fn connection(&self) -> &Connection {
        match self {
            Self::Rest(c) | Self::Tmsh(c) | Self::Tmctl(c) => c,
            Self::Archive { connection, .. } => connection,
        }
    }
}

fn bootstrap_probe(
    connection: &Connection,
    authority: &str,
    providers: &Providers,
) -> Option<bigip_adaptor::baseline::first_contact::Probe> {
    Some(bigip_adaptor::baseline::first_contact::Probe::new(
        connection.account()?,
        connection.authority().unwrap_or(authority),
        connection.plain("first contact").ok()?,
        providers.secrets.clone(),
    ))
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

    /// Read an archive with an optional expected format and a passphrase token.
    /// The adaptor resolves the token only when an encrypted archive needs it.
    #[must_use]
    pub fn archive(
        driver: &ArchiveDriver<Connection>,
        format: Option<Format>,
        passphrase: Option<SecretToken>,
    ) -> Self {
        Self::of(Route::Archive {
            connection: driver.source().clone(),
            format,
            passphrase,
        })
    }

    /// Bind an archive reader to the protected providers used by the adaptor.
    ///
    /// # Errors
    /// The driver or its connection does not read archive bytes.
    #[doc(hidden)]
    pub fn archive_codec(&self, providers: &Providers) -> Result<ArchiveCodec, Problem> {
        let Route::Archive {
            connection,
            format,
            passphrase,
        } = &self.route
        else {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.adaptor.drivers",
                "the driver does not read archives",
            ));
        };
        let mut codec = ArchiveCodec::new(connection.byte_source("the archive driver")?);
        if let Some(format) = format {
            codec = codec.format(*format);
        }
        if let (Some(token), Some(resolver)) = (passphrase, &providers.secrets) {
            codec = codec.passphrase_token(Arc::clone(resolver), token.clone());
        }
        Ok(codec)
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

    fn tmctl_route(&self, authority: &str, connection: &Connection) -> Result<stats::Route, Error> {
        if self.asm.is_some() || self.shell.is_some() || self.tmui.is_some() {
            return Err(invalid(format!(
                "the tmctl driver of {authority} takes its own shell connection"
            )));
        }
        let shell = connection.shell_carrier("the tmctl driver")?;
        let origin = connection.shell_rest_origin();
        if let Some(origin) = origin
            && (connection.account() != origin.account()
                || connection.authority() != origin.authority())
        {
            return Err(invalid(format!(
                "the tmctl shell of {authority} must keep the account and authority of its REST login"
            )));
        }
        let access = connection.account().and_then(|name| {
            let account = AccountRef {
                name: name.into(),
                authority: authority.into(),
            };
            if let Some(origin) = origin {
                // The utility is itself privileged. Read roles over REST,
                // before trying any shell command.
                origin
                    .http("the access of the tmctl account")
                    .ok()
                    .map(|exchange| access::rest_reader(exchange, account))
            } else {
                connection
                    .tmsh_carrier("the access of the tmctl account")
                    .ok()
                    .map(|carrier| access::tmsh_reader(carrier, account))
            }
        });
        Ok(stats::Route::Tmctl {
            driver: Arc::new(TmctlDriver::new(shell)),
            access,
        })
    }

    /// The reads and the writes of this driver.
    fn bind(
        &self,
        authority: &str,
        providers: &Providers,
        rest: Option<&Connection>,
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
                let codec = match bootstrap_probe(connection, authority, providers) {
                    Some(probe) => codec.with_first_contact(probe),
                    None => codec,
                };
                let writes = Writes {
                    transactions: Arc::new(codec.clone()),
                    source: Arc::new(codec.clone()),
                };
                (Bound::Codec(Arc::new(codec)), Some(writes))
            }
            Route::Tmsh(connection) => {
                connection.tmsh_carrier("the tmsh driver")?;
                let carrier: Arc<dyn bigip_transport::TmshCarrier> = Arc::new(connection.clone());
                let codec = TmshCodec::new(carrier);
                let codec = match &providers.secrets {
                    Some(resolver) => codec.with_secrets(Arc::clone(resolver)),
                    None => codec,
                };
                let codec = match &self.shell {
                    Some(shell) => codec.with_shell(shell.shell_carrier("a shell for ZoneRunner")?),
                    None => codec,
                };
                let codec = match tmui {
                    Some(tmui) => codec.with_tmui(tmui),
                    None => codec,
                };
                let codec = match rest {
                    Some(rest) => codec.with_rest(rest.http("the identity of the device")?),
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
            Route::Tmctl(_) => {
                return Err(invalid(format!(
                    "the tmctl driver of {authority} needs a REST or tmsh configuration driver"
                )));
            }
            Route::Archive { .. } => {
                if tmui.is_some() {
                    return Err(invalid(format!(
                        "the archive driver of {authority} is read-only, so it takes no tmui driver"
                    )));
                }
                (Bound::Codec(Arc::new(self.archive_codec(providers)?)), None)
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
            Route::Tmctl(_) | Route::Archive { .. } => None,
        }
    }
}

fn invalid(message: String) -> Error {
    Problem::new(Class::Invalid, "bigip.adaptor.drivers", message).into()
}

impl From<Connection> for Driver {
    /// The driver that a connection carries: iControl REST over HTTPS, tmsh over
    /// SSH, and the archive driver for a file.
    fn from(connection: Connection) -> Self {
        Self::of(match connection.carries() {
            Carries::Rest => Route::Rest(connection),
            Carries::Tmsh => Route::Tmsh(connection),
            Carries::Shell => Route::Tmctl(connection),
            Carries::Archive => Route::Archive {
                connection,
                format: None,
                passphrase: None,
            },
        })
    }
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

impl From<TmctlDriver<Connection>> for Driver {
    /// The tmctl driver, for the statistics facet over a device shell.
    fn from(driver: TmctlDriver<Connection>) -> Self {
        Self::of(Route::Tmctl(driver.carrier().clone()))
    }
}

impl From<ArchiveDriver<Connection>> for Driver {
    /// The archive driver: read-only, with an offline authority.
    fn from(driver: ArchiveDriver<Connection>) -> Self {
        Self::archive(&driver, None, None)
    }
}

/// The drivers of one authority, in order: one driver, or a list such as
/// REST and then tmsh. A read uses the first driver that answers, and the
/// next driver only after a failure with `NotSent`. A field that a driver
/// does not give comes from the next driver that gives it. A write goes
/// through the first driver that can carry it; a change that one driver
/// cannot carry runs as ordered groups, each with its readback. Each driver
/// keeps the account of its connection; the first account reads the roles of
/// the session. An ordered list can have tmctl alongside REST or tmsh.
/// tmctl participates only in statistics.
#[derive(Clone, Debug)]
pub struct Drivers(Vec<Driver>);

impl Drivers {
    /// The driver of each connection, in the order of the connections. With HTTPS
    /// and then SSH, tmsh gives what iControl REST does not have.
    #[must_use]
    pub fn over(connections: impl IntoIterator<Item = Connection>) -> Self {
        Self(connections.into_iter().map(Driver::from).collect())
    }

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

    pub(super) fn connections(&self) -> Vec<Connection> {
        self.0
            .iter()
            .flat_map(Driver::connections)
            .cloned()
            .collect()
    }

    /// The reader of the access of the first account.
    pub(super) fn reader(&self, authority: &str) -> Option<AccessReader> {
        self.access_driver()
            .and_then(|driver| driver.reader(authority))
    }

    fn access_driver(&self) -> Option<&Driver> {
        self.0.iter().find(|driver| {
            matches!(driver.route, Route::Rest(_) | Route::Tmsh(_))
                && driver.connection().account().is_some()
        })
    }

    /// Probes the account of the first REST driver using its plain carrier.
    pub(super) fn first_contact(
        &self,
        authority: &str,
        providers: &Providers,
    ) -> Option<bigip_adaptor::baseline::first_contact::Probe> {
        self.0.iter().find_map(|driver| match &driver.route {
            Route::Rest(connection) => bootstrap_probe(connection, authority, providers),
            _ => None,
        })
    }

    /// The exchange of the first REST driver, with its login.
    pub(super) fn rest(&self) -> Option<Arc<dyn HttpExchange>> {
        self.0.iter().find_map(|driver| match &driver.route {
            Route::Rest(connection) => connection.http("statistics").ok(),
            _ => None,
        })
    }

    /// File operations use the same driver and login as the role query.
    pub(super) fn file_session(&self, providers: &Providers) -> Option<FileSession> {
        let driver = self.access_driver()?;
        let session = match &driver.route {
            Route::Rest(connection) => FileSession::rest(connection.http("file transfer").ok()?),
            Route::Tmsh(connection) => FileSession::tmsh(
                connection.tmsh_carrier("artefact commands").ok()?,
                connection.file_carrier("file transfer").ok().cloned(),
                connection.shell_carrier("file transfer").ok(),
            ),
            Route::Tmctl(_) | Route::Archive { .. } => return None,
        };
        Some(session.with_secrets(providers.secrets.clone()))
    }

    /// The reads and the writes of the drivers.
    pub(super) fn bind(
        &self,
        authority: &str,
        providers: &Providers,
    ) -> Result<(Bound, Option<Writes>), Error> {
        match self.0.as_slice() {
            [] => Err(invalid(format!("no driver for {authority}"))),
            [one] => one.bind(authority, providers, None),
            many => {
                let rest = many.iter().find_map(|driver| match &driver.route {
                    Route::Rest(connection) => Some(connection),
                    _ => None,
                });
                let mut drivers = Vec::new();
                let mut statistics = Vec::new();
                for driver in many {
                    let name = match &driver.route {
                        Route::Tmctl(connection) => {
                            statistics.push(driver.tmctl_route(authority, connection)?);
                            continue;
                        }
                        Route::Archive { .. } => {
                            return Err(invalid(format!(
                                "an archive must be the only driver of {authority}"
                            )));
                        }
                        route => route.name(),
                    };
                    let (_, writes) = driver.bind(authority, providers, rest)?;
                    let writes = writes.expect("a REST or tmsh driver writes");
                    statistics.push(stats::Route::Codec(writes.source.clone()));
                    drivers.push(ordered::Driver {
                        name: name.into(),
                        source: writes.source,
                        transactions: writes.transactions,
                    });
                }
                if drivers.is_empty() {
                    return Err(invalid(format!(
                        "the tmctl drivers of {authority} need a REST or tmsh configuration driver"
                    )));
                }
                let ordered = Arc::new(Ordered::new(drivers)?.with_statistics_routes(statistics));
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

impl From<Connection> for Drivers {
    fn from(connection: Connection) -> Self {
        Driver::from(connection).into()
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

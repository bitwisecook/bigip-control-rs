// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The driver of each authority, as `Adaptor::open` takes it.

use std::collections::BTreeMap;
use std::sync::Arc;

use bigip_adaptor::access::{self, AccountRef};
use bigip_adaptor::appliance::AccessReader;
use bigip_adaptor::codec::archive::ArchiveCodec;
use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::codec::tmui::TmuiCodec;
use bigip_adaptor::files::FileSession;
use bigip_adaptor::leaf::{NamedSource, NamedWrites};
use bigip_adaptor::ordered::{self, Ordered};
use bigip_adaptor::port::Transactions;
use bigip_adaptor::{Bound, CacheOptions, Cached, Changes, Source, Writes, stats};
use bigip_call::credential::{CredentialProvider, Owner};
use bigip_call::secret::SecretToken;
use bigip_call::{Class, Error, Problem};
use bigip_driver_archive::{ArchiveDriver, Format, Limits};
use bigip_driver_rest::RestDriver;
use bigip_driver_tmctl::TmctlDriver;
use bigip_driver_tmsh::TmshDriver;
use bigip_transport::HttpExchange;

use super::Providers;
use crate::connection::{Carries, Connection};

/// A driver of a device: a real driver over its connection, a routed driver,
/// a cache around a driver, or a list of drivers. They nest in any order. The adaptor takes one
/// for each device, and does not know what is in it. It is plain data until
/// the adaptor opens.
///
/// Make a real driver from one of [`crate::driver`] over a [`Connection`]:
/// `Driver::from(TmshDriver::new(ssh))`. Use [`Self::routed`] for specialised
/// routes. Make a cache with
/// [`Self::cached`]. Use [`ListDriver`] to compose drivers with a [`ListRule`].
///
/// Each real driver keeps the account of its connection. The first account
/// reads the roles of the session.
#[derive(Clone, Debug)]
pub struct Driver {
    node: Node,
    /// An option of a real driver that the program gave to a cache or a list.
    misplaced: Option<&'static str>,
}

/// A driver that composes other drivers of the same device.
///
/// Give it to [`super::Adaptor::open`] as the driver for one authority, or
/// convert it to [`Driver`] to put a cache around it. Each child may be a
/// leaf, a cached driver or another list driver.
#[derive(Clone, Debug)]
pub struct ListDriver {
    drivers: Vec<Driver>,
    rule: ListRule,
}

/// How a [`ListDriver`] uses its children.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ListRule {
    /// Use the children in order. A primary read tries the next driver only
    /// after a failure that proves the request was not sent. Later drivers can
    /// supply fields or objects the first answer did not give. For writes, use
    /// the first driver that can carry the whole change, or plan ordered groups
    /// that require explicit acceptance before admission. A statistics-only
    /// driver supplies statistics alongside a configuration driver.
    Ordered,
}

#[derive(Clone, Debug)]
enum Node {
    Leaf(Box<Leaf>),
    Routed(Box<Leaf>, ExtraRoutes),
    Cached(Box<Driver>, CacheOptions),
    List(ListDriver),
}

/// One real driver, with the carriers that it needs beside its own.
#[derive(Clone, Debug)]
struct Leaf {
    route: Route,
    name: Option<String>,
    legacy: ExtraRoutes,
}

#[derive(Clone, Debug, Default)]
struct ExtraRoutes {
    asm: Option<Connection>,
    shell: Option<Connection>,
    tmui: Option<Connection>,
}

/// A specialised route in a [`Driver::routed`] composition.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum DriverRoute {
    /// Configuration utility forms. Use the primary HTTPS connection or the
    /// HTTPS origin of a primary tmsh connection made with
    /// [`Connection::shell_over_rest`].
    Tmui(Connection),
    /// The WAF routes of a tmsh driver. Use a connection made with
    /// [`Connection::asm_shell`] from the primary tmsh connection.
    AsmShell(Connection),
    /// `ZoneRunner` commands through the shell of the primary tmsh connection.
    ZoneRunnerShell(Connection),
}

/// What a driver becomes when the adaptor opens.
enum Part {
    /// It reads the configuration, and can write it.
    Configuration(Reads, Option<Arc<dyn Transactions>>),
    /// It reads statistics only.
    Statistics(stats::Route),
}

struct Reads {
    source: Arc<dyn Source>,
    statistics: Vec<stats::Route>,
}

/// What the drivers of one device share.
struct Tree<'a> {
    authority: &'a str,
    providers: &'a Providers,
    rest: Option<&'a Connection>,
    changes: &'a Changes,
    caches: Vec<Cached>,
}

/// The live drivers of a device.
pub(super) struct Opened {
    pub reads: Bound,
    pub writes: Option<Writes>,
    pub caches: Vec<Cached>,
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
        limits: Limits,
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
    fn of(node: Node) -> Self {
        Self {
            node,
            misplaced: None,
        }
    }

    fn real(route: Route) -> Self {
        Self::of(Node::Leaf(Box::new(Leaf::of(route))))
    }

    fn with(mut self, option: &'static str, set: impl FnOnce(&mut Leaf)) -> Self {
        if let Node::Leaf(leaf) = &mut self.node {
            set(leaf);
        } else {
            self.misplaced = Some(option);
        }
        self
    }

    /// The driver behind a cache. Only [`super::Device::load`] and
    /// [`super::Device::names`] use the answers that it keeps. Every read that
    /// protects a write goes to the device, and each write empties the cache.
    /// An archive is never kept.
    #[must_use]
    pub fn cached(self, options: CacheOptions) -> Self {
        Self::of(Node::Cached(Box::new(self), options))
    }

    /// Compose a bare REST or tmsh driver with one or more specialised routes.
    /// Use the same connection bindings as the primary, so the routes retain its
    /// account, endpoint and transport trust. This operation does not contact
    /// the device. Normal qualification and device checks still apply.
    ///
    /// The result can be registered with an adaptor, put in an ordered list or
    /// wrapped in a cache.
    ///
    /// # Errors
    /// Refuses duplicate routes, legacy leaf options and carriers without the
    /// required connection lineage. REST accepts only the TMUI route.
    pub fn routed(
        primary: impl Into<Self>,
        routes: impl IntoIterator<Item = DriverRoute>,
    ) -> Result<Self, Error> {
        let Self {
            node: Node::Leaf(leaf),
            misplaced: None,
        } = primary.into()
        else {
            return Err(invalid(
                "a routed driver needs a bare REST or tmsh driver".into(),
            ));
        };
        let primary = leaf.connection();
        let tmsh = matches!(leaf.route, Route::Tmsh(_));
        if !matches!(leaf.route, Route::Rest(_) | Route::Tmsh(_)) || !leaf.legacy.is_empty() {
            return Err(invalid(
                "a routed driver needs a bare REST or tmsh driver".into(),
            ));
        }
        let same_scope = |carrier: &Connection| {
            primary.account() == carrier.account() && primary.authority() == carrier.authority()
        };
        if primary.account().is_none_or(str::is_empty)
            || primary.authority().is_none_or(str::is_empty)
            || primary
                .shell_rest_origin()
                .is_some_and(|rest| !same_scope(rest))
        {
            return Err(invalid(
                "the primary driver needs one account and endpoint".into(),
            ));
        }
        let mut extra = ExtraRoutes::default();
        for route in routes {
            let (name, carrier, bound, slot) = match route {
                DriverRoute::Tmui(carrier) => {
                    let origin = if tmsh {
                        primary.shell_rest_origin()
                    } else {
                        Some(primary)
                    };
                    carrier.plain("the TMUI route")?;
                    let bound = origin.is_some_and(|rest| rest.same_binding(&carrier));
                    ("TMUI", carrier, bound, &mut extra.tmui)
                }
                DriverRoute::AsmShell(carrier) if tmsh => {
                    let bound = carrier
                        .asm_shell_origin()
                        .is_some_and(|shell| shell.same_binding(primary));
                    ("ASM over shell", carrier, bound, &mut extra.asm)
                }
                DriverRoute::ZoneRunnerShell(carrier) if tmsh => {
                    carrier.shell_carrier("the ZoneRunner route")?;
                    let bound = carrier.same_binding(primary);
                    ("ZoneRunner shell", carrier, bound, &mut extra.shell)
                }
                _ => return Err(invalid("REST takes only a TMUI route".into())),
            };
            if !bound || !same_scope(&carrier) {
                return Err(invalid(format!(
                    "the {name} route must keep the primary connection and account"
                )));
            }
            if slot.replace(carrier).is_some() {
                return Err(invalid(format!("duplicate {name} route")));
            }
        }
        if extra.is_empty() {
            return Err(invalid("a routed driver needs at least one route".into()));
        }
        Ok(Self::of(Node::Routed(leaf, extra)))
    }

    /// Composes drivers with [`ListRule::Ordered`]. Use [`ListDriver::new`]
    /// to name the rule when building a driver tree.
    #[must_use]
    pub fn list(drivers: impl IntoIterator<Item = impl Into<Self>>) -> Self {
        ListDriver::new(drivers, ListRule::Ordered).into()
    }

    /// The list of the driver of each connection, in the order of the
    /// connections. With HTTPS and then SSH, tmsh gives what iControl REST does
    /// not have. The second driver of one sort has a number in its name, such
    /// as `rest-2`.
    #[must_use]
    pub fn over(connections: impl IntoIterator<Item = Connection>) -> Self {
        let mut count: BTreeMap<&'static str, usize> = BTreeMap::new();
        Self::list(connections.into_iter().map(|connection| {
            let mut driver = Self::from(connection);
            if let Node::Leaf(leaf) = &mut driver.node {
                let kind = leaf.route.name();
                let count = count.entry(kind).or_default();
                *count += 1;
                leaf.name = (*count > 1).then(|| format!("{kind}-{count}"));
            }
            driver
        }))
    }

    /// The driver with another name, for provenance, errors and the journal. The
    /// default is `rest`, `tmsh`, `tmctl` or `archive`. Two drivers of a device
    /// cannot have one name. A recovery needs the name that the run had.
    #[must_use]
    pub fn named(self, name: &str) -> Self {
        self.with("a name", |leaf| leaf.name = Some(name.into()))
    }

    /// Read an archive with an optional expected format and a passphrase token.
    /// The adaptor resolves the token only when an encrypted archive needs it.
    #[must_use]
    pub fn archive(
        driver: &ArchiveDriver<Connection>,
        format: Option<Format>,
        passphrase: Option<SecretToken>,
    ) -> Self {
        Self::real(Route::Archive {
            connection: driver.source().clone(),
            format,
            passphrase,
            limits: driver.limits(),
        })
    }

    /// Bind an archive reader to the protected providers used by the adaptor.
    ///
    /// # Errors
    /// The driver or its connection does not read archive bytes.
    #[doc(hidden)]
    pub fn archive_codec(&self, providers: &Providers) -> Result<ArchiveCodec, Problem> {
        match &self.node {
            Node::Leaf(leaf) => leaf.archive_codec(providers),
            _ => Err(Problem::new(
                Class::Invalid,
                "bigip.adaptor.drivers",
                "the driver does not read archives",
            )),
        }
    }

    /// The connection of a real driver. `None` for a cache and a list.
    #[must_use]
    pub fn connection(&self) -> Option<&Connection> {
        match &self.node {
            Node::Leaf(leaf) => Some(leaf.connection()),
            _ => None,
        }
    }

    /// The tmsh driver with a carrier of the `/mgmt/tm/asm` routes of the
    /// same device, such as [`Connection::asm_shell`]. It reads and writes
    /// WAF policies through it. The REST driver carries these routes in its
    /// own session, so it refuses this option when the adaptor opens.
    #[must_use]
    pub fn with_asm(self, carrier: Connection) -> Self {
        self.with("an asm carrier", |leaf| leaf.legacy.asm = Some(carrier))
    }

    /// The tmsh driver with a shell of the same device, such as SSH with a
    /// bash login, for `ZoneRunner`. Without one, the tmsh driver runs the
    /// commands of the name server through `run util bash -c`. Only an
    /// administrator has a shell. Only the tmsh driver takes it.
    #[must_use]
    pub fn with_shell(self, shell: Connection) -> Self {
        self.with("a shell", |leaf| leaf.legacy.shell = Some(shell))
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
    pub fn with_tmui(self, https: Connection) -> Self {
        self.with("a tmui driver", |leaf| leaf.legacy.tmui = Some(https))
    }

    /// The real drivers, in order.
    fn leaves(&self) -> Vec<(&Leaf, &ExtraRoutes)> {
        match &self.node {
            Node::Leaf(leaf) => vec![(leaf, &leaf.legacy)],
            Node::Routed(leaf, routes) => vec![(leaf, routes)],
            Node::Cached(driver, _) => driver.leaves(),
            Node::List(list) => list.drivers.iter().flat_map(Self::leaves).collect(),
        }
    }

    /// Puts the provider of an adaptor in each connection, unless the
    /// connection has one of its own.
    pub(super) fn claim(
        &self,
        provider: Option<&Arc<dyn CredentialProvider>>,
        owner: &Arc<Owner>,
    ) -> Result<(), Problem> {
        let Some(provider) = provider else {
            return Ok(());
        };
        self.connection_refs()
            .try_for_each(|connection| connection.claim(provider, owner))
    }

    pub(super) fn connections(&self) -> Vec<Connection> {
        self.connection_refs().cloned().collect()
    }

    fn connection_refs(&self) -> impl Iterator<Item = &Connection> {
        self.leaves().into_iter().flat_map(|(leaf, routes)| {
            std::iter::once(leaf.connection())
                .chain(routes.asm.as_ref())
                .chain(routes.shell.as_ref())
                .chain(routes.tmui.as_ref())
        })
    }

    /// The reader of the access of the first account.
    pub(super) fn reader(&self, authority: &str) -> Option<AccessReader> {
        self.access_driver()?.reader(authority)
    }

    fn access_driver(&self) -> Option<&Leaf> {
        self.leaves()
            .into_iter()
            .map(|(leaf, _)| leaf)
            .find(|leaf| {
                matches!(leaf.route, Route::Rest(_) | Route::Tmsh(_))
                    && leaf.connection().account().is_some()
            })
    }

    fn first_rest(&self) -> Option<&Connection> {
        self.leaves()
            .into_iter()
            .find_map(|(leaf, _)| match &leaf.route {
                Route::Rest(connection) => Some(connection),
                _ => None,
            })
    }

    /// The exchange of the first REST driver, with its login.
    pub(super) fn rest(&self) -> Option<Arc<dyn HttpExchange>> {
        self.first_rest()?.http("statistics").ok()
    }

    /// Probes the account of the first REST driver using its plain carrier.
    pub(super) fn first_contact(
        &self,
        authority: &str,
        providers: &Providers,
    ) -> Option<bigip_adaptor::baseline::first_contact::Probe> {
        bootstrap_probe(self.first_rest()?, authority, providers)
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

    /// The live drivers. `changes` is the record of the writes of the device.
    pub(super) fn open(
        &self,
        authority: &str,
        providers: &Providers,
        changes: &Changes,
    ) -> Result<Opened, Error> {
        let mut tree = Tree {
            authority,
            providers,
            // A tmsh driver alone reads the identity by itself.
            rest: self.first_rest(),
            changes,
            caches: vec![],
        };
        match self.bind(&mut tree)? {
            Part::Statistics(_) => Err(invalid(format!(
                "the tmctl driver of {authority} needs a REST or tmsh configuration driver"
            ))),
            Part::Configuration(reads, writes) => Ok(Opened {
                writes: writes.map(|transactions| {
                    changes.watch(Writes {
                        transactions,
                        source: reads.source.clone(),
                    })
                }),
                reads: Bound::Codec(reads.source),
                caches: tree.caches,
            }),
        }
    }

    fn bind(&self, tree: &mut Tree<'_>) -> Result<Part, Error> {
        let authority = tree.authority;
        if let Some(option) = self.misplaced {
            return Err(invalid(format!(
                "a cache or a list of {authority} has {option}; give it to the driver in it"
            )));
        }
        match &self.node {
            Node::Leaf(leaf) => leaf.bind(tree, &leaf.legacy),
            Node::Routed(leaf, routes) => leaf.bind(tree, routes),
            Node::Cached(driver, options) => match driver.bind(tree)? {
                Part::Statistics(_) => Err(invalid(format!(
                    "a cache of {authority} has only a tmctl driver, and no cache keeps statistics"
                ))),
                Part::Configuration(reads, writes) => {
                    let cache = Cached::new(reads.source, options.clone(), tree.changes);
                    tree.caches.push(cache.clone());
                    let reads = Reads {
                        source: Arc::new(cache),
                        ..reads
                    };
                    Ok(Part::Configuration(reads, writes))
                }
            },
            Node::List(list) => list.bind(tree),
        }
    }
}

impl ListDriver {
    /// Builds a composition for one authority. The adaptor validates the
    /// children when it opens the driver. A single child runs as-is.
    #[must_use]
    pub fn new(drivers: impl IntoIterator<Item = impl Into<Driver>>, rule: ListRule) -> Self {
        Self {
            drivers: drivers.into_iter().map(Into::into).collect(),
            rule,
        }
    }

    fn bind(&self, tree: &mut Tree<'_>) -> Result<Part, Error> {
        match self.drivers.as_slice() {
            [] => Err(invalid(format!("no driver for {}", tree.authority))),
            [one] => one.bind(tree),
            many => match self.rule {
                ListRule::Ordered => bind_ordered(many, tree),
            },
        }
    }
}

fn bind_ordered(many: &[Driver], tree: &mut Tree<'_>) -> Result<Part, Error> {
    let authority = tree.authority;
    let mut drivers = Vec::new();
    let mut statistics = Vec::new();
    for driver in many {
        match driver.bind(tree)? {
            Part::Statistics(route) => statistics.push(route),
            Part::Configuration(_, None) => {
                return Err(invalid(format!(
                    "an archive must be the only driver of {authority}"
                )));
            }
            Part::Configuration(reads, Some(transactions)) => {
                statistics.extend(reads.statistics);
                drivers.push(ordered::Driver {
                    name: transactions.drivers().join(", "),
                    source: reads.source,
                    transactions,
                });
            }
        }
    }
    if drivers.is_empty() {
        return Err(invalid(format!(
            "the tmctl drivers of {authority} need a REST or tmsh configuration driver"
        )));
    }
    let ordered = Arc::new(Ordered::new(drivers)?.with_statistics_routes(statistics.clone()));
    let reads = Reads {
        source: ordered.clone(),
        statistics,
    };
    Ok(Part::Configuration(reads, Some(ordered)))
}

impl ExtraRoutes {
    fn is_empty(&self) -> bool {
        self.asm.is_none() && self.shell.is_none() && self.tmui.is_none()
    }
}

impl Leaf {
    fn of(route: Route) -> Self {
        Self {
            route,
            name: None,
            legacy: ExtraRoutes::default(),
        }
    }

    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or(self.route.name())
    }

    fn connection(&self) -> &Connection {
        self.route.connection()
    }

    /// The codec with the name of the driver.
    fn part(&self, source: Arc<dyn Source>, writes: Option<Arc<dyn Transactions>>) -> Part {
        let source: Arc<dyn Source> = Arc::new(NamedSource::new(self.name(), source));
        let named = |writes| Arc::new(NamedWrites::new(self.name(), writes)) as _;
        let reads = Reads {
            statistics: vec![stats::Route::Codec(source.clone())],
            source,
        };
        Part::Configuration(reads, writes.map(named))
    }

    /// Bind an archive reader to the protected providers used by the adaptor.
    ///
    /// # Errors
    /// The driver or its connection does not read archive bytes.
    fn archive_codec(&self, providers: &Providers) -> Result<ArchiveCodec, Problem> {
        let Route::Archive {
            connection,
            format,
            passphrase,
            limits,
        } = &self.route
        else {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.adaptor.drivers",
                "the driver does not read archives",
            ));
        };
        let mut codec =
            ArchiveCodec::new(connection.byte_source("the archive driver")?).with_limits(*limits);
        if let Some(format) = format {
            codec = codec.format(*format);
        }
        if let (Some(token), Some(resolver)) = (passphrase, &providers.secrets) {
            codec = codec.passphrase_token(Arc::clone(resolver), token.clone());
        }
        Ok(codec)
    }

    /// The codec of the tmui driver, if the driver has one.
    fn tmui_codec(routes: &ExtraRoutes, authority: &str) -> Result<Option<TmuiCodec>, Error> {
        let Some(https) = &routes.tmui else {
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
        if !self.legacy.is_empty() {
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
                    .tmsh_for_shell_access()
                    .map(|carrier| access::tmsh_reader(carrier, account))
            }
        });
        Ok(stats::Route::Tmctl {
            driver: Arc::new(TmctlDriver::new(shell)),
            access,
        })
    }

    /// The reads and the writes of this driver.
    fn bind(&self, tree: &Tree<'_>, routes: &ExtraRoutes) -> Result<Part, Error> {
        let (authority, providers) = (tree.authority, tree.providers);
        let name = self.route.name();
        if !matches!(self.route, Route::Tmsh(_)) && (routes.asm.is_some() || routes.shell.is_some())
        {
            return Err(invalid(format!(
                "only a tmsh driver takes an asm carrier or a shell; the {name} driver of {authority} has one"
            )));
        }
        let tmui = Self::tmui_codec(routes, authority)?;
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
                self.part(Arc::new(codec.clone()), Some(Arc::new(codec)))
            }
            Route::Tmsh(connection) => {
                connection.tmsh_carrier("the tmsh driver")?;
                let carrier: Arc<dyn bigip_transport::TmshCarrier> = Arc::new(connection.clone());
                let codec = TmshCodec::new(carrier);
                let codec = match &providers.secrets {
                    Some(resolver) => codec.with_secrets(Arc::clone(resolver)),
                    None => codec,
                };
                let codec = match &routes.shell {
                    Some(shell) => codec.with_shell(shell.shell_carrier("a shell for ZoneRunner")?),
                    None => codec,
                };
                let codec = match tmui {
                    Some(tmui) => codec.with_tmui(tmui),
                    None => codec,
                };
                let codec = match tree.rest {
                    Some(rest) => codec.with_rest(rest.http("the identity of the device")?),
                    None => codec,
                };
                let codec = Arc::new(match &routes.asm {
                    Some(asm) => codec.with_asm(asm.http("the /mgmt/tm/asm routes")?),
                    None => codec,
                });
                self.part(codec.clone(), Some(codec))
            }
            Route::Tmctl(connection) => Part::Statistics(self.tmctl_route(authority, connection)?),
            Route::Archive { .. } => {
                if tmui.is_some() {
                    return Err(invalid(format!(
                        "the archive driver of {authority} is read-only, so it takes no tmui driver"
                    )));
                }
                self.part(Arc::new(self.archive_codec(providers)?), None)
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
        Self::real(match connection.carries() {
            Carries::Rest => Route::Rest(connection),
            Carries::Tmsh => Route::Tmsh(connection),
            Carries::Shell => Route::Tmctl(connection),
            Carries::Archive => Route::Archive {
                connection,
                format: None,
                passphrase: None,
                limits: Limits::default(),
            },
        })
    }
}

impl From<RestDriver<Connection>> for Driver {
    /// The iControl REST driver, for reads and writes. The adaptor uses its
    /// connection; the resolver of secrets comes from the providers.
    fn from(driver: RestDriver<Connection>) -> Self {
        Self::real(Route::Rest(driver.exchange().clone()))
    }
}

impl From<TmshDriver<Connection>> for Driver {
    /// The tmsh driver, for reads and writes.
    fn from(driver: TmshDriver<Connection>) -> Self {
        Self::real(Route::Tmsh(driver.carrier().clone()))
    }
}

impl From<TmctlDriver<Connection>> for Driver {
    /// The tmctl driver, for the statistics facet over a device shell.
    fn from(driver: TmctlDriver<Connection>) -> Self {
        Self::real(Route::Tmctl(driver.carrier().clone()))
    }
}

impl From<ArchiveDriver<Connection>> for Driver {
    /// The archive driver: read-only, with an offline authority.
    fn from(driver: ArchiveDriver<Connection>) -> Self {
        Self::archive(&driver, None, None)
    }
}

impl From<ListDriver> for Driver {
    fn from(driver: ListDriver) -> Self {
        Self::of(Node::List(driver))
    }
}

impl From<Vec<Driver>> for Driver {
    fn from(drivers: Vec<Driver>) -> Self {
        Self::list(drivers)
    }
}

impl<const N: usize> From<[Driver; N]> for Driver {
    fn from(drivers: [Driver; N]) -> Self {
        Self::list(drivers)
    }
}

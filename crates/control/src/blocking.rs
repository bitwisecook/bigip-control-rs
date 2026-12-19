// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The sync form, with the same names as the async form at the root.
//!
//! ```
//! use bigip_control::blocking::{Adaptor, Profile, Providers};
//! use bigip_control::{Call, pool};
//! # let device = bigip_transport_fixture::Device::with_pool("/P/checkout", &[("/P/web1:8443", 2)]);
//! let adaptor = Adaptor::open([("east-a", Profile::rest(device.clone()))], Providers::in_memory())?;
//! let device = adaptor.device("east-a")?;
//! let call = Call::new();
//! let mut tx = device.transaction(None);
//! tx.edit(&pool("/P/checkout"), |p| {
//!     p.member("/P/web1:8443").set_ratio(5);
//! });
//! tx.load(&call)?;
//! let preview = tx.preview();
//! assert_eq!(preview.units[0].writes.len(), 1);
//! let outcome = tx.commit(&call)?;
//! assert!(outcome.is_committed());
//! # Ok::<(), bigip_control::Error>(())
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use bigip_adaptor::access::{self, AccountRef};
use bigip_adaptor::appliance::AccessReader;
use bigip_adaptor::ordered::{Driver, Ordered};
use bigip_adaptor::port::Unit;
use bigip_adaptor::codec::rest::RestCodec;
use bigip_adaptor::codec::tmsh::TmshCodec;
use bigip_adaptor::{
    Appliance, Bound, ObservationSource, Preview, Read, Source, View, Writes, codec::archive::ArchiveCodec,
};
use bigip_call::secret::SecretToken;
use bigip_call::{Call, Class, Conflict, Error, Problem, RunRef};
use bigip_execution::{
    AuditPolicy, Claim, Executor, FileStore, Gate, MemoryStore, RunRecord, RunState, Store,
    problem_of,
};
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Change, Desired, Edit, FieldPath};
use bigip_secrets::SecretResolver;
use bigip_transport::{ByteSource, HttpExchange, TmshCarrier};
use serde_json::{Value as Json, json};

/// The version of the stored form of a preview.
mod estate;
mod traffic;

pub use bigip_execution::estate::{EstateState, Phase, ReleasePolicy};
pub use estate::{EstateStatus, PreparedEstate};
pub use traffic::{Cohort, EstateGuarantee, ServingPath, TrafficPlan};

const STORED_VERSION: u64 = 1;

/// Seconds since 1970.
fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn preview_digest(preview: &Json) -> String {
    bigip_adaptor::stored_digest(preview)
}

/// How to reach one device, and the account of the session.
#[derive(Clone)]
pub struct Profile {
    route: Route,
    account: Option<Box<str>>,
    asm: Option<Arc<dyn bigip_transport::HttpExchange>>,
    shell: Option<Arc<dyn bigip_transport::ShellCarrier>>,
    tmui: Option<bigip_adaptor::codec::tmui::TmuiCodec>,
}

#[derive(Clone)]
enum Route {
    /// iControl REST, for reads and writes.
    Rest(Arc<dyn HttpExchange>),
    /// tmsh, for reads and writes.
    Tmsh(Arc<dyn TmshCarrier>),
    /// An archive, read-only, with an offline authority.
    Archive(Arc<dyn ByteSource>),
    /// More than one driver of one device, in order.
    Ordered(Vec<Profile>),
}

impl Profile {
    fn of(route: Route) -> Self {
        Self {
            route,
            account: None,
            asm: None,
            shell: None,
            tmui: None,
        }
    }

    /// The profile with the Configuration utility of the same device, for
    /// the items that only the GUI writes, such as the metadata formats of
    /// PEM service chains. The driver logs in through the login form with
    /// these credentials, and names `origin`, such as
    /// `https://bigip.example`, as the referrer of each request, as a
    /// browser does. An account whose password expired is refused: it must
    /// change its password first. Without a tmui driver, a change to such an
    /// item is refused.
    #[must_use]
    pub fn with_tmui(
        mut self,
        exchange: impl HttpExchange + 'static,
        credentials: bigip_driver_tmui::Credentials,
        origin: &str,
    ) -> Self {
        let exchange: Arc<dyn HttpExchange> = Arc::new(exchange);
        self.tmui = Some(bigip_adaptor::codec::tmui::TmuiCodec::new(
            bigip_driver_tmui::TmuiDriver::new(exchange, credentials).with_origin(origin),
        ));
        self
    }

    /// The profile with a shell of the same device, such as SSH with a bash
    /// login, for `ZoneRunner`. Without one, a tmsh profile runs the commands
    /// of the name server through `run util bash -c`. Only an administrator
    /// has a shell.
    #[must_use]
    pub fn with_shell(mut self, carrier: impl bigip_transport::ShellCarrier + 'static) -> Self {
        self.shell = Some(Arc::new(carrier));
        self
    }

    /// The profile with a carrier of the `/mgmt/tm/asm` routes of the same
    /// device, such as asm over shell. A tmsh profile reads and writes WAF
    /// policies through it. A REST profile carries these routes in its own
    /// session.
    #[must_use]
    pub fn with_asm(mut self, carrier: impl bigip_transport::HttpExchange + 'static) -> Self {
        self.asm = Some(Arc::new(carrier));
        self
    }

    /// A REST profile over an exchange.
    pub fn rest(exchange: impl HttpExchange + 'static) -> Self {
        Self::of(Route::Rest(Arc::new(exchange)))
    }

    /// A REST profile over an exchange that other profiles also use.
    #[must_use]
    pub fn rest_shared(exchange: Arc<dyn HttpExchange>) -> Self {
        Self::of(Route::Rest(exchange))
    }

    /// A tmsh profile over a carrier.
    pub fn tmsh(carrier: impl TmshCarrier + 'static) -> Self {
        Self::of(Route::Tmsh(Arc::new(carrier)))
    }

    /// A tmsh profile over a carrier that other profiles also use.
    #[must_use]
    pub fn tmsh_shared(carrier: Arc<dyn TmshCarrier>) -> Self {
        Self::of(Route::Tmsh(carrier))
    }

    /// An archive profile.
    pub fn archive(bytes: impl ByteSource + 'static) -> Self {
        Self::of(Route::Archive(Arc::new(bytes)))
    }

    /// One device through more than one driver, in this order, such as
    /// REST and then tmsh. A read uses the first driver that answers, and
    /// the next driver only after a failure with `NotSent`. A field that a
    /// driver does not give comes from the next driver that gives it. A
    /// write goes through the first driver that can carry it; a change that
    /// one driver cannot carry runs as ordered groups, each with its
    /// readback. Each profile keeps its account and its carrier of the
    /// `/mgmt/tm/asm` routes; the first account reads the roles of the
    /// session.
    #[must_use]
    pub fn ordered(profiles: impl IntoIterator<Item = Profile>) -> Self {
        let mut flat = Vec::new();
        for profile in profiles {
            match profile.route {
                Route::Ordered(inner) => flat.extend(inner),
                _ => flat.push(profile),
            }
        }
        let account = flat.iter().find_map(|p| p.account.clone());
        Self {
            route: Route::Ordered(flat),
            account,
            asm: None,
            shell: None,
            tmui: None,
        }
    }

    /// The same profile, for the session of this account. The first
    /// `qualify` reads the login shell and the roles of the account, and
    /// refuses an operation that its roles do not permit.
    #[must_use]
    pub fn account(self, name: &str) -> Self {
        Self {
            account: Some(name.into()),
            ..self
        }
    }

    /// A REST profile over HTTPS to a management authority, such as
    /// `bigip.example:443`, with the credentials of one account. The REST
    /// driver logs in, and renews a managed token. A profile with a user
    /// reads the roles of that user.
    ///
    /// # Errors
    /// `invalid` for an authority that is not valid or that holds credentials.
    #[cfg(not(target_family = "wasm"))]
    pub fn https(
        authority: &str,
        credentials: bigip_driver_rest::Credentials,
        options: &bigip_transport_https::Options,
    ) -> Result<Self, Error> {
        let https = bigip_transport_https::Https::new(authority, options).map_err(|error| {
            Problem::new(Class::Invalid, "bigip.profile.authority", error.to_string())
        })?;
        let user = match &credentials {
            bigip_driver_rest::Credentials::Basic { user, .. }
            | bigip_driver_rest::Credentials::Login { user, .. } => Some(user.clone()),
            bigip_driver_rest::Credentials::Token(_) => None,
        };
        let profile = Self::rest(bigip_driver_rest::Session::new(https, credentials));
        Ok(match user {
            Some(user) => profile.account(&user),
            None => profile,
        })
    }

    /// The reader of the access of the account, for a route that can read it.
    fn reader(&self, authority: &str) -> Option<AccessReader> {
        let account = AccountRef {
            name: self.account.clone()?,
            authority: authority.into(),
        };
        match &self.route {
            Route::Rest(exchange) => Some(access::rest_reader(Arc::clone(exchange), account)),
            Route::Tmsh(carrier) => Some(access::tmsh_reader(Arc::clone(carrier), account)),
            Route::Archive(_) => None,
            Route::Ordered(profiles) => profiles
                .iter()
                .find(|p| p.account.is_some())
                .and_then(|p| p.reader(authority)),
        }
    }
}

/// The reads and the writes of one profile.
fn bind(
    authority: &str,
    profile: Profile,
    providers: &Providers,
) -> Result<(Bound, Option<Writes>), Error> {
    Ok(match profile.route {
        Route::Rest(exchange) => {
            let codec = match &providers.secrets {
                Some(resolver) => RestCodec::with_secrets(exchange, Arc::clone(resolver)),
                None => RestCodec::new(exchange),
            };
            let codec = match &profile.tmui {
                Some(tmui) => codec.with_tmui(tmui.clone()),
                None => codec,
            };
            let writes = Writes {
                transactions: Arc::new(codec.clone()),
                source: Arc::new(codec.clone()),
            };
            (Bound::Codec(Arc::new(codec)), Some(writes))
        }
        Route::Tmsh(carrier) => {
            let codec = TmshCodec::new(carrier);
            let codec = match &profile.shell {
                Some(shell) => codec.with_shell(Arc::clone(shell)),
                None => codec,
            };
            let codec = match &profile.tmui {
                Some(tmui) => codec.with_tmui(tmui.clone()),
                None => codec,
            };
            let codec = Arc::new(match &profile.asm {
                Some(asm) => codec.with_asm(Arc::clone(asm)),
                None => codec,
            });
            let writes = Writes {
                transactions: codec.clone(),
                source: codec.clone(),
            };
            (Bound::Codec(codec), Some(writes))
        }
        Route::Archive(bytes) => (Bound::Codec(Arc::new(ArchiveCodec::new(bytes))), None),
        Route::Ordered(profiles) => {
            let mut drivers = Vec::new();
            for profile in profiles {
                let name = match profile.route {
                    Route::Rest(_) => "rest",
                    Route::Tmsh(_) => "tmsh",
                    Route::Archive(_) | Route::Ordered(_) => {
                        return Err(Problem::new(
                            Class::Invalid,
                            "bigip.profile.drivers",
                            format!(
                                "an ordered profile of {authority} holds only REST and tmsh profiles"
                            ),
                        )
                        .into());
                    }
                };
                let (_, writes) = bind(authority, profile, providers)?;
                let writes = writes.expect("a REST or tmsh profile writes");
                drivers.push(Driver {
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
            (Bound::Codec(ordered), Some(writes))
        }
    })
}

impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let route = match self.route {
            Route::Rest(_) => "rest",
            Route::Tmsh(_) => "tmsh",
            Route::Archive(_) => "archive",
            Route::Ordered(_) => "ordered",
        };
        f.debug_struct("Profile")
            .field("route", &route)
            .field("account", &self.account)
            .field("asm", &self.asm.is_some())
            .field("shell", &self.shell.is_some())
            .field("tmui", &self.tmui.is_some())
            .finish()
    }
}

/// The providers of an adaptor: the journal, and the resolver of secrets.
#[derive(Clone)]
pub struct Providers {
    store: Arc<dyn Store>,
    secrets: Option<Arc<dyn SecretResolver>>,
}

impl std::fmt::Debug for Providers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Providers").finish_non_exhaustive()
    }
}

/// One of the two entries for a provider of the customer.
#[derive(Clone)]
pub enum Entry {
    /// Canonical observations, such as from a cache, a collector or an
    /// inventory.
    Observations(Arc<dyn ObservationSource>),
    /// A user driver: native records that a codec reads.
    Driver(Arc<dyn Source>),
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Observations(source) => write!(f, "Entry::Observations({})", source.name()),
            Self::Driver(_) => f.write_str("Entry::Driver"),
        }
    }
}

/// Where the core can call a function of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Only on the thread of the caller. The async form calls it inline.
    Caller,
    /// On any thread, such as the bounded pool of the async form.
    Any,
}

impl Providers {
    /// A local journal in a directory. Every live write has a durable journal.
    ///
    /// # Errors
    /// The problem of the file system.
    pub fn journal(directory: impl Into<PathBuf>) -> Result<Self, Error> {
        Ok(Self {
            store: Arc::new(FileStore::open(&directory.into())?),
            secrets: None,
        })
    }

    /// A journal in memory, for previews, tests and examples.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            store: Arc::new(MemoryStore::default()),
            secrets: None,
        }
    }

    /// A store that the host gives.
    #[must_use]
    pub fn store(store: Arc<dyn Store>) -> Self {
        Self {
            store,
            secrets: None,
        }
    }

    /// The providers with the resolver that the drivers call for each secret
    /// token, just before the send.
    #[must_use]
    pub fn secrets(mut self, resolver: Arc<dyn SecretResolver>) -> Self {
        self.secrets = Some(resolver);
        self
    }
}

struct Registered {
    appliance: Arc<Appliance>,
    place: Place,
    /// The writes in parallel of this process on the appliance.
    gate: Arc<Gate>,
}

struct Shared {
    devices: RwLock<BTreeMap<String, Registered>>,
    store: Arc<dyn Store>,
}

/// The one front door. It holds the devices, the providers and the journal.
#[derive(Clone)]
pub struct Adaptor(Arc<Shared>);

impl std::fmt::Debug for Adaptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let devices: Vec<String> = self
            .0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
        f.debug_struct("Adaptor")
            .field("devices", &devices)
            .finish_non_exhaustive()
    }
}

impl Adaptor {
    /// Opens an adaptor for profiles keyed by authority.
    ///
    /// # Errors
    /// `invalid` for an authority with two profiles.
    pub fn open<'a>(
        profiles: impl IntoIterator<Item = (&'a str, Profile)>,
        providers: Providers,
    ) -> Result<Self, Error> {
        let mut devices = BTreeMap::new();
        for (authority, profile) in profiles {
            if devices.contains_key(authority) {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.adaptor.profile",
                    format!("two profiles for {authority}"),
                )
                .into());
            }
            let reader = profile.reader(authority);
            let (reads, writes) = bind(authority, profile, &providers)?;
            let appliance = Appliance::new(authority, reads, writes);
            let appliance = Arc::new(match reader {
                Some(reader) => appliance.with_access_reader(reader),
                None => appliance,
            });
            devices.insert(
                authority.to_owned(),
                Registered {
                    appliance,
                    place: Place::Any,
                    gate: Arc::new(Gate::default()),
                },
            );
        }
        Ok(Self(Arc::new(Shared {
            devices: RwLock::new(devices),
            store: providers.store,
        })))
    }

    /// Registers a source of the customer for the reads of an authority, with
    /// the place where the core can call it. Writes keep the route of the
    /// profile; an authority with only a source is read-only.
    pub fn add_source(&self, authority: &str, entry: Entry, place: Place) {
        let reads = match entry {
            Entry::Observations(source) => Bound::Observations(source),
            Entry::Driver(source) => Bound::Codec(source),
        };
        let mut devices = self
            .0
            .devices
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let appliance = devices.get(authority).map_or_else(
            || Appliance::new(authority, reads.clone(), None),
            |r| r.appliance.with_reads(reads.clone()),
        );
        // A new source keeps the gate, so the writes that run now still hold it.
        let gate = devices
            .get(authority)
            .map_or_else(|| Arc::new(Gate::default()), |r| Arc::clone(&r.gate));
        devices.insert(
            authority.into(),
            Registered {
                appliance: Arc::new(appliance),
                place,
                gate,
            },
        );
    }

    /// The place where the core can call the reads of an authority.
    #[must_use]
    pub fn place(&self, authority: &str) -> Place {
        self.0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(authority)
            .map_or(Place::Any, |r| r.place)
    }

    /// The device of an authority. No I/O.
    ///
    /// # Errors
    /// `not-found` for an authority that the adaptor does not have.
    pub fn device(&self, authority: &str) -> Result<Device, Error> {
        if !self
            .0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(authority)
        {
            return Err(Problem::new(
                Class::NotFound,
                "bigip.adaptor.authority",
                format!("no profile for {authority}"),
            )
            .into());
        }
        Ok(Device {
            adaptor: self.clone(),
            authority: authority.into(),
        })
    }

    /// Finds a run by its ID, from this or another process.
    ///
    /// # Errors
    /// `not-found` for a run that the journal does not have.
    pub fn run(&self, id: &str) -> Result<Run, Error> {
        let record = self.0.store.get(id)?.ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.run.not-found",
                format!("no run {id}"),
            )
        })?;
        Ok(Run {
            adaptor: self.clone(),
            id: RunRef(record.id),
            authority: record.authority,
        })
    }

    /// Continues each run of the journal that has no final outcome, and
    /// removes what committed runs left once no late commit can use it.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn recover(&self, call: &Call) -> Result<Vec<RunStatus>, Error> {
        let mut out = Vec::new();
        let appliances: Vec<(Arc<Appliance>, Arc<Gate>)> = self
            .0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|r| (Arc::clone(&r.appliance), Arc::clone(&r.gate)))
            .collect();
        for (appliance, gate) in appliances.iter().filter(|(a, _)| a.writes().is_some()) {
            let executor = Executor::new(self.0.store.as_ref(), appliance).gated(gate);
            out.extend(
                executor
                    .recover(call, bigip_execution::LATE_COMMIT)?
                    .into_iter()
                    .map(RunStatus::from),
            );
        }
        Ok(out)
    }

    fn appliance(&self, authority: &str) -> Result<Arc<Appliance>, Error> {
        let devices = self
            .0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        devices
            .get(authority)
            .map(|r| Arc::clone(&r.appliance))
            .ok_or_else(|| {
                Problem::new(
                    Class::NotFound,
                    "bigip.adaptor.authority",
                    format!("no profile for {authority}"),
                )
                .into()
            })
    }

    fn with_executor<T>(
        &self,
        authority: &str,
        work: impl FnOnce(&Executor<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (appliance, gate) = {
            let devices = self
                .0
                .devices
                .read()
                .unwrap_or_else(PoisonError::into_inner);
            let registered = devices.get(authority).ok_or_else(|| {
                Problem::new(
                    Class::NotFound,
                    "bigip.adaptor.authority",
                    format!("no profile for {authority}"),
                )
            })?;
            (
                Arc::clone(&registered.appliance),
                Arc::clone(&registered.gate),
            )
        };
        work(&Executor::new(self.0.store.as_ref(), &appliance).gated(&gate))
    }
}

/// One device. Every verb for one device is on it.
#[derive(Clone, Debug)]
pub struct Device {
    adaptor: Adaptor,
    authority: String,
}

impl Device {
    /// The authority.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The place where the core can call the reads of this device.
    #[must_use]
    pub fn place(&self) -> Place {
        self.adaptor.place(&self.authority)
    }

    /// The key of an object of a kind that the program does not know. A known
    /// kind uses its own key function, such as [`crate::pool`].
    ///
    /// # Errors
    /// `invalid` for a kind that is not catalogued or a name that is not a
    /// full path.
    pub fn key(&self, kind: &str, path: &str) -> Result<ObjectRef, Error> {
        let kind = bigip_object::Kind::new(kind);
        if bigip_adaptor::schema().get(&kind).is_none() || !path.starts_with('/') {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                format!("{} {path} is not a key of a catalogued kind", kind.path()),
            )
            .into());
        }
        Ok(ObjectRef::new(kind, path))
    }

    /// A transaction from the stored form of its preview, made by
    /// [`Transaction::stored`], maybe in another process. Its `qualify` reads
    /// again and refuses with `stale`, code `bigip.preview.changed`, when a
    /// baseline changed. No I/O.
    ///
    /// # Errors
    /// `invalid` for a stored form of another version or device, and
    /// `integrity` for one whose digest does not match its preview.
    pub fn restore(&self, stored: &Json) -> Result<Transaction, Error> {
        let invalid =
            |message: String| Problem::new(Class::Invalid, "bigip.preview.stored", message);
        if stored["version"] != json!(STORED_VERSION) {
            return Err(
                invalid(format!("a stored preview of version {}", stored["version"])).into(),
            );
        }
        if stored["authority"].as_str() != Some(self.authority.as_str()) {
            return Err(invalid(format!(
                "the stored preview is for {}, not {}",
                stored["authority"], self.authority
            ))
            .into());
        }
        let preview = &stored["preview"];
        if stored["digest"].as_str() != Some(preview_digest(preview).as_str()) {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.preview.digest",
                "the digest of the stored preview does not match it",
            )
            .into());
        }
        let edits = stored["edits"]
            .as_array()
            .and_then(|all| {
                all.iter()
                    .map(bigip_execution::json_edit)
                    .collect::<Option<Vec<_>>>()
            })
            .ok_or_else(|| invalid("an edit of the stored preview does not parse".into()))?;
        let units = preview["units"].as_array().map_or_else(
            || Ok(vec![]),
            |all| {
                all.iter()
                    .map(Unit::from_json)
                    .collect::<Result<Vec<_>, _>>()
            },
        )?;
        let request_id = stored["request_id"]
            .as_str()
            .ok_or_else(|| invalid("the stored preview has no request ID".into()))?;
        Ok(Transaction {
            device: self.clone(),
            request_id: request_id.to_owned(),
            edits,
            baseline: None,
            approved: Some(units),
            run: None,
            irreversible: Irreversible::Refuse,
            ordered: false,
            hold_limit: HOLD_LIMIT,
            owner: stored["owner"].as_str().map(str::to_owned),
            claimed: vec![],
            audit: stored["audit"]
                .as_str()
                .and_then(AuditPolicy::parse)
                .unwrap_or_default(),
        })
    }

    /// Loads objects into an immutable view.
    ///
    /// # Errors
    /// The problem of the source.
    pub fn load(&self, call: &Call, read: impl Into<Read>) -> Result<View, Error> {
        Ok(self.adaptor.appliance(&self.authority)?.load(call, read)?)
    }

    /// A transaction: a draft bound to this device and its journal. No I/O.
    /// It makes a request ID when the program gives none.
    #[must_use]
    pub fn transaction(&self, request_id: Option<&str>) -> Transaction {
        let request_id = request_id.map_or_else(new_request_id, str::to_owned);
        Transaction {
            device: self.clone(),
            request_id,
            edits: vec![],
            baseline: None,
            approved: None,
            run: None,
            irreversible: Irreversible::Refuse,
            ordered: false,
            hold_limit: HOLD_LIMIT,
            owner: None,
            claimed: vec![],
            audit: AuditPolicy::OnRecovery,
        }
    }

    /// Records ownership claims of existing objects: a name binding of each
    /// object to the owner, with its live revision, the actor and the
    /// approval. It changes no field, and it leaves nothing on the device.
    /// The owner can claim again, for example with other managed fields. A
    /// claim must have a live observation, and with `expected` the object
    /// must be as the review read it. All claims are written, or none.
    ///
    /// # Errors
    /// `invalid` for a part or an unknown field, `not-found` for an object
    /// that is not there, `stale` with `bigip.adopt.changed` for an object
    /// that changed since the review, `conflict` with
    /// `bigip.ownership.other` for an object of another owner, or the
    /// problem of the store.
    pub fn adopt(
        &self,
        call: &Call,
        keys: &[ObjectRef],
        adoption: &Adoption,
        expected: Option<&View>,
    ) -> Result<Vec<Claim>, Error> {
        adoption.check()?;
        for key in keys {
            if key.parent.is_some() {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.adopt.invalid",
                    format!("{key} is a part; adopt the object that it is in"),
                )
                .target(key.to_string())
                .into());
            }
            let schema = bigip_adaptor::schema().get(&key.kind);
            if let Some(field) = adoption
                .managed
                .iter()
                .find(|f| schema.is_none_or(|s| s.get(f).is_none()))
            {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.adopt.invalid",
                    format!("{} has no field {field}", key.kind.path()),
                )
                .target(key.to_string())
                .into());
            }
        }
        let live = self.load(call, keys)?;
        let store = &self.adaptor.0.store;
        let at = now_seconds();
        let mut writes = Vec::new();
        for key in keys {
            let observation = live
                .observation(key)
                .filter(|o| o.presence == bigip_object::Presence::Present)
                .ok_or_else(|| {
                    Problem::new(
                        Class::NotFound,
                        "bigip.adopt.absent",
                        format!("{key} is not present, so it cannot be adopted"),
                    )
                    .target(key.to_string())
                })?;
            let digest = bigip_adaptor::port::baseline_digest(observation);
            if let Some(view) = expected {
                let reviewed = view
                    .observation(key)
                    .map(bigip_adaptor::port::baseline_digest);
                if reviewed.as_deref() != Some(digest.as_str()) {
                    return Err(Problem::new(
                        Class::Stale,
                        "bigip.adopt.changed",
                        format!("{key} changed since the review read it"),
                    )
                    .target(key.to_string())
                    .into());
                }
            }
            let old = store.get_claim(&bigip_execution::claim_id(&self.authority, key))?;
            if let Some(old) = &old
                && old.owner != adoption.owner
            {
                return Err(
                    bigip_execution::claimed_by_other(key, old, Some(&adoption.owner)).into(),
                );
            }
            let claim = Claim {
                authority: self.authority.clone(),
                key: bigip_adaptor::port::key_json(key),
                owner: adoption.owner.clone(),
                managed: adoption.managed.clone(),
                revision: observation.provenance.revision,
                digest,
                actor: adoption.actor.clone(),
                approval: adoption.approval.clone(),
                at,
            };
            writes.push((claim, old));
        }
        let mut done: Vec<&(Claim, Option<Claim>)> = Vec::new();
        for write in &writes {
            if let Err(problem) = store.put_claim(&write.0, write.1.as_ref()) {
                // Put back the claims that this call wrote.
                for (claim, old) in done.into_iter().rev() {
                    let _ = match old {
                        Some(old) => store.put_claim(old, Some(claim)),
                        None => store.remove_claim(claim),
                    };
                }
                return Err(problem.into());
            }
            done.push(write);
        }
        Ok(writes.into_iter().map(|(claim, _)| claim).collect())
    }

    /// The ownership claim of each key, or none. Reads the store only.
    ///
    /// # Errors
    /// The problem of the store.
    pub fn claims(&self, keys: &[ObjectRef]) -> Result<Vec<Option<Claim>>, Error> {
        let store = &self.adaptor.0.store;
        Ok(keys
            .iter()
            .map(|key| {
                store.get_claim(&bigip_execution::claim_id(
                    &self.authority,
                    bigip_execution::owned_object(key),
                ))
            })
            .collect::<Result<_, _>>()?)
    }

    /// Ends the management of objects by their owner, and leaves each object
    /// and its configuration in place. Refused while a run that is not final
    /// changes the object.
    ///
    /// # Errors
    /// `invalid` without an actor or an approval, `not-found` with
    /// `bigip.ownership.none` for an object without a claim, `conflict`
    /// with `bigip.ownership.other` for a claim of another owner or
    /// `bigip.ownership.active` while a run changes it, or the problem of
    /// the store.
    pub fn relinquish(&self, keys: &[ObjectRef], adoption: &Adoption) -> Result<Vec<Claim>, Error> {
        adoption.check()?;
        let store = &self.adaptor.0.store;
        let active: Vec<RunRecord> = store
            .all()?
            .into_iter()
            .filter(|run| run.authority == self.authority && !run.state.is_final())
            .collect();
        let mut claims = Vec::new();
        for key in keys {
            let claim = store
                .get_claim(&bigip_execution::claim_id(&self.authority, key))?
                .ok_or_else(|| {
                    Problem::new(
                        Class::NotFound,
                        "bigip.ownership.none",
                        format!("{key} has no ownership claim"),
                    )
                    .target(key.to_string())
                })?;
            if claim.owner != adoption.owner {
                return Err(
                    bigip_execution::claimed_by_other(key, &claim, Some(&adoption.owner)).into(),
                );
            }
            if let Some(run) = active.iter().find(|run| {
                run.edits.iter().any(|edit| {
                    bigip_adaptor::port::json_key(&edit["key"])
                        .is_some_and(|k| bigip_execution::owned_object(&k) == key)
                })
            }) {
                return Err(Problem::new(
                    Class::Conflict,
                    "bigip.ownership.active",
                    format!("the run {} changes {key}, so its claim stays", run.id),
                )
                .target(key.to_string())
                .into());
            }
            claims.push(claim);
        }
        for claim in &claims {
            store.remove_claim(claim)?;
        }
        Ok(claims)
    }
}

/// What an adoption or a relinquishment records: the owner, the managed
/// fields, the actor and the approval.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adoption {
    /// The owner: a deployment, a Terraform resource or an Ansible task.
    pub owner: String,
    /// The fields that the owner manages. Empty for the full object.
    pub managed: Vec<String>,
    /// Who adopts.
    pub actor: String,
    /// The approval of the adoption.
    pub approval: String,
}

impl Adoption {
    fn check(&self) -> Result<(), Problem> {
        for (name, value) in [
            ("owner", &self.owner),
            ("actor", &self.actor),
            ("approval", &self.approval),
        ] {
            if value.trim().is_empty() {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.adopt.invalid",
                    format!("an adoption needs its {name}"),
                ));
            }
        }
        Ok(())
    }
}

fn new_request_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = bigip_call::clock::since_epoch().as_nanos();
    format!(
        "req-{nanos:x}-{}-{}",
        bigip_call::clock::process(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// The typed edit handle of a pool.
#[derive(Debug)]
pub struct PoolEdit {
    key: ObjectRef,
    edits: Vec<Edit>,
}

/// The typed edit handle of one member of a pool.
#[derive(Debug)]
pub struct MemberEdit<'a> {
    pool: &'a mut PoolEdit,
    member: String,
}

impl PoolEdit {
    /// The handle of one member, by its full name or by a short name in the
    /// partition of the pool.
    pub fn member(&mut self, name: &str) -> MemberEdit<'_> {
        let member = member_name(&self.key, name);
        MemberEdit { pool: self, member }
    }
}

impl MemberEdit<'_> {
    /// Sets the ratio.
    pub fn set_ratio(&mut self, ratio: i64) -> &mut Self {
        let path = FieldPath::new(["members", self.member.as_str(), "ratio"]);
        self.pool.edits.push(Edit::Set {
            key: self.pool.key.clone(),
            path,
            value: Value::Integer(ratio),
        });
        self
    }
}

/// The edit that makes one semantic operation on an object of `owner`.
/// The field of the owner that holds the collection of a part.
fn parts_field(owner: &ObjectRef, part: &ObjectRef) -> Result<String, Problem> {
    bigip_adaptor::schema()
        .get(&owner.kind)
        .and_then(|known| {
            known.fields.iter().find(|field| {
                matches!(&field.form, bigip_object::Form::Parts(kind) if *kind == part.kind)
            })
        })
        .map(|field| field.name.to_string())
        .ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.revert.part",
                format!("{} holds no {}", owner.kind.path(), part.kind.path()),
            )
        })
}

fn edit_of(owner: &ObjectRef, op: &bigip_planner::Operation) -> Result<Edit, Problem> {
    // The make or delete of a part names the part; a field of a part is a
    // path in the owner, through the field of its collection.
    let whole = op.field.is_none() && matches!(op.change, Change::Create(_) | Change::Delete);
    let key = if whole {
        op.target.clone()
    } else {
        owner.clone()
    };
    let mut path = Vec::new();
    if op.target != *owner && !whole {
        path.push(parts_field(owner, &op.target)?.into());
        path.push(op.target.name.clone().unwrap_or_default());
    }
    if let Some(field) = &op.field {
        path.push(field.clone());
    }
    let path = FieldPath(path);
    Ok(match &op.change {
        Change::Set(value) => Edit::Set {
            key,
            path,
            value: value.clone(),
        },
        Change::Clear => Edit::Clear { key, path },
        Change::Null => Edit::Converge {
            key,
            desired: [(op.field.clone().unwrap_or_default(), Desired::Null)].into(),
            managed: [op.field.clone().unwrap_or_default()].into(),
        },
        Change::Create(fields) => Edit::Add {
            key,
            fields: fields.clone(),
        },
        Change::Delete => Edit::Delete { key },
        Change::Secret(token) => Edit::Secret {
            key,
            path,
            token: token.clone(),
            recorded: None,
        },
        Change::Irreversible => {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.revert.irreversible",
                format!(
                    "{} {} has no earlier value that a revert can write, such as a secret that no record names",
                    op.target,
                    op.field.as_deref().unwrap_or_default()
                ),
            ));
        }
    })
}

/// The full name of a member: a short name resolves in the partition of the
/// pool.
#[must_use]
pub fn member_name(pool: &ObjectRef, name: &str) -> String {
    if name.starts_with('/') {
        return name.into();
    }
    let partition = pool
        .name
        .as_deref()
        .and_then(|p| p.split('/').nth(1))
        .unwrap_or("Common");
    format!("/{partition}/{name}")
}

/// A draft bound to one device. One owner; an edit does no I/O.
#[derive(Debug)]
pub struct Transaction {
    device: Device,
    request_id: String,
    edits: Vec<Edit>,
    baseline: Option<View>,
    /// The units of a stored preview, which `qualify` checks again.
    approved: Option<Vec<Unit>>,
    run: Option<Run>,
    /// What the transaction does with a step that has no inverse.
    irreversible: Irreversible,
    /// True when the program accepts an ordered plan.
    ordered: bool,
    /// How long a prepared run waits for the program before it aborts.
    hold_limit: std::time::Duration,
    /// The owner that the transaction changes objects for.
    owner: Option<String>,
    /// When the run audits a commit.
    audit: AuditPolicy,
    /// The objects that another owner claims, as the last load read them.
    claimed: Vec<Problem>,
}

/// The hold limit of a prepared transaction when the program sets none.
pub const HOLD_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);

/// What a transaction does with a step that has no inverse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Irreversible {
    /// Refuse it until the program accepts it.
    #[default]
    Refuse,
    /// Send it.
    Accept,
    /// Refuse it always. Accepting it later does not change this.
    Forbid,
}

impl Irreversible {
    fn accept(&mut self) {
        if *self == Self::Refuse {
            *self = Self::Accept;
        }
    }
}

impl Transaction {
    /// Changes objects for an owner. An object that another owner claims is
    /// a blocker of the preview, with the code `bigip.ownership.other`. A
    /// transaction without an owner can change only objects without a claim.
    pub fn set_owner(&mut self, owner: &str) {
        self.owner = Some(owner.to_owned());
    }

    /// Sets when the run audits a commit: `OnRecovery`, the default, or
    /// `Always`, which also audits a commit with no failure. The outcome
    /// gives the audit, with the three images of each field.
    pub fn set_audit(&mut self, policy: AuditPolicy) {
        self.audit = policy;
    }

    /// The owner, if the program set one.
    #[must_use]
    pub fn owner(&self) -> Option<&str> {
        self.owner.as_deref()
    }

    /// Reads the claim of each object that the edits change, and keeps a
    /// blocker for each one of another owner.
    fn read_claims(&mut self) -> Result<(), Error> {
        let store = &self.device.adaptor.0.store;
        let mut objects: Vec<&ObjectRef> = self
            .edits
            .iter()
            .map(|e| bigip_execution::owned_object(e.key()))
            .collect();
        objects.sort();
        objects.dedup();
        let mut claimed = Vec::new();
        for key in objects {
            if let Some(claim) =
                store.get_claim(&bigip_execution::claim_id(&self.device.authority, key))?
                && Some(claim.owner.as_str()) != self.owner.as_deref()
            {
                claimed.push(bigip_execution::claimed_by_other(
                    key,
                    &claim,
                    self.owner.as_deref(),
                ));
            }
        }
        self.claimed = claimed;
        Ok(())
    }

    /// The request ID. Store it before the submit.
    #[must_use]
    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    /// The run, from admission.
    #[must_use]
    pub fn run(&self) -> Option<&Run> {
        self.run.as_ref()
    }

    /// The device of the transaction.
    #[must_use]
    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Edits a pool through its typed handle.
    pub fn edit(&mut self, pool: &ObjectRef, change: impl FnOnce(&mut PoolEdit)) {
        let mut handle = PoolEdit {
            key: pool.clone(),
            edits: vec![],
        };
        change(&mut handle);
        self.edits.extend(handle.edits);
    }

    /// The generic edit, for a kind that was not known when the program was
    /// compiled.
    pub fn set(&mut self, key: &ObjectRef, path: &[&str], value: Value) {
        self.edits.push(Edit::Set {
            key: key.clone(),
            path: FieldPath::new(path.iter().copied()),
            value,
        });
    }

    /// Adds any edit of the planner, such as a clear or a converge.
    pub fn push(&mut self, edit: Edit) {
        self.edits.push(edit);
    }

    /// Returns a field to its default. This is not an empty value.
    pub fn clear(&mut self, key: &ObjectRef, path: &[&str]) {
        self.push(Edit::Clear {
            key: key.clone(),
            path: FieldPath::new(path.iter().copied()),
        });
    }

    /// Sets a field to a value that is known only after apply. `qualify`
    /// refuses the transaction until the value is set.
    pub fn pending(&mut self, key: &ObjectRef, path: &[&str], source: &str) {
        self.push(Edit::Pending {
            key: key.clone(),
            path: FieldPath::new(path.iter().copied()),
            source: source.into(),
        });
    }

    /// Makes an object with these fields.
    pub fn add(&mut self, key: &ObjectRef, fields: impl IntoIterator<Item = (String, Value)>) {
        self.push(Edit::Add {
            key: key.clone(),
            fields: fields.into_iter().map(|(n, v)| (n.into(), v)).collect(),
        });
    }

    /// Writes a secret field from a token, such as the `password` of a
    /// monitor. The value exists only in the driver, which gets it from the
    /// resolver of the adaptor just before the send. The plan writes it again
    /// unless the journal records this token and the object did not change
    /// after.
    pub fn secret(&mut self, key: &ObjectRef, path: &[&str], token: SecretToken) {
        self.push(Edit::Secret {
            key: key.clone(),
            path: FieldPath::new(path.iter().copied()),
            token,
            recorded: None,
        });
    }

    /// Deletes an object.
    pub fn delete(&mut self, key: &ObjectRef) {
        self.push(Edit::Delete { key: key.clone() });
    }

    /// Sets how the change of an owner that traffic uses, a WAF policy or
    /// an access profile, goes into effect, in place of the setting of the
    /// catalogue. With [`Activation::InPlace`] the store and the apply run
    /// before the switch: the preview lists the owner in `in_place`, and a
    /// stop after the store cannot remove the change. No I/O.
    pub fn activation(&mut self, key: &ObjectRef, mode: crate::Activation) {
        self.edits
            .retain(|edit| !matches!(edit, Edit::Activation { key: k, .. } if k == key));
        self.push(Edit::Activation {
            key: key.clone(),
            mode,
        });
    }

    /// Makes the edits that give each managed field its desired value, as a
    /// host states the whole object.
    pub fn converge(
        &mut self,
        key: &ObjectRef,
        desired: impl IntoIterator<Item = (String, Desired)>,
        managed: impl IntoIterator<Item = String>,
    ) {
        self.push(Edit::Converge {
            key: key.clone(),
            desired: desired.into_iter().map(|(n, d)| (n.into(), d)).collect(),
            managed: managed.into_iter().map(Into::into).collect(),
        });
    }

    /// The edits, as the program made them.
    pub fn edits(&self) -> impl Iterator<Item = &Edit> {
        self.edits.iter()
    }

    /// Reads the baseline of each object that the edits name.
    ///
    /// # Errors
    /// The problem of the source.
    pub fn load(&mut self, call: &Call) -> Result<(), Error> {
        let mut keys: Vec<ObjectRef> = self.edits.iter().map(|e| e.key().clone()).collect();
        keys.sort();
        keys.dedup();
        self.baseline = Some(self.device.load(call, &keys)?);
        // The evidence of each secret: the token that the journal says this
        // library last wrote to the field, if the object did not change after
        // that write. The device never gives the value, and the `$M$` text
        // differs after each write, so the digest of the whole readback is
        // the proof.
        let store = &self.device.adaptor.0.store;
        let baseline = self.baseline.as_ref();
        for edit in &mut self.edits {
            if let Edit::Secret {
                key,
                path,
                recorded,
                ..
            } = edit
                && let [field] = path.0.as_slice()
            {
                let now = baseline
                    .and_then(|view| view.observation(key))
                    .map(bigip_adaptor::port::baseline_digest);
                *recorded = bigip_execution::recorded_secret(
                    store.as_ref(),
                    &self.device.authority,
                    key,
                    field,
                    now.as_deref(),
                )?
                .map(|record| record.token);
            }
        }
        self.read_claims()
    }

    /// Every reason why the end result of the edits is not valid. Pure.
    #[must_use]
    pub fn check(&self) -> Vec<Problem> {
        self.preview().blockers
    }

    /// The pure preview: plans and encodes, with no I/O. An input that is not
    /// read yet is a requirement.
    #[must_use]
    pub fn preview(&self) -> Preview {
        let empty = || bigip_adaptor::observed(&self.device.authority, vec![]);
        match self.device.adaptor.appliance(&self.device.authority) {
            Ok(appliance) => match self.baseline.clone().map_or_else(empty, Ok) {
                Ok(baseline) => {
                    let mut preview = appliance.preview(&baseline, &self.edits);
                    preview.blockers.extend(self.claimed.iter().cloned());
                    preview
                }
                Err(problem) => {
                    let mut preview = Preview::default();
                    preview.blockers.push(problem);
                    preview
                }
            },
            Err(error) => {
                let mut preview = Preview::default();
                preview.blockers.push(error.problem().clone());
                preview
            }
        }
    }

    /// Reads the footprint again, and checks the capability, the baseline and
    /// the route. No effect.
    ///
    /// # Errors
    /// `stale` with the code `bigip.preview.changed` when a baseline changed;
    /// `unsupported` without a capability record.
    pub fn qualify(&mut self, call: &Call) -> Result<Preview, Error> {
        let appliance = self.device.adaptor.appliance(&self.device.authority)?;
        // Ownership is read again at each qualify, so a claim that another
        // owner made after the preview stops the write.
        self.read_claims()?;
        if let Some(problem) = self.claimed.first() {
            return Err(problem.clone().into());
        }
        let Some(approved) = &self.approved else {
            if self.baseline.is_none() {
                self.load(call)?;
            }
            let preview = self.preview();
            return Ok(appliance.qualify(call, &preview, &self.edits)?);
        };
        let stored = Preview::from_units(approved.clone());
        // A stored preview always qualifies against a fresh read. After a
        // change, `preview()` gives the new preview from that read.
        self.load(call)?;
        match appliance.qualify(call, &stored, &self.edits) {
            Ok(fresh) => Ok(fresh),
            Err(problem) => {
                if problem.class == Class::Stale {
                    self.approved = None;
                }
                Err(problem.into())
            }
        }
    }

    /// The stored form of the preview, with the edits that make it again and
    /// its digest. It holds no secret value and no endpoint. Another process
    /// loads it with [`Device::restore`].
    #[must_use]
    pub fn stored(&self) -> Json {
        let preview = match &self.approved {
            Some(units) => Preview::from_units(units.clone()),
            None => self.preview(),
        }
        .to_json();
        json!({
            "version": STORED_VERSION,
            "authority": self.device.authority,
            "request_id": self.request_id,
            "owner": self.owner,
            "audit": self.audit.as_str(),
            "edits": self.edits.iter().map(bigip_execution::edit_json).collect::<Vec<_>>(),
            "digest": preview_digest(&preview),
            "preview": preview,
        })
    }

    /// Qualifies the preview, admits it with the request ID, and returns the
    /// run without a wait. A second submit with the same ID and preview gives
    /// the same run.
    ///
    /// # Errors
    /// As [`Self::qualify`], or `conflict` for a reused request ID.
    pub fn submit(&mut self, call: &Call) -> Result<Run, Error> {
        if let Some(run) = &self.run {
            return Ok(run.clone());
        }
        let preview = self.qualify(call)?;
        preview.admit_ordered(self.ordered)?;
        preview.admit_irreversible(
            self.irreversible == Irreversible::Accept,
            &self.call_for(call),
        )?;
        let id = self
            .device
            .adaptor
            .with_executor(&self.device.authority, |e| {
                Ok(e.audit(self.audit)
                    .admit(&self.request_id, &preview, &self.edits)?)
            })?;
        let run = Run {
            adaptor: self.device.adaptor.clone(),
            id,
            authority: self.device.authority.clone(),
        };
        self.run = Some(run.clone());
        Ok(run)
    }

    /// Accepts the steps of the plan that have no inverse, such as a delete
    /// whose fields a create cannot give back. The preview lists each one in
    /// `irreversible`, with its reason. Without this, `submit` and `commit`
    /// refuse such a plan; a call that forbids such steps refuses it anyway.
    pub fn accept_irreversible(&mut self) {
        self.irreversible.accept();
    }

    /// Refuses every step of the plan that has no inverse, also after
    /// `accept_irreversible`.
    pub fn forbid_irreversible(&mut self) {
        self.irreversible = Irreversible::Forbid;
    }

    /// Accepts an ordered plan: a change that no single driver of the
    /// profile carries runs as ordered groups, each in its own native
    /// transaction with its readback, not as one switch. The preview lists
    /// the groups in `groups`. Without this, `submit`, `commit` and
    /// `prepare` refuse such a plan with `bigip.plan.ordered`.
    pub fn accept_ordered(&mut self) {
        self.ordered = true;
    }

    fn call_for(&self, call: &Call) -> Call {
        if self.irreversible == Irreversible::Forbid {
            call.clone().forbid_irreversible()
        } else {
            call.clone()
        }
    }

    /// Submits, then waits for the outcome of the run.
    ///
    /// # Errors
    /// The error of the outcome: `InDoubt` with the run, `Conflict` for a lost
    /// race, `Stale`, `Refused`, or the problem of the submit.
    pub fn commit(&mut self, call: &Call) -> Result<CommitOutcome, Error> {
        self.submit(call)?.outcome(call)
    }

    /// Sets how long a prepared transaction waits for the program before
    /// it aborts. The default is [`HOLD_LIMIT`].
    pub fn set_hold_limit(&mut self, limit: std::time::Duration) {
        self.hold_limit = limit;
    }

    /// Locks the keys of the change, runs each step before the switch, such
    /// as a store and an apply, and stops before the switch. The handle
    /// renews the locks until the program commits or stops it, or until the
    /// hold limit, when the run aborts.
    ///
    /// # Errors
    /// `unsupported` for a change without a switch, the problem of a lock or
    /// a step before the switch, or the errors of `submit`.
    pub fn prepare(&mut self, call: &Call) -> Result<Prepared, Error> {
        if self.run.is_some() {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.prepare.submitted",
                "the transaction was submitted already",
            )
            .into());
        }
        let preview = self.qualify(call)?;
        preview.admit_ordered(self.ordered)?;
        preview.admit_irreversible(
            self.irreversible == Irreversible::Accept,
            &self.call_for(call),
        )?;
        let limit = self.hold_limit;
        let (id, record) = self
            .device
            .adaptor
            .with_executor(&self.device.authority, |e| {
                let id =
                    e.audit(self.audit)
                        .prepare(&self.request_id, &preview, &self.edits, limit)?;
                let record = e.drive(call, &id)?;
                Ok((id, record))
            })?;
        let run = Run {
            adaptor: self.device.adaptor.clone(),
            id,
            authority: self.device.authority.clone(),
        };
        self.run = Some(run.clone());
        if record.state != RunState::Prepared {
            outcome_of(&self.device.adaptor, &self.device.authority, &record)?;
            return Err(Problem::new(
                Class::Internal,
                "bigip.prepare.state",
                format!("the run is {:?}, not prepared", record.state),
            )
            .into());
        }
        Ok(Prepared::new(run, preview))
    }
}

/// A transaction that ran each step before its switch and holds its locks.
/// A thread renews the locks until `commit`, `stop`, the drop of the handle
/// or the hold limit. After a drop, the locks expire, and the hold limit
/// aborts the run at the next recovery.
#[derive(Debug)]
pub struct Prepared {
    run: Run,
    preview: Preview,
    keeper: Option<Keeper>,
}

#[derive(Debug)]
struct Keeper {
    stop: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    thread: std::thread::JoinHandle<()>,
}

impl Prepared {
    fn new(run: Run, preview: Preview) -> Self {
        let stop = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let thread = {
            let (run, stop) = (run.clone(), Arc::clone(&stop));
            std::thread::spawn(move || {
                let every = std::time::Duration::from_secs(bigip_execution::LOCK_SECONDS / 4);
                let (flag, wake) = &*stop;
                let mut stopped = flag.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    let (guard, _) = wake
                        .wait_timeout(stopped, every)
                        .unwrap_or_else(PoisonError::into_inner);
                    stopped = guard;
                    if *stopped {
                        return;
                    }
                    let kept = run
                        .adaptor
                        .with_executor(&run.authority, |e| Ok(e.keep(&Call::new(), &run.id)?));
                    if kept.is_ok_and(|r| r.state != RunState::Prepared) {
                        return;
                    }
                }
            })
        };
        Self {
            run,
            preview,
            keeper: Some(Keeper { stop, thread }),
        }
    }

    fn stop_keeper(&mut self) {
        if let Some(keeper) = self.keeper.take() {
            let (flag, wake) = &*keeper.stop;
            *flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
            wake.notify_all();
            let _ = keeper.thread.join();
        }
    }

    /// The run.
    #[must_use]
    pub fn run(&self) -> &Run {
        &self.run
    }

    /// The qualified preview that the run prepared.
    #[must_use]
    pub fn preview(&self) -> &Preview {
        &self.preview
    }

    /// Sends the switch: one native transaction that gives up the locks,
    /// sets the fence and makes each change that traffic uses. Then waits
    /// for the outcome.
    ///
    /// # Errors
    /// As [`Transaction::commit`]. A lock that another writer took makes
    /// the switch fail as a whole.
    pub fn commit(mut self, call: &Call) -> Result<CommitOutcome, Error> {
        self.stop_keeper();
        let record = self
            .run
            .adaptor
            .with_executor(&self.run.authority, |e| Ok(e.proceed(call, &self.run.id)?))?;
        outcome_of(&self.run.adaptor, &self.run.authority, &record)
    }

    /// Aborts before the switch: removes the copies and drafts that the
    /// prepare staged, and gives up the locks. A store in place stays, as
    /// the outcome of the run records.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn stop(mut self) -> Result<RunStatus, Error> {
        self.stop_keeper();
        self.run.stop()
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        self.stop_keeper();
    }
}

/// The status of a run, from the journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunStatus {
    /// The run ID.
    pub id: String,
    /// The state, such as `committed` or `in-doubt`.
    pub state: String,
    /// The number of attempts.
    pub attempts: usize,
}

impl From<RunRecord> for RunStatus {
    fn from(record: RunRecord) -> Self {
        let state = serde_json::to_value(record.state)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        Self {
            id: record.id,
            state,
            attempts: record.attempts.len(),
        }
    }
}

/// The handle of a durable run.
#[derive(Clone, Debug)]
pub struct Run {
    adaptor: Adaptor,
    id: RunRef,
    authority: String,
}

impl Run {
    /// The run ID.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id.0
    }

    /// The status. It reads only the journal.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn status(&self) -> Result<RunStatus, Error> {
        self.adaptor
            .with_executor(&self.authority, |e| Ok(e.status(&self.id)?.into()))
    }

    /// Continues the run until it has an outcome or is in doubt.
    ///
    /// # Errors
    /// As [`Transaction::commit`].
    pub fn outcome(&self, call: &Call) -> Result<CommitOutcome, Error> {
        let record = self
            .adaptor
            .with_executor(&self.authority, |e| Ok(e.drive(call, &self.id)?))?;
        outcome_of(&self.adaptor, &self.authority, &record)
    }

    /// Asks the core to stop at the next safe point. Before an effect it
    /// stops; after a possible submission it records only.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn stop(&self) -> Result<RunStatus, Error> {
        self.adaptor
            .with_executor(&self.authority, |e| Ok(e.stop(&self.id)?.into()))
    }
}

fn outcome_of(
    adaptor: &Adaptor,
    authority: &str,
    record: &RunRecord,
) -> Result<CommitOutcome, Error> {
    let run = Run {
        adaptor: adaptor.clone(),
        id: RunRef(record.id.clone()),
        authority: authority.into(),
    };
    match record.state {
        // The write committed, and the device keeps the secret as clear
        // text.
        RunState::Committed if !record.clear.is_empty() => Err(bigip_call::secret::problem(
            "not_encrypted",
            format!(
                "run {} committed, and {} shows clear text, not encrypted text",
                record.id,
                record.clear.join(", ")
            ),
        )
        .into()),
        RunState::Committed => Ok(CommitOutcome {
            run,
            committed: true,
            attempt: record.winner.clone(),
            irreversible: Irreversible::Refuse,
            ordered: false,
            audit: record.audit.clone(),
        }),
        RunState::Satisfied => Ok(CommitOutcome {
            run,
            committed: false,
            attempt: None,
            irreversible: Irreversible::Refuse,
            ordered: false,
            audit: record.audit.clone(),
        }),
        RunState::Prepared => Err(Problem::new(
            Class::Conflict,
            "bigip.run.prepared",
            format!(
                "run {} waits before its switch: commit or stop its prepared handle",
                record.id
            ),
        )
        .into()),
        RunState::InDoubt | RunState::Admitted => {
            let attempt = record
                .attempts
                .last()
                .map_or_else(String::new, |a| a.id.clone());
            let last = problem_of(record).unwrap_or_else(|| {
                Problem::new(Class::Unavailable, "bigip.run.in-doubt", "in doubt")
            });
            Err(Error::in_doubt(RunRef(record.id.clone()), attempt, last))
        }
        RunState::LostRace => Err(Error::Conflict(Box::new(Conflict {
            problem: Problem::new(
                Class::Conflict,
                "bigip.fence.lost-race",
                "an attempt of a different run committed the fence",
            ),
            winner: record.winner.clone(),
        }))),
        _ => Err(problem_of(record).map_or_else(
            || Problem::new(Class::Internal, "bigip.run.state", "no outcome").into(),
            Error::from,
        )),
    }
}

/// The outcome of a commit: `Committed` or `Satisfied`.
#[derive(Clone, Debug)]
pub struct CommitOutcome {
    run: Run,
    committed: bool,
    attempt: Option<String>,
    irreversible: Irreversible,
    ordered: bool,
    audit: Option<Json>,
}

impl CommitOutcome {
    /// The audit of the commit: the unit, the attempt, the verdict, the
    /// read and the three images of each field. A recovery always gives
    /// one; a commit with no failure gives one when the transaction audits
    /// always.
    #[must_use]
    pub fn audit(&self) -> Option<&Json> {
        self.audit.as_ref()
    }

    /// Accepts the steps of the revert that have no inverse, such as the
    /// delete of an object that this run made and that a create could not
    /// give back. Without this, `revert` refuses such a revert.
    pub fn accept_irreversible(&mut self) {
        self.irreversible.accept();
    }

    /// Refuses every step of the revert that has no inverse, also after
    /// `accept_irreversible`.
    pub fn forbid_irreversible(&mut self) {
        self.irreversible = Irreversible::Forbid;
    }

    /// Accepts a revert that runs as ordered groups, as
    /// [`Transaction::accept_ordered`] says.
    pub fn accept_ordered(&mut self) {
        self.ordered = true;
    }

    /// True when an attempt of this run committed. False for `Satisfied`: the
    /// state is there, but this run did not make it, and owns nothing.
    #[must_use]
    pub fn is_committed(&self) -> bool {
        self.committed
    }

    /// The attempt that committed.
    #[must_use]
    pub fn attempt(&self) -> Option<&str> {
        self.attempt.as_deref()
    }

    /// The run.
    #[must_use]
    pub fn run(&self) -> &Run {
        &self.run
    }

    /// A new transaction that restores the values before the run, with its own
    /// request ID. A `Satisfied` run owns nothing, so it has no revert.
    ///
    /// # Errors
    /// `invalid` for a run that did not commit, or the error of the new
    /// commit.
    pub fn revert(&self, call: &Call) -> Result<CommitOutcome, Error> {
        if !self.committed {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.revert.not-owned",
                "this run did not commit, so it owns nothing to revert",
            )
            .into());
        }
        let record = self
            .run
            .adaptor
            .with_executor(&self.run.authority, |e| Ok(e.status(&self.run.id)?))?;
        // Every unit up to the last committed one, the last first. A unit
        // of an apply cycle that only applies has no operations: the plan of
        // the inverse edits makes its own apply.
        let committed = record.units.get(..=record.done).unwrap_or_default();
        if committed.is_empty() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.revert.unit",
                "the journal has no unit for the run",
            )
            .into());
        }
        let device = self.run.adaptor.device(&self.run.authority)?;
        let mut tx = device.transaction(Some(&format!("revert-{}", record.id)));
        tx.irreversible = self.irreversible;
        tx.ordered = self.ordered;
        for unit in committed.iter().rev() {
            let unit = Unit::from_json(unit)?;
            // A switch of several units: the joined units, the last first.
            let mut each: Vec<&Unit> = unit.each().collect();
            each.reverse();
            for one in each {
                for op in one.inverse() {
                    tx.push(edit_of(&one.key, &op)?);
                }
            }
        }
        tx.commit(call)
    }
}

/// One stage of an estate release.
#[derive(Clone, Debug)]
pub struct Stage {
    /// The name.
    pub name: String,
    /// The authorities of the stage, in order.
    pub devices: Vec<String>,
}

/// A rule of the estate, checked on the preview of each device.
pub type Rule = Arc<dyn Fn(&str, &Preview) -> Result<(), String> + Send + Sync>;

/// Many devices with one transaction surface.
#[derive(Clone)]
pub struct Estate {
    adaptor: Adaptor,
    rules: Vec<(String, Rule)>,
    paths: Vec<ServingPath>,
}

impl std::fmt::Debug for Estate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Estate")
            .field(
                "rules",
                &self.rules.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl Estate {
    /// An estate over an adaptor, with its rules.
    #[must_use]
    pub fn new(adaptor: Adaptor, rules: Vec<(String, Rule)>) -> Self {
        Self {
            adaptor,
            rules,
            paths: vec![],
        }
    }

    /// The serving paths of the estate definition. Each one makes the
    /// switch of its wide IP the traffic commit point of every transaction
    /// of the estate.
    #[must_use]
    pub fn serving(mut self, paths: Vec<ServingPath>) -> Self {
        self.paths = paths;
        self
    }

    /// The serving paths of the estate.
    #[must_use]
    pub fn paths(&self) -> &[ServingPath] {
        &self.paths
    }

    /// The adaptor of the estate.
    #[must_use]
    pub fn adaptor(&self) -> &Adaptor {
        &self.adaptor
    }

    /// The transaction of one stage of a release.
    #[must_use]
    pub fn transaction(&self, release: &str, stage: &Stage) -> EstateTransaction {
        EstateTransaction {
            estate: self.clone(),
            release: release.into(),
            stage: stage.clone(),
            transactions: vec![],
            policy: ReleasePolicy::default(),
        }
    }
}

/// One transaction across the devices of a stage.
#[derive(Debug)]
pub struct EstateTransaction {
    policy: ReleasePolicy,
    estate: Estate,
    release: String,
    stage: Stage,
    transactions: Vec<Transaction>,
}

impl EstateTransaction {
    /// Applies the same edits to each device of the stage.
    ///
    /// # Errors
    /// `not-found` for a device that the adaptor does not have.
    pub fn edit_each(&mut self, mut edit: impl FnMut(&str, &mut Transaction)) -> Result<(), Error> {
        let mut transactions = Vec::new();
        for authority in &self.stage.devices {
            let device = self.estate.adaptor.device(authority)?;
            let mut tx = device.transaction(Some(&format!(
                "{}/{}/{authority}",
                self.release, self.stage.name
            )));
            edit(authority, &mut tx);
            transactions.push(tx);
        }
        self.transactions = transactions;
        Ok(())
    }

    /// Loads each baseline, previews each device and checks the rules of the
    /// estate on each adaptor preview.
    ///
    /// # Errors
    /// `invalid` with each violation, or the problem of a load.
    pub fn preview(&mut self, call: &Call) -> Result<Vec<(String, Preview)>, Error> {
        let mut out = Vec::new();
        let mut violations = Vec::new();
        for tx in &mut self.transactions {
            tx.load(call)?;
            let preview = tx.preview();
            for (name, rule) in &self.estate.rules {
                if let Err(reason) = rule(&tx.device.authority, &preview) {
                    violations.push(format!("{name} on {}: {reason}", tx.device.authority));
                }
            }
            out.push((tx.device.authority.clone(), preview));
        }
        if !violations.is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                violations.join("; "),
            )
            .into());
        }
        Ok(out)
    }
}

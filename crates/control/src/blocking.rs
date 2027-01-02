// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The sync form, with the same names as the async form at the root.
//!
//! ```
//! use bigip_control::blocking::{Adaptor, Providers};
//! use bigip_control::driver::rest::RestDriver;
//! use bigip_control::transport::Connection;
//! use bigip_control::{Call, pool};
//! # let device = bigip_transport_fixture::Device::with_pool("/P/checkout", &[("/P/web1:8443", 2)]);
//! let connection = Connection::fixture(device.clone());
//! let adaptor = Adaptor::open([("east-a", RestDriver::new(connection))], Providers::in_memory())?;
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

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use bigip_adaptor::access::Access;
use bigip_adaptor::files::{
    EncryptedUcsReceipt, Fetched, Permit, Transfer,
    artefact::{self, Artefact, ArtefactRef},
};
use bigip_adaptor::port::{Guarantee, Unit};
use bigip_adaptor::{
    Appliance, Bound, Cached, Changes, DeviceIdentity, ObservationSource, Preview, Read, Source,
    View,
};
use bigip_call::credential::{CredentialProvider, Owner};
use bigip_call::secret::SecretToken;
use bigip_call::{Call, Class, Conflict, Error, Problem, RunRef};
use bigip_driver_rest::logout;
use bigip_execution::allocation::{AllocationProvider, Binding};
use bigip_execution::{
    AuditPolicy, Claim, Executor, FileStore, Gate, LastWriter, MemoryStore, PARALLEL, RunRecord,
    RunState, Store, problem_of,
};
use bigip_object::{FieldState, ObjectRef, Observation, Value};
use bigip_planner::{Change, Desired, Edit, FieldPath};
use bigip_secrets::SecretResolver;
use bigip_transport::HttpExchange;
use serde_json::{Value as Json, json};

use crate::transport::Connection;

mod allocation;
mod config_sync;
mod drivers;
mod estate;
mod release;
mod traffic;

pub use allocation::Allocations;
pub use bigip_adaptor::cache::{CacheOptions, CacheStatus};
pub use drivers::{Driver, DriverRoute, ListDriver, ListRule};
pub use release::{TrafficControl, TrafficScopes};

pub use bigip_execution::estate::{Closure, EstateState, Phase, ReleasePolicy, SyncParticipant};
pub use bigip_execution::{InQuestion, RunClosure, RunReview};
pub use estate::{EstatePreview, EstateStatus, PreparedEstate};
pub use traffic::{Cohort, EstateGuarantee, ServingPath, TrafficPlan};

/// The version of the stored form of a preview.
const STORED_VERSION: u64 = 1;

/// Seconds since 1970.
fn now_seconds() -> u64 {
    bigip_call::clock::since_epoch().as_secs()
}

fn preview_digest(preview: &Json) -> String {
    bigip_adaptor::stored_digest(preview)
}

/// The providers of an adaptor: the journal, the resolver of secrets, the
/// credentials provider and the allocators.
#[derive(Clone)]
pub struct Providers {
    store: Arc<dyn Store>,
    secrets: Option<Arc<dyn SecretResolver>>,
    credentials: Option<Arc<dyn CredentialProvider>>,
    allocators: BTreeMap<String, Arc<dyn AllocationProvider>>,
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
            credentials: None,
            allocators: BTreeMap::new(),
        })
    }

    /// Binds the journal to an existing authority namespace shared by the
    /// independently configured adaptors that manage the same appliances.
    ///
    /// The namespace and journal must have the same filesystem identity for
    /// every participating process. This only governs adaptors configured
    /// with that namespace.
    ///
    /// # Errors
    /// The filesystem is inaccessible or the namespace is bound to another
    /// journal.
    #[cfg(unix)]
    pub fn scoped_journal(
        directory: impl Into<PathBuf>,
        namespace: impl Into<PathBuf>,
    ) -> Result<Self, Error> {
        Ok(Self::store(Arc::new(FileStore::open_scoped(
            &directory.into(),
            &namespace.into(),
        )?)))
    }

    /// A journal in memory, for previews, tests and examples.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            store: Arc::new(MemoryStore::default()),
            secrets: None,
            credentials: None,
            allocators: BTreeMap::new(),
        }
    }

    /// A store that the host gives.
    #[must_use]
    pub fn store(store: Arc<dyn Store>) -> Self {
        Self {
            store,
            secrets: None,
            credentials: None,
            allocators: BTreeMap::new(),
        }
    }

    /// The providers with the resolver that the drivers call for each secret
    /// token, just before the send.
    #[must_use]
    pub fn secrets(mut self, resolver: Arc<dyn SecretResolver>) -> Self {
        self.secrets = Some(resolver);
        self
    }

    /// Supplies credentials to a connection for a standalone driver operation.
    pub fn configure_connection(&self, connection: &Connection) {
        connection.fill(self.credentials.as_ref());
    }

    /// The providers with the function that gives the password of an
    /// account at each login. When the adaptor opens, it puts the function
    /// in each connection that has no provider of its own. Two open adaptors
    /// with one connection must have the same provider: clone these
    /// providers, or give each adaptor its own connection. No connection or
    /// driver keeps a password.
    #[must_use]
    pub fn credentials(mut self, provider: Arc<dyn CredentialProvider>) -> Self {
        self.credentials = Some(provider);
        self
    }

    /// The providers with an allocator, such as an IPAM. Its name selects it in
    /// [`Adaptor::allocations`]. A second one with the same name replaces it.
    #[must_use]
    pub fn allocator(mut self, provider: Arc<dyn AllocationProvider>) -> Self {
        self.allocators.insert(provider.identity().name, provider);
        self
    }
}

struct Registered {
    appliance: Arc<Appliance>,
    place: Place,
    /// The writes in parallel of this process on the appliance.
    gate: Arc<Gate>,
    connections: Vec<Connection>,
    rest: Option<Arc<dyn HttpExchange>>,
    /// The caches in the driver of the device.
    caches: Vec<Cached>,
    /// The runs in doubt that the caches know. `None` before the first read of
    /// the journal.
    doubts: Arc<Mutex<Option<BTreeSet<String>>>>,
}

struct Shared {
    devices: RwLock<BTreeMap<String, Registered>>,
    store: Arc<dyn Store>,
    allocators: BTreeMap<String, Arc<dyn AllocationProvider>>,
    /// The use of the credentials of its connections, until the close.
    owner: Mutex<Option<Arc<Owner>>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        let devices = std::mem::take(&mut self.devices);
        logout::together(|| drop(devices));
    }
}

/// The one front door. It holds the devices, the providers and the journal.
/// See [`Adaptor::close`] for the end of its logins.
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
    /// Opens an adaptor with one driver per authority. Use a [`ListDriver`]
    /// for an authority that needs several drivers. The adaptor supplies the
    /// credentials provider to each connection that has none. No I/O.
    ///
    /// ```
    /// use bigip_control::blocking::{Adaptor, Driver, ListDriver, ListRule, Providers};
    ///
    /// # fn open(rest: Driver, tmsh: Driver) -> Result<Adaptor, bigip_control::Error> {
    /// let driver = ListDriver::new([rest, tmsh], ListRule::Ordered);
    /// Adaptor::open([("east", driver)], Providers::in_memory())
    /// # }
    /// ```
    ///
    /// Existing driver arrays and vectors convert to a list with [`ListRule::Ordered`].
    ///
    /// # Errors
    /// `invalid`, code `bigip.adaptor.duplicate`, for an authority that has
    /// drivers twice, code `bigip.adaptor.drivers` for drivers that do not
    /// go together, and code `bigip.credentials.shared` for a connection that
    /// another open adaptor uses with another credentials provider.
    pub fn open<'a, D: Into<Driver>>(
        drivers: impl IntoIterator<Item = (&'a str, D)>,
        providers: Providers,
    ) -> Result<Self, Error> {
        let owner = Arc::new(Owner::default());
        let mut devices = BTreeMap::new();
        // A device can be the ConfigSync peer of another one, so a write to one
        // empties the caches of all.
        let changes = Changes::default();
        for (authority, entry) in drivers {
            let entry: Driver = entry.into();
            if devices.contains_key(authority) {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.adaptor.duplicate",
                    format!("{authority} has drivers twice"),
                )
                .into());
            }
            entry
                .claim(providers.credentials.as_ref(), &owner)
                .map_err(|problem| problem.device(authority))?;
            let reader = entry.reader(authority);
            let changes = changes.peer();
            let opened = entry.open(authority, &providers, &changes)?;
            let appliance =
                Appliance::new(authority, opened.reads, opened.writes).with_changes(changes);
            let appliance = match reader {
                Some(reader) => appliance.with_access_reader(reader),
                None => appliance,
            };
            let appliance = match entry.first_contact(authority, &providers) {
                Some(probe) => appliance.with_first_contact(probe),
                None => appliance,
            };
            let appliance = Arc::new(match entry.file_session(&providers) {
                Some(files) => appliance.with_file_session(files),
                None => appliance,
            });
            devices.insert(
                authority.to_owned(),
                Registered {
                    appliance,
                    place: Place::Any,
                    gate: Arc::new(Gate::default()),
                    connections: entry.connections(),
                    rest: entry.rest(),
                    caches: opened.caches,
                    doubts: Arc::default(),
                },
            );
        }
        Ok(Self(Arc::new(Shared {
            devices: RwLock::new(devices),
            store: providers.store,
            allocators: providers.allocators,
            owner: Mutex::new(Some(owner)),
        })))
    }

    /// Gives back the token of each iControl REST login of the adaptor, also
    /// while the program keeps a device or a connection. One that the program
    /// still uses logs in again, and its last drop gives that token back.
    /// While a write runs, the token goes back when the write ends.
    ///
    /// It waits for the devices for about 2 seconds at most, and gives no
    /// error. A token of a device that does not answer expires there. A drop
    /// of the last clone of the adaptor, its devices and its connections does
    /// the same.
    pub fn close(&self) {
        self.0
            .owner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let devices: Vec<_> = self
            .0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|r| (Arc::clone(&r.gate), r.connections.clone()))
            .collect();
        logout::together(|| {
            for (gate, connections) in devices {
                gate.when_idle(move || connections.iter().for_each(Connection::log_out));
            }
        });
    }

    /// Registers a source of the customer for the reads of an authority, with
    /// the place where the core can call it. Writes keep the drivers of the
    /// authority; an authority with only a source is read-only.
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
        let (gate, connections, rest) = devices.get(authority).map_or_else(
            || (Arc::new(Gate::default()), Vec::new(), None),
            |r| (Arc::clone(&r.gate), r.connections.clone(), r.rest.clone()),
        );
        devices.insert(
            authority.into(),
            Registered {
                appliance: Arc::new(appliance),
                place,
                gate,
                connections,
                rest,
                caches: vec![],
                doubts: Arc::default(),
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

    pub(crate) fn has_caller_sources(&self) -> bool {
        self.0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .any(|entry| entry.place == Place::Caller)
    }

    /// Each device, in the order of the names. No I/O.
    #[must_use]
    pub fn devices(&self) -> Vec<Device> {
        let devices = self
            .0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let names = devices.keys().cloned();
        names
            .map(|authority| Device {
                adaptor: self.clone(),
                authority,
            })
            .collect()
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
                format!("no drivers for {authority}"),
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

    /// Finds the durable run for a request ID previously given to a transaction.
    ///
    /// # Errors
    /// As [`Self::run`].
    pub fn run_for_request(&self, request_id: &str) -> Result<Run, Error> {
        self.run(&bigip_execution::run_id(request_id))
    }

    /// Continues each run of the journal that has no final outcome, and
    /// removes what ended runs left on the device: their locks, and their
    /// fences once no late commit can use them.
    ///
    /// While the device still works on a commit, it can hold the read of its
    /// transaction for about 60 seconds, so this call can take a minute or more. If
    /// the run is then still in doubt, a later call settles it.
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
                    format!("no drivers for {authority}"),
                )
                .into()
            })
    }

    /// The caches of a device, which then know each run in doubt of the journal,
    /// also those of an earlier process.
    fn caches(&self, authority: &str) -> Result<Vec<Cached>, Error> {
        let (caches, doubts, appliance) = {
            let devices = self.0.devices.read();
            let devices = devices.unwrap_or_else(PoisonError::into_inner);
            match devices.get(authority) {
                Some(r) if !r.caches.is_empty() => {
                    (r.caches.clone(), r.doubts.clone(), r.appliance.clone())
                }
                _ => return Ok(vec![]),
            }
        };
        let mut known = doubts.lock().unwrap_or_else(PoisonError::into_inner);
        if known.as_ref().is_none_or(|known| !known.is_empty()) {
            let now: BTreeSet<String> = bigip_execution::unsettled(&*self.0.store, authority)?
                .into_iter()
                .map(|run| format!("journal {}", run.0))
                .collect();
            let old = known.take().unwrap_or_default();
            for run in now.difference(&old) {
                appliance.changes().begin(run);
            }
            for run in old.difference(&now) {
                appliance.changes().end(run);
            }
            *known = Some(now);
        }
        Ok(caches)
    }

    fn with_executor<T>(
        &self,
        authority: &str,
        work: impl FnOnce(&Executor<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (appliance, gate) = self.appliance_and_gate(authority)?;
        work(&Executor::new(self.0.store.as_ref(), &appliance).gated(&gate))
    }

    /// The exchange of the first REST driver of an authority, if it has one.
    fn rest(&self, authority: &str) -> Result<Option<Arc<dyn HttpExchange>>, Error> {
        let devices = self
            .0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let registered = devices
            .get(authority)
            .ok_or_else(|| no_drivers(authority))?;
        Ok(registered.rest.clone())
    }

    fn appliance_and_gate(&self, authority: &str) -> Result<(Arc<Appliance>, Arc<Gate>), Error> {
        let devices = self
            .0
            .devices
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let registered = devices
            .get(authority)
            .ok_or_else(|| no_drivers(authority))?;
        Ok((
            Arc::clone(&registered.appliance),
            Arc::clone(&registered.gate),
        ))
    }
}

fn no_drivers(authority: &str) -> Problem {
    Problem::new(
        Class::NotFound,
        "bigip.adaptor.authority",
        format!("no drivers for {authority}"),
    )
}

/// Samples and the LTM log of one device, over its REST driver.
pub type Samples = bigip_adaptor::stats::rest::RestSamples<Arc<dyn HttpExchange>>;

/// A handle to one authority and its configured driver or driver list.
///
/// Get a device with [`Adaptor::device`]. This lookup does no I/O. If the
/// authority is not registered, it returns `bigip.adaptor.authority`.
/// The device keeps a clone of the adaptor. Cloning the device shares that
/// adaptor and its providers.
///
/// # Read a saved configuration
///
/// [`Self::load`] runs synchronously. The [`crate::Device`] form uses
/// `.await` and normally runs the load on a worker. For a device configured
/// with [`Place::Caller`], the async form calls the driver inline.
///
/// The archive example uses a device bound to a saved SCF. Load the listener
/// and follow links to its default pool, monitors and rules.
///
/// ```no_run
/// # use bigip_control::{Call, Error, Read, blocking::Device};
/// # fn read_archive(device: &Device, call: Call) -> Result<(), Error> {
/// let read = Read::kind("ltm/virtual")
///     .follow("default-pool.monitor")
///     .follow("rules");
/// let view = device.load(&call, read)?;
/// # let _ = view;
/// # Ok(())
/// # }
/// ```
///
/// The view keeps evidence from the load. Its lookups do no I/O. A driver
/// cache can supply evidence to `load`. Use [`Self::load_fresh`] to bypass
/// cached results. To read changes to an open archive file, open a new
/// archive-backed device.
///
/// The full example shows the pool `/Tenant/App/backend` and its saved
/// members. [Run the full archive example](../../../crates/control/docs/read-a-snapshot.html#run-the-archive-example)
/// or [follow the evidence in the observation diagram](../../../crates/control/docs/read-a-snapshot.html#observation-flow).
#[derive(Clone, Debug)]
pub struct Device {
    adaptor: Adaptor,
    authority: String,
}

impl Device {
    /// Reads a statistics facet for one kind in a loaded view of this device.
    ///
    /// # Errors
    /// The view is for another authority or the driver cannot read the kind's statistics.
    pub fn statistics(
        &self,
        call: &Call,
        view: &View,
        kind: &str,
    ) -> Result<bigip_adaptor::stats::Facet, Error> {
        Ok(self.adaptor.appliance(&self.authority)?.statistics(
            call,
            view,
            &bigip_object::Kind::new(kind),
        )?)
    }

    /// Opens a reader of iRule timing, connections, RRD history and the LTM log. It uses
    /// the first REST driver of this device and its login, and each read
    /// checks that the same member with the same build answers.
    ///
    /// # Errors
    /// `unsupported`, code `bigip.connection.carrier`, for a device without a
    /// REST driver, or a problem of the read of the identity.
    pub fn samples(&self, call: &Call) -> Result<Samples, Error> {
        let rest = self.adaptor.rest(&self.authority)?.ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.connection.carrier",
                "this device has no REST driver for samples",
            )
            .device(&self.authority)
        })?;
        let samples = Samples::connect(call, rest);
        Ok(samples.map_err(|problem| problem.device(&self.authority))?)
    }

    /// Reads a bounded persistence summary through this device's protected
    /// tmsh source. The response carries no persistence keys.
    ///
    /// # Errors
    /// Invalid scope, unavailable carrier, incomplete reply or changed device.
    pub fn persistence_count(
        &self,
        call: &Call,
        query: &bigip_adaptor::stats::persistence::PersistenceQuery,
    ) -> Result<bigip_adaptor::stats::persistence::PersistenceCount, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .persistence_count(call, query)?)
    }

    /// Reads one bounded RRD history window using this device's REST login.
    ///
    /// # Errors
    /// The device has no REST driver, the utility read failed, or identity changed.
    pub fn rrd_history(
        &self,
        call: &Call,
        query: crate::stats::rrd::Query,
    ) -> Result<crate::stats::rrd::Sample, Error> {
        let samples = self.samples(call)?;
        Ok(samples
            .rrd_history(call, query)
            .map_err(|problem| problem.device(&self.authority))?)
    }

    /// Exports original RRD bytes using a qualified snapshot provider for this authority.
    ///
    /// # Errors
    /// The origin belongs to another authority, or the snapshot could not be verified.
    pub fn rrd_archive_with(
        &self,
        call: &Call,
        expected: &crate::stats::rrd::archive::Origin,
        request: crate::stats::rrd::archive::Request,
        provider: &dyn crate::stats::rrd::archive::Provider,
    ) -> Result<crate::stats::rrd::archive::Archive, Error> {
        if expected.authority != self.authority() {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.device.identity-changed",
                "the requested RRD archive belongs to another authority",
            )
            .delivered(bigip_call::Delivery::NotSent)
            .device(self.authority())
            .into());
        }
        Ok(
            crate::stats::rrd::archive::read(call, expected, request, provider)
                .map_err(|problem| problem.device(self.authority()))?,
        )
    }

    /// Finds the catalogue file areas that this connection can read and write.
    ///
    /// # Errors
    /// The connection has no file carrier, or its roles could not be read.
    pub fn files(&self, call: &Call) -> Result<Transfer, Error> {
        Ok(self.adaptor.appliance(&self.authority)?.files(call)?)
    }

    /// Reads the descriptions of the database variables from the device, by the
    /// name of the variable in lower case. It transfers a file of about 430 KiB,
    /// so keep the result. The values and their ranges need no such read.
    ///
    /// # Errors
    /// The connection has no file carrier, or its account is not an administrator
    /// who can use the device shell.
    pub fn variable_descriptions(
        &self,
        call: &Call,
    ) -> Result<BTreeMap<String, crate::variable::Description>, Error> {
        Ok(self.files(call)?.variable_descriptions(call)?)
    }

    /// Makes an artefact and reads back its size and digest. A UCS requires
    /// explicit approval to save the running configuration of all partitions.
    /// `true` permits only this save. A [`Permit`] can also permit a UCS or an
    /// SCF without encryption from a device in FIPS mode.
    ///
    /// # Errors
    /// The request is unqualified, the utility refused it, or readback failed.
    pub fn make_artefact(
        &self,
        call: &Call,
        request: &Artefact,
        permit: impl Into<Permit>,
    ) -> Result<ArtefactRef, Error> {
        let permit = permit.into();
        let (appliance, gate) = self.adaptor.appliance_and_gate(&self.authority)?;
        let _exclusive = if request.plan()?.saves && permit.save {
            let local = gate.enter_exclusive(call)?;
            let store = self.adaptor.0.store.as_ref();
            let shared = store.execution_lock(call, &self.authority, None)?;
            bigip_execution::config_sync::check_pending(store, &self.authority)?;
            bigip_execution::estate::check_reserved(store, &self.authority, None)?;
            Some((local, shared))
        } else {
            None
        };
        Ok(appliance.make_artefact(call, request, permit)?)
    }

    /// Saves the running configuration of the named partitions, so that it
    /// survives a restart of the device. It saves each change in them, also a
    /// change of another writer, and has no inverse. No other call of a device
    /// does this by itself. No run of this adaptor changes the device during
    /// the save.
    ///
    /// The save is sent once. An error with the delivery `maybe-delivered`
    /// does not say whether the device saved. The program can call it again.
    ///
    /// # Errors
    /// No partition or `Common`, a partition that the roles of the account do
    /// not cover, a call that forbids irreversible steps, a run that is not
    /// settled, or a problem of the driver.
    pub fn save_partitions(&self, call: &Call, partitions: &[&str]) -> Result<(), Error> {
        Self::require_save_permission(call)?;
        let (appliance, gate) = self.adaptor.appliance_and_gate(&self.authority)?;
        let _local = gate.enter_exclusive(call)?;
        let store = self.adaptor.0.store.as_ref();
        let _shared = store.execution_lock(call, &self.authority, None)?;
        bigip_execution::config_sync::check_pending(store, &self.authority)?;
        bigip_execution::estate::check_reserved(store, &self.authority, None)?;
        let partitions = partitions.iter().map(|name| (*name).into()).collect();
        Ok(appliance.save_partitions(call, &partitions)?)
    }

    pub(crate) fn save_reviewed_partition(
        &self,
        call: &Call,
        partition: &str,
        members: &BTreeSet<String>,
        recheck: impl FnOnce() -> Result<bool, Error>,
    ) -> Result<(), Error> {
        Self::require_save_permission(call)?;
        let store = self.adaptor.0.store.as_ref();
        let no_lock = || {
            Problem::new(
                Class::Unsupported,
                "bigip.journal.estate",
                "the journal cannot exclude writes across the reviewed save participants",
            )
        };
        if !store.durable() || !members.contains(&self.authority) {
            return Err(no_lock().into());
        }
        let peers = members
            .iter()
            .map(|authority| self.adaptor.appliance_and_gate(authority))
            .collect::<Result<Vec<_>, _>>()?;
        let _local = peers
            .iter()
            .map(|(_, gate)| gate.enter_exclusive(call))
            .collect::<Result<Vec<_>, _>>()?;
        let _shared = members
            .iter()
            .map(|authority| {
                store
                    .execution_lock(call, authority, None)?
                    .ok_or_else(no_lock)
            })
            .collect::<Result<Vec<_>, _>>()?;
        for authority in members {
            bigip_execution::estate::check_reserved(store, authority, None)?;
            if !bigip_execution::unsettled(store, authority)?.is_empty() {
                return Err(Problem::new(
                    Class::Conflict,
                    "bigip.lock.held",
                    "a reviewed save participant has an unresolved effect",
                )
                .operation("execution.gate")
                .into());
            }
        }
        if recheck()? {
            self.adaptor
                .appliance(&self.authority)?
                .save_partitions(call, &[partition.into()].into())?;
        }
        Ok(())
    }

    fn require_save_permission(call: &Call) -> Result<(), Error> {
        if call.forbids_irreversible() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.irreversible",
                "a save of the configuration has no inverse",
            )
            .into());
        }
        Ok(())
    }

    pub(crate) fn require_native_save_partition(
        &self,
        call: &Call,
        partition: &str,
    ) -> Result<(), Error> {
        let appliance = self.adaptor.appliance(&self.authority)?;
        let unsupported = || {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.read-only",
                "the save requires a qualified native writer",
            )
        };
        let tenant = bigip_planner::as3::key(partition).ok_or_else(unsupported)?;
        if appliance.writes().is_none() {
            return Err(unsupported().into());
        }
        let object = ObjectRef::new("sys/config", &format!("/{partition}"));
        let ownership = appliance.fresh_as3_partitions(&call.fresh(), &[(tenant, object)].into());
        if let Some(problem) = ownership
            .blockers
            .into_iter()
            .chain(ownership.warnings)
            .next()
        {
            return Err(problem.into());
        }
        Ok(())
    }

    /// Fetches a device artefact up to the caller's size limit and verifies its digest.
    ///
    /// # Errors
    /// The file cannot be read within the limit, or its digest has changed.
    pub fn fetch_artefact(
        &self,
        call: &Call,
        reference: &ArtefactRef,
        limit: u64,
    ) -> Result<Fetched, Error> {
        Ok(artefact::fetch(call, &self.files(call)?, reference, limit)?)
    }

    /// Streams an encrypted UCS from the reviewed REST member into a staged writer.
    ///
    /// Callers publish the staged output only after the returned receipt verifies
    /// size, digest and member identity.
    ///
    /// # Errors
    /// As [`Transfer::download_encrypted_ucs_to`], or if no file session can be opened.
    pub fn fetch_encrypted_ucs_to(
        &self,
        call: &Call,
        expected: &bigip_call::DeviceIdentity,
        reference: &ArtefactRef,
        limit: u64,
        output: &mut dyn Write,
    ) -> Result<EncryptedUcsReceipt, Error> {
        call.check()?;
        Ok(self
            .files(call)?
            .download_encrypted_ucs_to(call, expected, reference, limit, output)?)
    }

    /// Fetches a verified snapshot and makes a read-only archive source for it.
    ///
    /// # Errors
    /// As [`Self::fetch_artefact`]. The archive driver checks the format when opened.
    pub fn artefact_archive(
        &self,
        call: &Call,
        reference: &ArtefactRef,
        limit: u64,
    ) -> Result<bigip_driver_archive::ArchiveDriver<crate::transport::Connection>, Error> {
        let bytes = self.fetch_artefact(call, reference, limit)?.bytes;
        Ok(bigip_driver_archive::ArchiveDriver::new(
            crate::transport::Connection::bytes(reference.file.name.as_str(), bytes),
        ))
    }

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
    /// The errors of [`object_key`].
    pub fn key(&self, kind: &str, path: &str) -> Result<ObjectRef, Error> {
        object_key(kind, path)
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
        let typed_intent = preview
            .get("typed_intent")
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| invalid("a typed preview has an invalid intent digest".into()))
            })
            .transpose()?;
        let creation_claims = preview
            .get("creation_claims")
            .map(|value| {
                serde_json::from_value(value.clone()).map_err(|_| {
                    invalid("a typed preview has an invalid creation claim policy".into())
                })
            })
            .transpose()?;
        let transaction = Transaction {
            device: self.clone(),
            request_id: request_id.to_owned(),
            edits,
            baseline: None,
            approved: Some(units),
            run: None,
            irreversible: Irreversible::Refuse,
            ordered: false,
            follow_copies: false,
            hold_limit: HOLD_LIMIT,
            owner: stored["owner"].as_str().map(str::to_owned),
            typed_intent,
            creation_claims,
            draft_source: stored["draft_source"].as_str().map(str::to_owned),
            claimed: vec![],
            is_repeat: false,
            partitions: bigip_adaptor::As3Partitions::default(),
            facts: bigip_adaptor::Facts::default(),
            audit: stored["audit"]
                .as_str()
                .and_then(AuditPolicy::parse)
                .unwrap_or_default(),
        };
        transaction.check_typed_intent()?;
        Ok(transaction)
    }

    /// Probes the supplied credential for the account of the management connection.
    /// # Errors
    /// No REST connection with an account, or a problem of the protected probe.
    pub fn first_contact(
        &self,
        call: &Call,
        current: &crate::secret::SecretToken,
    ) -> Result<crate::baseline::first_contact::CredentialState, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .first_contact(call, current)?)
    }

    /// Drafts a journalled replacement for an expired management password.
    /// The credential references must be versioned. No I/O.
    /// # Errors
    /// The connection or credential references cannot support first contact.
    pub fn first_contact_password(
        &self,
        current: crate::secret::SecretToken,
        replacement: crate::secret::SecretToken,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let appliance = self.adaptor.appliance(&self.authority)?;
        let mut tx = self.transaction(request_id);
        for edit in appliance.first_contact_password(current, replacement)? {
            tx.push(edit);
        }
        tx.bind_intent();
        Ok(tx)
    }

    /// Reads local baseline readiness from the device.
    ///
    /// # Errors
    /// The problem of the driver, or `unsupported` without a readiness source.
    pub fn baseline_readiness(&self, call: &Call) -> Result<crate::baseline::Readiness, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .baseline_readiness(call)?)
    }

    /// Reads whether the device and the services of one purpose are ready.
    /// A running process does not prove that the service answers requests.
    ///
    /// # Errors
    /// The problem of the driver, or `unsupported` without a tmsh source.
    pub fn service_readiness(
        &self,
        call: &Call,
        purpose: crate::baseline::services::Purpose,
    ) -> Result<crate::baseline::services::ServiceReadiness, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .service_readiness(call, purpose)?)
    }

    /// Reads this endpoint's view of a `ConfigSync` group.
    ///
    /// # Errors
    /// Invalid group name, missing evidence or a problem from the live driver.
    pub fn config_sync_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<crate::baseline::ha::GroupStatus, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .config_sync_group(call, group)?)
    }

    pub(crate) fn config_sync_objects(
        &self,
        call: &Call,
        group: ObjectRef,
        folder: ObjectRef,
    ) -> Result<View, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .config_sync_objects(call, group, folder)?)
    }

    pub(crate) fn config_sync_read(&self, call: &Call, read: &Read) -> Result<View, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .config_sync_read(call, read)?)
    }

    /// Reads the status fields of the running licence report.
    ///
    /// # Errors
    /// The problem of the driver, or `unsupported` without a licence source.
    pub fn license_status(&self, call: &Call) -> Result<crate::baseline::LicenseStatus, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .license_status(call)?)
    }

    /// Reads the device's Declarative Onboarding extension and schema range.
    ///
    /// # Errors
    /// The problem of the driver or `unsupported` without a live REST source.
    pub fn onboarding_extension(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::onboarding::Extension, Error> {
        let appliance = self.adaptor.appliance(&self.authority)?;
        Ok(appliance.onboarding()?.extension(call)?)
    }

    /// Previews the device-wide scope and possible restoration of omitted
    /// entries or properties. The preview contains no declaration values.
    ///
    /// The document is JSON, such as `as_json` of a
    /// [`Declaration`](crate::baseline::onboarding::declaration::Declaration).
    /// A property that the types of the library know must have its type.
    ///
    /// # Errors
    /// An invalid document or the problem of the driver.
    pub fn onboarding_preview(
        &self,
        call: &Call,
        desired: &Json,
    ) -> Result<crate::baseline::onboarding::Preview, Error> {
        let appliance = self.adaptor.appliance(&self.authority)?;
        Ok(appliance.onboarding()?.preview(call, desired)?)
    }

    /// Reads the objects that a DO document names, and gives the value of now
    /// and after for each native field that the document sets.
    ///
    /// The result has no secret. A property in `unmapped` of the view, such as
    /// one of a licence, has no native field that the library knows. DO also
    /// changes objects and fields that the document does not name, so use
    /// [`Self::onboarding_preview`] too.
    ///
    /// # Errors
    /// An invalid document or the problem of the driver. A kind that the device
    /// refuses to read is not an error: its fields are not clear.
    pub fn onboarding_changes(
        &self,
        call: &Call,
        desired: &Json,
    ) -> Result<crate::baseline::onboarding::DocumentChanges, Error> {
        use bigip_adaptor::document_view as documents;

        bigip_adaptor::baseline::onboarding::check_document(desired)?;
        let schema = bigip_application::document::Schema::onboarding();
        let authority = &*self.authority;
        let mut found = documents::document_view(schema, authority, desired, None)?;
        if found.needs_device() {
            let devices = self.load_fresh(call, Read::kind("cm/device"))?;
            let is_own = |one: &bigip_object::Object<'_>| {
                one.value("self-device") == Some(&Value::from("true"))
            };
            let own = devices.objects().find(is_own);
            if let Some(name) = own.and_then(bigip_object::Object::name) {
                found = documents::document_view(schema, authority, desired, Some(name))?;
            }
        }
        let device = self.load_known(call, found.read())?;
        Ok(found.compared(&device))
    }

    /// Loads some keys, without those of each kind that the device refuses to
    /// read, such as a kind of a module that it does not have.
    fn load_known(&self, call: &Call, mut read: Read) -> Result<View, Error> {
        let refusal = |error: &Error| {
            matches!(
                error.problem().class,
                Class::Invalid | Class::Unsupported | Class::Denied | Class::Refused
            )
        };
        let error = match self.load_fresh(call, read.clone()) {
            Err(error) if refusal(&error) => error,
            answer => return answer,
        };
        let mut kinds: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for key in read.names.drain(..) {
            kinds.entry(key.kind.clone()).or_default().push(key);
        }
        for keys in kinds.into_values() {
            match self.load_fresh(call, Read::keys(keys.clone())) {
                Ok(_) => read.names.extend(keys),
                Err(error) if refusal(&error) => {}
                Err(error) => return Err(error),
            }
        }
        if read.names.is_empty() {
            return Err(error);
        }
        self.load_fresh(call, read)
    }

    /// Creates a journalled device transaction for a DO deployment.
    /// The reviewed declaration supplies the schema and scope. The versioned
    /// token names the immutable document to send through the secret resolver.
    ///
    /// **DO also changes what the document does not name.** If the document
    /// names one object of a class, such as one VLAN, DO deletes the others in
    /// `/Common`. For a class that the document does not name, DO puts back the
    /// configuration that it recorded at its first deployment. `irreversible` of
    /// the preview names the VLANs, self IPs, routes, tunnels and modules that DO
    /// can change in this way. The name of an SNMP community is its secret
    /// string, so the preview only counts them. For other classes, such as
    /// trunks, it says that a delete is possible. To keep an object, name it in the document. A change
    /// of these objects after the preview makes the submission stale. For SNMP
    /// communities, only a change of these numbers does.
    ///
    /// If DO refuses the document and rolls it back, traffic can stop for some
    /// seconds.
    ///
    /// The submission refuses a database variable that the device does not
    /// have, before it sends the document. DO tries such a document again for
    /// hours, and it has no cancel. [`Self::onboarding_preview`] gives these
    /// names in `unknown_variables`. It also refuses a value that the device does
    /// not permit, and the preview gives the reason in `wrong_variables`.
    ///
    /// The run waits for the task of the device until the deadline of the
    /// call, or 10 minutes without a deadline. A run that stops before the
    /// task ends is in doubt, and a later `outcome` reads the same task.
    ///
    /// # Errors
    /// An invalid local document, also one with a known property of a wrong
    /// type, or an unversioned document reference.
    pub fn onboarding_deployment(
        &self,
        reviewed: &Json,
        document: crate::secret::SecretToken,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let edits = bigip_adaptor::baseline::onboarding::deployment_edits(reviewed, document)?;
        let mut transaction = self.transaction(request_id);
        for edit in edits {
            transaction.push(edit);
        }
        transaction.bind_intent();
        Ok(transaction)
    }

    /// Reads the result of one DO task on this device.
    ///
    /// # Errors
    /// The problem of the driver or a task the engine returned with another ID.
    pub fn onboarding_task(
        &self,
        call: &Call,
        id: &crate::baseline::onboarding::TaskId,
    ) -> Result<crate::baseline::onboarding::Task, Error> {
        let appliance = self.adaptor.appliance(&self.authority)?;
        Ok(appliance.onboarding()?.task(call, id)?)
    }

    /// The version and the build of the device. It is one small read, so it
    /// also shows whether the device answers.
    ///
    /// # Errors
    /// `unavailable` for a device that does not answer, and `unsupported` for
    /// an archive.
    pub fn identity(&self, call: &Call) -> Result<DeviceIdentity, Error> {
        Ok(self.adaptor.appliance(&self.authority)?.identity(call)?)
    }

    /// What the account of the first connection can see and change, or `None`
    /// for a device without an account, such as an archive. The device is asked
    /// one time.
    ///
    /// # Errors
    /// The device did not give the roles of the account.
    pub fn access(&self, call: &Call) -> Result<Option<Access>, Error> {
        let appliance = self.adaptor.appliance(&self.authority)?;
        Ok(appliance.session_access(call)?.cloned())
    }

    /// Loads objects into an immutable view. If the driver of the device has a
    /// cache, the view can have an answer that the cache kept, and
    /// [`View::read_at`] gives the time of the oldest one. A cache never
    /// answers a transaction, a readback or a recovery.
    ///
    /// # Errors
    /// The problem of the source.
    pub fn load(&self, call: &Call, read: impl Into<Read>) -> Result<View, Error> {
        self.load_kept(call, read, Duration::MAX)
    }

    /// As [`Self::load`], and the device answers. The caches keep the answer.
    /// An archive that is open stays as it was: open a new device for a changed
    /// file.
    ///
    /// # Errors
    /// The problem of the source.
    pub fn load_fresh(&self, call: &Call, read: impl Into<Read>) -> Result<View, Error> {
        self.load_kept(call, read, Duration::ZERO)
    }

    /// As [`Self::load`], with answers that are less than `max_age` old.
    ///
    /// # Errors
    /// The problem of the source.
    pub fn load_kept(
        &self,
        call: &Call,
        read: impl Into<Read>,
        max_age: Duration,
    ) -> Result<View, Error> {
        self.adaptor.caches(&self.authority)?;
        let appliance = self.adaptor.appliance(&self.authority)?;
        Ok(appliance.load_kept(call, read, max_age)?)
    }

    /// The key of each object of a kind, without its settings. It uses the
    /// caches as [`Self::load`] does.
    ///
    /// # Errors
    /// The problem of the source, or `invalid` for an unknown kind.
    pub fn names(&self, call: &Call, kind: &str) -> Result<Vec<ObjectRef>, Error> {
        self.names_kept(call, kind, Duration::MAX)
    }

    /// As [`Self::names`], and the device answers. The caches keep the answer.
    ///
    /// # Errors
    /// As [`Self::names`].
    pub fn names_fresh(&self, call: &Call, kind: &str) -> Result<Vec<ObjectRef>, Error> {
        self.names_kept(call, kind, Duration::ZERO)
    }

    /// As [`Self::names`], with answers that are less than `max_age` old.
    ///
    /// # Errors
    /// As [`Self::names`].
    pub fn names_kept(
        &self,
        call: &Call,
        kind: &str,
        max_age: Duration,
    ) -> Result<Vec<ObjectRef>, Error> {
        self.adaptor.caches(&self.authority)?;
        let appliance = self.adaptor.appliance(&self.authority)?;
        Ok(appliance.names_kept(call, &bigip_object::Kind::new(kind), max_age)?)
    }

    /// What each cache in the driver holds, in the order of the driver, with an
    /// inner cache before the outer one. No I/O to the device.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn caches(&self) -> Result<Vec<CacheStatus>, Error> {
        let caches = self.adaptor.caches(&self.authority)?;
        Ok(caches.iter().map(Cached::status).collect())
    }

    /// Empties each cache of the device, for example after a change in the GUI.
    ///
    /// # Errors
    /// `not-found` for an authority that the adaptor does not have.
    pub fn clear_caches(&self) -> Result<(), Error> {
        self.adaptor.appliance(&self.authority)?.changes().empty();
        Ok(())
    }

    /// Loads objects past each cache, for work that leads to a write.
    fn load_live(&self, call: &Call, read: impl Into<Read>) -> Result<View, Error> {
        Ok(self.adaptor.appliance(&self.authority)?.load(call, read)?)
    }

    /// The copy that traffic uses in the place of a WAF policy or an access
    /// profile, after a change through a copy. `None` when traffic uses the object
    /// itself, or neither.
    ///
    /// # Errors
    /// The problem of the source, or `invalid`, code `bigip.copy.superseded`, when
    /// the records of the SDK do not name the one copy that traffic uses.
    pub fn present_copy(
        &self,
        call: &Call,
        original: &ObjectRef,
    ) -> Result<Option<PresentCopy>, Error> {
        use bigip_adaptor::copy::successor;

        let group = successor::generations(original);
        let view = self.load_live(call, &[original.clone(), group])?;
        let copy = successor::present_copy(view.observations(), original)?;
        Ok(copy.and_then(|key| {
            let version = bigip_adaptor::port::baseline_digest(view.observation(&key)?);
            Some(PresentCopy { key, version })
        }))
    }

    /// Creates a device transaction for a single module's provisioning level.
    /// The preview describes device-wide effects before a caller can submit.
    ///
    /// A commit means that the device has the level and accepts configuration.
    /// It does not mean that REST answers: the web server can stay down after a
    /// module change. Before a REST request, ask [`Self::service_readiness`]
    /// for `Purpose::Rest`, with an SSH driver.
    ///
    /// # Errors
    /// `invalid` when the module is not a bare device module name.
    pub fn provisioning(
        &self,
        module: &str,
        level: crate::baseline::ProvisionLevel,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let edit = bigip_planner::baseline::provision(module, level)?;
        let mut transaction = self.transaction(request_id);
        transaction.push(edit);
        transaction.bind_intent();
        Ok(transaction)
    }

    /// Reads management DNS or NTP through its tmsh singleton.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete singleton.
    pub fn network_settings(
        &self,
        call: &Call,
        service: crate::baseline::network::Service,
    ) -> Result<crate::baseline::network::Settings, Error> {
        use crate::baseline::network::Settings;
        let key = service.key();
        let view = self.load_live(call, Read::keys([key.clone()]))?;
        view.observation(&key)
            .and_then(Settings::observed)
            .ok_or_else(|| {
                Problem::new(
                    Class::Stale,
                    "bigip.preview.incomplete-baseline",
                    "no management singleton was read",
                )
                .into()
            })
    }

    /// Drafts replacements of the supplied management DNS or NTP lists.
    ///
    /// # Errors
    /// The settings do not select a valid list to manage.
    pub fn network_baseline(
        &self,
        settings: &crate::baseline::network::Settings,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let edits = settings.edits()?;
        let mut transaction = self.transaction(request_id);
        for edit in edits {
            transaction.push(edit);
        }
        transaction.bind_intent();
        Ok(transaction)
    }

    /// Reads one VLAN, self IP or route by the identity of `object`.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete native stanza.
    pub fn network_object(
        &self,
        call: &Call,
        object: &crate::baseline::network_objects::NetworkObject,
    ) -> Result<crate::baseline::network_objects::Observed, Error> {
        use bigip_planner::baseline::{network_objects::NetworkObject, step::DeviceStep as _};
        self.step_state::<NetworkObject>(call, &object.key())
    }

    /// Drafts one VLAN, self IP or route. A satisfied object needs no command.
    /// The step changes running configuration and does not save it.
    ///
    /// # Errors
    /// A name or value outside the reviewed form.
    pub fn ensure_network_object(
        &self,
        object: &crate::baseline::network_objects::NetworkObject,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.draft_step(object, request_id)
    }

    fn step_state<S: bigip_planner::baseline::step::DeviceStep>(
        &self,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<S::State, Error> {
        use bigip_planner::baseline::step;
        let view = self.load_live(call, Read::keys([key.clone()]))?;
        view.observation(key)
            .and_then(|found| step::observed::<S>(key, found))
            .ok_or_else(|| step::incomplete(format!("no complete state of {key} was read")).into())
    }

    fn draft_step<S: bigip_planner::baseline::step::DeviceStep>(
        &self,
        step: &S,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let edit = bigip_planner::baseline::step::edit(step)?;
        let mut transaction = self.transaction(request_id);
        transaction.push(edit);
        transaction.bind_intent();
        Ok(transaction)
    }

    /// Reads one certificate, key or data group file: its checksum, and never
    /// its content.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete native stanza.
    pub fn file_object(
        &self,
        call: &Call,
        object: &crate::baseline::file_objects::FileObject,
    ) -> Result<crate::baseline::file_objects::Observed, Error> {
        use bigip_planner::baseline::file_objects::FileStep;
        self.step_state::<FileStep>(call, &object.key())
    }

    /// Drafts the install or the removal of one file.
    /// [`install`](crate::baseline::file_objects::install) makes the step of a
    /// new file, which needs a tmsh driver with a shell of the same device.
    /// To switch to the file, change the reference in a transaction of its
    /// own: the inverse of that change names the earlier file again.
    ///
    /// # Errors
    /// A name, a digest or a size outside the reviewed form.
    pub fn ensure_file_object(
        &self,
        step: &crate::baseline::file_objects::FileStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.draft_step(step, request_id)
    }

    /// Reads the licence evidence that a licence step compares. It holds
    /// digests of the registration key and of the licence file, not their text.
    ///
    /// # Errors
    /// The problem of the driver, or a carrier that does not protect replies.
    pub fn license_state(&self, call: &Call) -> Result<crate::baseline::license::Observed, Error> {
        use bigip_planner::baseline::license;
        self.step_state::<license::LicenseStep>(call, &license::key())
    }

    /// Drafts the activation of a registration key or the reload of a licence
    /// text. [`activation`](crate::baseline::license::activation) and
    /// [`reload`](crate::baseline::license::reload) make the step. A reload
    /// needs a tmsh driver with a shell of the same device.
    ///
    /// # Errors
    /// A digest or a date outside the reviewed form.
    pub fn ensure_license(
        &self,
        step: &crate::baseline::license::LicenseStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.draft_step(step, request_id)
    }

    /// Reads the trust domain of the device.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete device list.
    pub fn trust_domain(&self, call: &Call) -> Result<crate::baseline::trust::Observed, Error> {
        use bigip_planner::baseline::trust;
        self.step_state::<trust::TrustStep>(call, &trust::key())
    }

    /// Drafts the addition of one peer to the trust domain. The step changes
    /// both devices.
    ///
    /// # Errors
    /// A name, an address or a fingerprint outside the reviewed form.
    pub fn ensure_trusted_peer(
        &self,
        peer: &crate::baseline::trust::AddPeer,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let step = crate::baseline::trust::TrustStep::Add(peer.clone());
        self.draft_step(&step, request_id)
    }

    /// Drafts the removal of one peer from the trust domain. The peer must
    /// be in no device group. The preview names each device that the step
    /// affects.
    ///
    /// # Errors
    /// A name or an address outside the reviewed form.
    pub fn remove_trusted_peer(
        &self,
        peer: &crate::baseline::trust::RemovePeer,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let step = crate::baseline::trust::TrustStep::Remove(peer.clone());
        self.draft_step(&step, request_id)
    }

    /// Reads the device groups and the members of the trust domain.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete list.
    pub fn device_groups(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::device_groups::Observed, Error> {
        use bigip_planner::baseline::device_groups;
        self.step_state::<device_groups::GroupStep>(call, &device_groups::key())
    }

    /// Drafts the creation, change or removal of one device group. The step
    /// does not sync the group or save the configuration.
    ///
    /// # Errors
    /// A name or a setting outside the reviewed form.
    pub fn change_device_group(
        &self,
        step: &crate::baseline::device_groups::GroupStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.draft_step(step, request_id)
    }

    /// Reads the settings of each floating traffic group, and the devices that
    /// can take one.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete list.
    pub fn traffic_groups(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::traffic_groups::Observed, Error> {
        use bigip_planner::baseline::traffic_groups;
        self.step_state::<traffic_groups::TrafficGroupStep>(call, &traffic_groups::key())
    }

    /// Drafts the creation, change or removal of one traffic group with its HA
    /// order. The step does not sync the group or save the configuration.
    ///
    /// # Errors
    /// A name or a setting outside the reviewed form.
    pub fn change_traffic_group(
        &self,
        step: &crate::baseline::traffic_groups::TrafficGroupStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.draft_step(step, request_id)
    }

    /// Reads the failover mode and the state of each traffic group.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete report.
    pub fn failover_state(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::failover::Observed, Error> {
        use bigip_planner::baseline::failover;
        self.step_state::<failover::FailoverStep>(call, &failover::key())
    }

    /// Drafts one failover command. It can move traffic between devices, and
    /// it is never sent again after an unknown result.
    ///
    /// # Errors
    /// A name outside the reviewed form.
    pub fn change_failover(
        &self,
        step: &crate::baseline::failover::FailoverStep,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.draft_step(step, request_id)
    }

    /// Drafts a reset of the counters of one object. It has no inverse, it acts
    /// on this device only, and it is never sent again after an unknown
    /// result. iControl REST can still give the old values in a read right
    /// after the reset.
    ///
    /// # Errors
    /// A name that is not the full path of one object.
    pub fn reset_counters(
        &self,
        reset: &crate::baseline::counters::CounterReset,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.draft_step(reset, request_id)
    }

    /// Reads the staged software images and boot volume status through tmsh.
    ///
    /// # Errors
    /// The problem of the driver, or an incomplete inventory.
    pub fn software_inventory(
        &self,
        call: &Call,
    ) -> Result<crate::baseline::software::Inventory, Error> {
        use crate::baseline::software;
        let key = software::key();
        let view = self.load_live(call, Read::keys([key.clone()]))?;
        view.observation(&key)
            .and_then(software::observed)
            .ok_or_else(|| {
                Problem::new(
                    Class::Stale,
                    "bigip.preview.incomplete-baseline",
                    "no tmsh software inventory was read",
                )
                .into()
            })
    }

    /// Checks the complete evidence for a boot or rollback without sending a reboot.
    ///
    /// # Errors
    /// The carrier cannot establish the platform or the reviewed transition is stale.
    pub fn preview_software_boot(
        &self,
        call: &Call,
        request: &crate::baseline::software_boot::Switch,
    ) -> Result<crate::baseline::software_boot::Evidence, Error> {
        use crate::baseline::software_boot;
        let key = software_boot::key();
        let view = self.load_live(call, Read::keys([key.clone()]))?;
        let evidence = view
            .observation(&key)
            .and_then(software_boot::observed)
            .ok_or_else(|| {
                Problem::new(
                    Class::Stale,
                    "bigip.preview.incomplete-baseline",
                    "no complete boot-transition evidence was read",
                )
            })?;
        request.review(&evidence)?;
        Ok(evidence)
    }

    /// Drafts a checked boot or rollback using an explicit request identity.
    #[must_use]
    pub fn software_boot(
        &self,
        request: &crate::baseline::software_boot::Switch,
        request_id: &str,
    ) -> Transaction {
        let mut transaction = self.transaction(Some(request_id));
        transaction.push(request.edit());
        transaction.bind_intent();
        transaction
    }

    /// Drafts an install of a staged ISO on an inactive volume.
    ///
    /// # Errors
    /// An invalid staged image, digest or boot-volume name.
    pub fn software_install(
        &self,
        image: &str,
        sha256: &str,
        volume: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let install = crate::baseline::software::Install::new(image, sha256, volume)?;
        let mut transaction = self.transaction(request_id);
        transaction.push(install.edit());
        transaction.bind_intent();
        Ok(transaction)
    }

    /// Queries the installed iControl LX and iApps LX package inventory.
    ///
    /// # Errors
    /// The package manager cannot establish the inventory on this device.
    pub fn extension_packages(
        &self,
        call: &Call,
    ) -> Result<Vec<crate::baseline::extensions::Package>, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .extension_packages(call)?)
    }

    /// Makes a device baseline transaction to install, upgrade or remove
    /// an exact extension RPM. Installs and upgrades use the device's REST
    /// downloads directory. To submit an install or upgrade, use
    /// [`Self::extension_package_with_digest`]. Package changes need explicit
    /// effect acceptance.
    #[must_use]
    pub fn extension_package(
        &self,
        action: &crate::baseline::extensions::Action,
        request_id: Option<&str>,
    ) -> Transaction {
        let mut transaction = self.transaction(request_id);
        transaction.push(bigip_planner::baseline::extensions::edit(action));
        transaction.bind_intent();
        transaction
    }

    /// Makes an install or upgrade transaction for a staged RPM with a known SHA-256 digest.
    ///
    /// The run waits for the task of the device until the deadline of the
    /// call, or 10 minutes without a deadline. A run that stops before the
    /// task ends is in doubt, and a later `outcome` reads the same task.
    ///
    /// # Errors
    /// A removal action cannot take a staged digest.
    pub fn extension_package_with_digest(
        &self,
        action: &crate::baseline::extensions::Action,
        digest: &crate::files::Digest,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let edit = bigip_planner::baseline::extensions::edit_with_digest(action, digest.as_str())?;
        let mut transaction = self.transaction(request_id);
        transaction.push(edit);
        transaction.bind_intent();
        Ok(transaction)
    }

    /// Reads one iApps LX template or workload block without its input values.
    ///
    /// # Errors
    /// The codec could not read the block on this authority.
    pub fn iapps_lx_block(
        &self,
        call: &Call,
        id: &crate::application::iapps_lx::BlockId,
    ) -> Result<Option<crate::application::iapps_lx::Block>, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .iapps_lx_block(call, id)?)
    }

    /// Lists the visible iApps LX templates and workload blocks.
    ///
    /// # Errors
    /// The codec could not read the block catalogue.
    pub fn iapps_lx_blocks(
        &self,
        call: &Call,
    ) -> Result<Vec<crate::application::iapps_lx::Block>, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .iapps_lx_blocks(call)?)
    }

    /// Drafts creation of an unbound block from a reviewed iApps LX template.
    /// No I/O. The versioned token supplies a JSON map of input IDs to values.
    ///
    /// # Errors
    /// Invalid name, owner or input reference.
    pub fn iapps_lx_creation(
        &self,
        name: &str,
        template: &crate::application::iapps_lx::ReviewedTemplate,
        inputs: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let key = bigip_planner::iapps_lx::creation_key(name).ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                "invalid iApps LX workload name",
            )
        })?;
        if owner.trim().is_empty() || inputs.version().is_none() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "iApps LX creation needs an owner and a versioned input reference",
            )
            .into());
        }
        let review = serde_json::json!(template).to_string();
        let mut tx = self.transaction(request_id);
        tx.set_owner(owner);
        for edit in bigip_planner::iapps_lx::creation(key, template.id.as_str(), review, inputs) {
            tx.push(edit);
        }
        tx.bind_intent();
        Ok(tx)
    }

    /// Drafts replacement of the inputs of an existing iApps LX block. No I/O.
    ///
    /// # Errors
    /// An empty owner or an unversioned input reference.
    pub fn iapps_lx_input_update(
        &self,
        id: &crate::application::iapps_lx::BlockId,
        inputs: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        if owner.trim().is_empty() || inputs.version().is_none() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "iApps LX input update needs an owner and a versioned input reference",
            )
            .into());
        }
        let mut tx = self.transaction(request_id);
        tx.set_owner(owner);
        let key = ObjectRef::new(crate::application::iapps_lx::KIND, &format!("/{id}"));
        tx.push(bigip_planner::iapps_lx::input_update(key, inputs));
        tx.bind_intent();
        Ok(tx)
    }

    /// Plans deactivation or deletion of one iApps LX workload block.
    /// Apply and verify deactivation before planning the deletion.
    ///
    /// # Errors
    /// An empty workload owner.
    pub fn iapps_lx_retirement(
        &self,
        id: &crate::application::iapps_lx::BlockId,
        retirement: crate::application::iapps_lx::Retirement,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.iapps_lx_lifecycle(id, retirement.lifecycle(), owner, request_id)
    }

    /// Plans one checked transition of an existing iApps LX workload.
    ///
    /// # Errors
    /// An empty workload owner.
    pub fn iapps_lx_lifecycle(
        &self,
        id: &crate::application::iapps_lx::BlockId,
        action: crate::application::iapps_lx::Lifecycle,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        if owner.trim().is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "iApps LX lifecycle needs a workload owner",
            )
            .into());
        }
        let mut tx = self.transaction(request_id);
        tx.set_owner(owner);
        tx.push(action.edit(ObjectRef::new(
            crate::application::iapps_lx::KIND,
            &format!("/{id}"),
        )));
        tx.bind_intent();
        Ok(tx)
    }

    /// Reads the iApp service, its template reference and its known folder.
    ///
    /// # Errors
    /// A problem of the codec or an incomplete observation.
    pub fn iapp_service(
        &self,
        call: &Call,
        name: &crate::application::iapps::Name,
    ) -> Result<Option<crate::application::iapps::Service>, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .iapp_service(call, name)?)
    }

    /// Who last wrote the iApp service, when the journal proves it. It says
    /// nothing about the objects that the service made. None for a service that
    /// is absent.
    ///
    /// # Errors
    /// As [`Self::iapp_service`], or the problem of the store.
    pub fn iapp_last_writer(
        &self,
        call: &Call,
        name: &crate::application::iapps::Name,
    ) -> Result<Option<LastWriter>, Error> {
        let key = ObjectRef::new(bigip_planner::iapps::SERVICE, &name.service());
        let service = self.iapp_service(call, name)?;
        service
            .map(|service| self.last_writer(&key, service.generation))
            .transpose()
    }

    /// Who last wrote the iApps LX block, when the journal proves it. None for a
    /// block that is absent.
    ///
    /// # Errors
    /// As [`Self::iapps_lx_block`], or the problem of the store.
    pub fn iapps_lx_last_writer(
        &self,
        call: &Call,
        id: &crate::application::iapps_lx::BlockId,
    ) -> Result<Option<LastWriter>, Error> {
        let key = ObjectRef::new(crate::application::iapps_lx::KIND, &format!("/{id}"));
        let block = self.iapps_lx_block(call, id)?;
        block
            .map(|block| self.last_writer(&key, block.generation))
            .transpose()
    }

    fn last_writer(&self, key: &ObjectRef, generation: Option<u64>) -> Result<LastWriter, Error> {
        let store = self.adaptor.0.store.as_ref();
        Ok(bigip_execution::last_writer(
            store,
            &self.authority,
            key,
            generation,
        )?)
    }

    /// Reads the generation and prerequisite evidence of an installed template.
    ///
    /// # Errors
    /// A problem of the codec or an incomplete observation.
    pub fn iapp_template(
        &self,
        call: &Call,
        name: &crate::application::iapps::Name,
    ) -> Result<Option<crate::application::iapps::Template>, Error> {
        Ok(self
            .adaptor
            .appliance(&self.authority)?
            .iapp_template(call, name)?)
    }

    /// Creates a checked deployment transaction for a vacant classic iApp service.
    /// The template generation is rechecked before submission. The versioned
    /// token names the immutable JSON template parameters kept by the resolver.
    ///
    /// # Errors
    /// `invalid` for an empty owner, an invalid template path or an unversioned token.
    pub fn iapp_creation(
        &self,
        name: &crate::application::iapps::Name,
        template: &crate::application::iapps::ReviewedTemplate,
        parameters: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.iapp_deployment(name, template, parameters, owner, request_id, false)
    }

    /// Reconfigures an existing classic iApp with its reviewed installed template.
    ///
    /// # Errors
    /// An empty owner, an invalid template path or an unversioned parameter reference.
    pub fn iapp_reconfiguration(
        &self,
        name: &crate::application::iapps::Name,
        template: &crate::application::iapps::ReviewedTemplate,
        parameters: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.iapp_deployment(name, template, parameters, owner, request_id, true)
    }

    fn iapp_deployment(
        &self,
        name: &crate::application::iapps::Name,
        template: &crate::application::iapps::ReviewedTemplate,
        parameters: crate::secret::SecretToken,
        owner: &str,
        request_id: Option<&str>,
        reconfigure: bool,
    ) -> Result<Transaction, Error> {
        crate::application::iapps::Name::parse(&template.path)?;
        if owner.trim().is_empty() || parameters.version().is_none() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "iApp deployment needs an owner and a versioned parameter reference",
            )
            .into());
        }
        let review = serde_json::json!(template).to_string();
        let key = ObjectRef::new(bigip_planner::iapps::SERVICE, &name.service());
        let mut tx = self.transaction(request_id);
        tx.set_owner(owner);
        let edits = if reconfigure {
            bigip_planner::iapps::reconfiguration(key, review, parameters)
        } else {
            bigip_planner::iapps::creation(key, review, parameters)
        };
        for edit in edits {
            tx.push(edit);
        }
        tx.bind_intent();
        Ok(tx)
    }

    /// Creates an irreversible retirement transaction for a classic iApp.
    /// The owner is checked against the device's journal.
    ///
    /// # Errors
    /// `invalid` if no owner is given.
    pub fn iapp_retirement(
        &self,
        name: &crate::application::iapps::Name,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        if owner.trim().is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "iApp retirement needs an owner",
            )
            .into());
        }
        let mut tx = self.transaction(request_id);
        tx.set_owner(owner);
        tx.delete(&ObjectRef::new(
            bigip_planner::iapps::SERVICE,
            &name.service(),
        ));
        tx.bind_intent();
        Ok(tx)
    }

    /// Plans a Declarative API workload deployment. The baseline determines
    /// whether the checked transaction creates or replaces the application.
    /// No I/O.
    ///
    /// # Errors
    /// The owner must be nonempty. A protected input must be a secret token
    /// with a version, which the driver resolves only in the sent request. A
    /// readback cannot confirm its version, so a lost reply stays in doubt.
    pub fn declared_workload(
        &self,
        declaration: &crate::application::declared::Declaration,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        use bigip_adaptor::codec::declared::{FIELD, KIND};

        if owner.trim().is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "a Declarative API workload needs an owner",
            )
            .into());
        }
        let document = serde_json::json!(declaration);
        bigip_adaptor::codec::declared::check_protected(&document)?;
        let key = ObjectRef::new(KIND, &declaration.application().to_string());
        let mut tx = self.transaction(request_id);
        tx.set_owner(owner);
        tx.converge(
            &key,
            [(
                FIELD.into(),
                Desired::Value(Value::Text(document.to_string().into())),
            )],
            [FIELD.into()],
        );
        tx.bind_intent();
        Ok(tx)
    }

    /// Plans retirement of one Declarative API application. No I/O.
    /// The checked transaction verifies the owner's journal claims.
    /// Deleting an existing application requires accepting irreversible effects.
    ///
    /// # Errors
    /// `invalid` if no owner is given.
    pub fn declared_retirement(
        &self,
        application: &crate::application::declared::ApplicationPath,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        if owner.trim().is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "a Declarative API workload needs an owner",
            )
            .into());
        }
        let mut tx = self.transaction(request_id);
        tx.set_owner(owner);
        tx.delete(&ObjectRef::new(
            bigip_adaptor::codec::declared::KIND,
            &application.to_string(),
        ));
        tx.bind_intent();
        Ok(tx)
    }

    /// Plans the deployment of one tenant of an AS3 declaration. AS3 owns the
    /// whole partition of the tenant, and deletes what the declaration does not
    /// have. No I/O.
    ///
    /// Call [`Transaction::compare`] before the preview. Only a comparison on the
    /// device shows what AS3 changes.
    ///
    /// # Errors
    /// `invalid` if no owner is given, if the declaration does not have the
    /// tenant, or if it has the value of a secret or a setting that the request
    /// decides, such as `syncToGroup`.
    #[cfg(feature = "document-types")]
    pub fn as3_workload(
        &self,
        declaration: &crate::application::as3::Declaration,
        tenant: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        use bigip_application::as3::deployment::TenantDocument;

        let documents = TenantDocument::split(declaration)
            .map_err(|error| invalid_tenant(tenant, &error.to_string()))?;
        let document = documents.iter().find(|one| one.tenant() == tenant);
        let document = document
            .ok_or_else(|| invalid_tenant(tenant, "the declaration does not have the tenant"))?;
        let action = bigip_planner::as3::Action::Deploy(document.declaration().clone());
        self.as3_request(tenant, action, owner, request_id)
    }

    /// Plans the removal of an AS3 tenant with each object in its partition. No
    /// I/O. Call [`Transaction::compare`] before the preview.
    ///
    /// # Errors
    /// `invalid` if no owner is given, or for a name that is not one of a tenant.
    #[cfg(feature = "document-types")]
    pub fn as3_retirement(
        &self,
        tenant: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.as3_request(
            tenant,
            bigip_planner::as3::Action::Remove,
            owner,
            request_id,
        )
    }

    /// Renders a template of FAST on the device. FAST makes no application, and
    /// gets a marker in place of each secret.
    ///
    /// # Errors
    /// `unsupported` for a device without FAST or without a route for writes, and
    /// for a parameter with an address from an IPAM provider. `invalid` if the
    /// template puts a secret in an open place, or the refusal of FAST.
    #[cfg(feature = "document-types")]
    pub fn fast_render(
        &self,
        call: &Call,
        request: &crate::application::fast::deployment::RenderRequest,
    ) -> Result<crate::application::fast::deployment::Rendered, Error> {
        let appliance = self.adaptor.appliance(&self.authority)?;
        Ok(appliance.render_fast(call, request)?)
    }

    /// Plans the deployment of an application that FAST rendered. AS3 deploys it
    /// with the other applications of the tenant. No I/O.
    ///
    /// Call [`Transaction::compare`] before the preview, as for
    /// [`Self::as3_workload`]. The owner gets the whole partition of the tenant.
    ///
    /// # Errors
    /// `invalid` if no owner is given.
    #[cfg(feature = "document-types")]
    pub fn fast_workload(
        &self,
        rendered: &crate::application::fast::deployment::Rendered,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        let action = bigip_planner::as3::Action::Application {
            name: rendered.application().to_owned(),
            declaration: Some(rendered.declaration().clone()),
        };
        self.as3_request(rendered.tenant(), action, owner, request_id)
    }

    /// Plans the removal of one application of FAST. The other applications of
    /// the tenant stay. No I/O. Call [`Transaction::compare`] before the preview.
    ///
    /// The last application of a tenant goes with [`Self::as3_retirement`].
    ///
    /// # Errors
    /// `invalid` if no owner is given, or for a name that is not one of a tenant
    /// or of an application.
    #[cfg(feature = "document-types")]
    pub fn fast_retirement(
        &self,
        tenant: &str,
        application: &str,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        if application.is_empty() || application.contains('/') {
            return Err(invalid_tenant(tenant, "the application needs a name").into());
        }
        let action = bigip_planner::as3::Action::Application {
            name: application.to_owned(),
            declaration: None,
        };
        self.as3_request(tenant, action, owner, request_id)
    }

    #[cfg(feature = "document-types")]
    fn as3_request(
        &self,
        tenant: &str,
        action: bigip_planner::as3::Action,
        owner: &str,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        if owner.trim().is_empty() {
            return Err(invalid_tenant(tenant, "an AS3 workload needs an owner").into());
        }
        let key = bigip_planner::as3::key(tenant).ok_or_else(|| {
            invalid_tenant(tenant, "this is not the name of a tenant that AS3 can own")
        })?;
        let request = bigip_planner::as3::Request {
            action,
            review: None,
        };
        let mut tx = self.transaction(request_id);
        tx.set_owner(owner);
        tx.push(request.edit(key));
        tx.bind_intent();
        Ok(tx)
    }

    /// Reads the state that this device reports for each object and entry that
    /// the workload writes, in the order of the plan. The report changes no run
    /// and no outcome. An object is unknown when the device gives no proof.
    ///
    /// # Errors
    /// `invalid` if placement bound the workload to another device, or the
    /// problem of the driver.
    pub fn workload_status(
        &self,
        call: &Call,
        workload: &crate::application::native::Workload,
    ) -> Result<Vec<bigip_adaptor::status::ObjectStatus>, Error> {
        self.check_bound(workload)?;
        let mut objects: Vec<ObjectRef> = vec![];
        for edit in workload.edits().iter().filter(|e| !e.is_requirement()) {
            if !objects.contains(edit.key()) {
                objects.push(edit.key().clone());
            }
        }
        let appliance = self.adaptor.appliance(&self.authority)?;
        Ok(appliance.status(call, &objects)?)
    }

    fn check_bound(&self, workload: &crate::application::native::Workload) -> Result<(), Error> {
        if workload.authority() == self.authority {
            return Ok(());
        }
        Err(Problem::new(
            Class::Invalid,
            "bigip.preview.path",
            "the native workload is bound to a different device",
        )
        .into())
    }

    /// Makes a checked transaction from a native workload bound to this device.
    /// The document's owner is checked against the claims in the device journal.
    /// Borrowed resources are read as dependencies.
    ///
    /// # Errors
    /// `invalid` if placement bound the workload to another device.
    pub fn workload(
        &self,
        workload: &crate::application::native::Workload,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        self.check_bound(workload)?;
        Ok(self.native_workload_transaction(workload, request_id))
    }

    pub(crate) fn workload_for_writer(
        &self,
        workload: &crate::application::native::Workload,
        selected: &crate::estate::qualification::AuthorityStamp,
        request_id: Option<&str>,
    ) -> Result<Transaction, Error> {
        if workload.authority() != selected.authority || self.authority != selected.layout.writer {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "the estate workload is outside the selected writer connection",
            )
            .into());
        }
        Ok(self.native_workload_transaction(workload, request_id))
    }

    fn native_workload_transaction(
        &self,
        workload: &crate::application::native::Workload,
        request_id: Option<&str>,
    ) -> Transaction {
        let mut tx = self.transaction(request_id);
        tx.set_owner(workload.owner());
        for edit in workload.edits() {
            tx.push(edit.clone());
        }
        tx.creation_claims = Some(bigip_adaptor::CreationClaims::Create);
        tx.bind_intent();
        tx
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
            follow_copies: false,
            hold_limit: HOLD_LIMIT,
            typed_intent: None,
            creation_claims: None,
            draft_source: None,
            owner: None,
            claimed: vec![],
            is_repeat: false,
            partitions: bigip_adaptor::As3Partitions::default(),
            facts: bigip_adaptor::Facts::default(),
            audit: AuditPolicy::OnRecovery,
        }
    }

    /// Records ownership claims of existing objects: a name binding of each
    /// object to the owner, with its live revision, the actor and the
    /// approval. It changes no field, and it leaves nothing on the device.
    /// With a list of managed fields, a change of another field is refused
    /// with `bigip.ownership.unmanaged`, and so is a delete. An empty list is
    /// the full object. The owner can claim again with another list. To add a
    /// field, it must give `expected`, the view of its present values. A
    /// claim must have a live observation, and with `expected` the object
    /// must be as the review read it. All claims are written, or none.
    ///
    /// # Errors
    /// `invalid` for a part, an unknown field or an added field without a
    /// review, `not-found` for an object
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
            if let Some(field) = adoption.managed.iter().find(|f| {
                schema.is_none_or(|s| {
                    s.get(f).is_none() && (*f != bigip_adaptor::CODE || s.code.is_none())
                })
            }) {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.adopt.invalid",
                    format!("{} has no field {field}", key.kind.path()),
                )
                .target(key.to_string())
                .into());
            }
        }
        let live = self.load_live(call, keys)?;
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
                let is_same = |reviewed: &bigip_object::Observation| {
                    bigip_adaptor::port::same_baseline(reviewed, observation)
                };
                if !view.observation(key).is_some_and(is_same) {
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
            if let Some(old) = &old {
                old.check(key, Some(&adoption.owner), None)?;
                reviewed_fields(key, old, adoption, observation, expected.is_some())?;
            }
            // A claim on the object includes each entry in it.
            for (entry, claim) in bigip_execution::claims_inside(&**store, &self.authority, key)? {
                claim.check(&entry, Some(&adoption.owner), None)?;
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
                creation: None,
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

    /// The ownership claim of each key, or none. An entry without its own claim
    /// has the claim of its object. Reads the store only.
    ///
    /// # Errors
    /// The problem of the store.
    pub fn claims(&self, keys: &[ObjectRef]) -> Result<Vec<Option<Claim>>, Error> {
        let store = &self.adaptor.0.store;
        Ok(keys
            .iter()
            .map(|key| {
                let get = |key| store.get_claim(&bigip_execution::claim_id(&self.authority, key));
                let claim = match get(key)? {
                    None => get(bigip_execution::owned_object(key))?,
                    claim => claim,
                };
                Ok(claim.filter(|claim| claim.pending_run().is_none()))
            })
            .collect::<Result<_, Problem>>()?)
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
            .filter(|run| run.authority == self.authority && run.is_open())
            .collect();
        let mut claims = Vec::new();
        for key in keys {
            let id = bigip_execution::claim_id(&self.authority, key);
            let claim = store.get_claim(&id)?.ok_or_else(|| {
                Problem::new(
                    Class::NotFound,
                    "bigip.ownership.none",
                    format!("{key} has no ownership claim"),
                )
                .target(key.to_string())
            })?;
            claim.check(key, Some(&adoption.owner), None)?;
            if let Some(run) = active.iter().find(|run| {
                run.edits.iter().any(|edit| {
                    let claimed =
                        |key: &ObjectRef| bigip_execution::claim_id(&self.authority, key) == id;
                    !matches!(
                        edit["op"].as_str(),
                        Some("require-present" | "require-link")
                    ) && bigip_adaptor::port::json_key(&edit["key"])
                        .is_some_and(|k| claimed(&k) || claimed(bigip_execution::owned_object(&k)))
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

/// Checks that the owner saw the present value of each field that a new
/// adoption adds to the old one.
fn reviewed_fields(
    key: &ObjectRef,
    old: &Claim,
    adoption: &Adoption,
    live: &Observation,
    reviewed: bool,
) -> Result<(), Problem> {
    let added = old.added(&adoption.managed);
    let what = match &added {
        Some(fields) if fields.is_empty() => return Ok(()),
        Some(fields) => fields.join(", "),
        None => "all other fields".to_owned(),
    };
    let problem =
        |class, code, message| Err(Problem::new(class, code, message).target(key.to_string()));
    if !reviewed {
        return problem(
            Class::Invalid,
            "bigip.adopt.invalid",
            format!("to add {what} to the adoption of {key}, give the view of the review"),
        );
    }
    let unread = |field: &&String| matches!(live.field(field), FieldState::Unread(_));
    if let Some(field) = added.iter().flatten().find(unread) {
        return problem(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            format!("{key} {field} was not read"),
        );
    }
    Ok(())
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
        .or_else(|| {
            // An entry that no field of the catalogue holds, such as a
            // member of a DNS pool, is under the last word of its kind.
            let word = part.kind.path();
            let word = word.strip_prefix(&owner.kind.path())?.strip_prefix('/')?;
            (!word.contains('/')).then(|| word.to_owned())
        })
        .ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.revert.part",
                format!("{} holds no {}", owner.kind.path(), part.kind.path()),
            )
        })
}

#[cfg(feature = "document-types")]
fn invalid_tenant(tenant: &str, message: &str) -> Problem {
    Problem::new(Class::Invalid, "bigip.preview.path", message).target(format!("/{tenant}"))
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
        // One nested block has no name.
        path.extend(op.target.name.clone());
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
        Change::Create(fields) => Edit::Restore {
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
                    "{} {} has no earlier value that a revert can write, such as a secret that no record names. No option changes this: set the value in a new change",
                    op.target,
                    op.field.as_deref().unwrap_or_default()
                ),
            ));
        }
    })
}

/// The modules whose objects are all in a partition. Of the WAF kinds, only
/// the policy is: a signature and a signature set have a bare name.
const PARTITIONED: [&str; 5] = ["apm", "gtm", "ltm", "pem", "security"];

/// The key of an object of a kind that the program does not know. The only
/// object of its kind has an empty name. No I/O.
///
/// # Errors
/// `invalid` for a kind that is not catalogued, and for the name of an object
/// in a partition that is not a full path. A `sys/provision` object is in no
/// partition: its name is the module, such as `ltm`, and the old form `/ltm`
/// gives the same key.
pub fn object_key(kind: &str, name: &str) -> Result<ObjectRef, Error> {
    let kind = bigip_object::Kind::new(kind);
    if kind.path() == bigip_planner::baseline::PROVISION {
        let key = ObjectRef::new(kind.clone(), name);
        let module =
            bigip_planner::baseline::module(&key).ok_or_else(|| bigip_adaptor::no_module(&key))?;
        return Ok(ObjectRef::new(kind, module));
    }
    let path = kind.path();
    let module = path.split('/').next().unwrap_or_default();
    let partitioned = PARTITIONED.contains(&module) || path == "asm/policy";
    let short = partitioned && !name.is_empty() && !name.starts_with('/');
    if bigip_adaptor::schema().get(&kind).is_none() || short {
        let text = format!("{path} {name} is not a key of a catalogued kind");
        return Err(Problem::new(Class::Invalid, "bigip.key.invalid", text).into());
    }
    let key = ObjectRef {
        parent: None,
        kind,
        name: (!name.is_empty()).then(|| name.into()),
    };
    bigip_planner::variables::check_name(&key)?;
    Ok(key)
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

/// A synchronous draft bound to one device.
///
/// Edit the draft, then use [`load`](Self::load) to read the baseline.
/// Inspect [`preview`](Self::preview) to see the planned changes and blockers.
/// Edits and previews do no I/O. [`qualify`](Self::qualify) reads again to check
/// the baseline, capabilities and route. Qualification makes no device changes.
///
/// [`submit`](Self::submit) checks the change and records a [Run] with the
/// request ID. [`commit`](Self::commit) also drives that run to an outcome.
///
/// See the [complete in-memory example](../../../crates/control/docs/check-a-change.html#run-the-checked-change)
/// and the [admission and commit sequence](../../../docs/design/execution-timelines.html#admit-and-commit).
/// For callers that await I/O, see [`bigip_control::Transaction`](crate::Transaction).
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
    /// True when an edit of an original goes to the copy in its place.
    follow_copies: bool,
    /// How long a prepared run waits for the program before it aborts.
    hold_limit: Duration,
    /// The owner that the transaction changes objects for.
    owner: Option<String>,
    /// The edits and owner supplied together by a typed onboarding or workload entry point.
    typed_intent: Option<String>,
    creation_claims: Option<bigip_adaptor::CreationClaims>,
    /// The request ID of the exact native run that committed this draft.
    draft_source: Option<String>,
    /// When the run audits a commit.
    audit: AuditPolicy,
    /// The objects that another owner claims, as the last load read them.
    claimed: Vec<Problem>,
    /// True when the last load found a run of this request, or the run that it
    /// reverts.
    is_repeat: bool,
    /// What AS3 on the device means for the native changes.
    partitions: bigip_adaptor::As3Partitions,
    /// What the last load read for the preview besides the baseline.
    facts: bigip_adaptor::Facts,
}

/// The copy in the place of an original, from [`Device::present_copy`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresentCopy {
    /// The copy.
    pub key: ObjectRef,
    /// The digest of its state, which changes with each change of the copy.
    pub version: String,
}

/// The hold limit of a prepared transaction when the program sets none.
pub const HOLD_LIMIT: Duration = Duration::from_secs(300);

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
    fn copy_draft_from(&mut self, draft: &Self) {
        self.edits.clone_from(&draft.edits);
        self.follow_copies = draft.follow_copies;
        self.approved.clone_from(&draft.approved);
        self.baseline = None;
        self.claimed.clear();
        self.partitions = bigip_adaptor::As3Partitions::default();
        self.irreversible = draft.irreversible;
        self.ordered = draft.ordered;
        self.hold_limit = draft.hold_limit;
        self.owner.clone_from(&draft.owner);
        self.typed_intent.clone_from(&draft.typed_intent);
        self.creation_claims.clone_from(&draft.creation_claims);
        self.draft_source.clone_from(&draft.draft_source);
        self.audit = draft.audit;
    }

    fn bind_intent(&mut self) {
        self.typed_intent = Some(bigip_execution::intent_digest(
            self.owner(),
            &self.edits,
            self.creation_claims.as_ref(),
        ));
    }

    fn check_typed_intent(&self) -> Result<(), Problem> {
        bigip_execution::check_typed_intent(
            self.typed_intent.as_deref(),
            self.owner(),
            &self.edits,
            self.creation_claims.as_ref(),
        )
    }

    pub(crate) fn publish_owned_draft(&mut self, key: &ObjectRef, source: &str) {
        self.activation(key, crate::Activation::PublishDraft);
        self.draft_source = Some(source.to_owned());
        self.bind_intent();
    }

    fn verify_draft_source(&self, call: &Call) -> Result<(), Error> {
        let mut publications = self.edits.iter().filter_map(|edit| {
            let Edit::Activation {
                key,
                mode: crate::Activation::PublishDraft,
            } = edit
            else {
                return None;
            };
            Some(key)
        });
        let Some(key) = publications.next() else {
            return Ok(());
        };
        let unproven = || {
            Problem::new(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                "the publication needs the original committed native draft and its live fence",
            )
            .target(key.to_string())
        };
        let source = self
            .draft_source
            .as_deref()
            .filter(|id| !id.is_empty())
            .ok_or_else(unproven)?;
        if publications.next().is_some()
            || self.owner().is_none_or(str::is_empty)
            || self.typed_intent.is_none()
        {
            return Err(unproven().into());
        }
        let run = self.device.adaptor.run_for_request(source)?;
        let record = run.record()?;
        if record.state != RunState::Committed
            || !record.exact_fences
            || record.cause.is_some()
            || record.typed_intent.is_none()
            || record.authority != self.device.authority
            || record.owner.as_deref() != self.owner()
            || !record.edits.iter().any(|edit| {
                matches!(bigip_execution::json_edit(edit), Some(Edit::Activation { key: original, mode: crate::Activation::Draft }) if original == *key)
            })
        {
            return Err(unproven().into());
        }
        let [original] = record.units.as_slice() else {
            return Err(unproven().into());
        };
        let original = Unit::from_json(original)?;
        let bigip_adaptor::port::Fence::Group(fence) = original.fence_form() else {
            return Err(unproven().into());
        };
        if original.key != *key || bigip_adaptor::copy::made_draft(&original).is_none() {
            return Err(unproven().into());
        }
        let winner = record.winner.as_deref().ok_or_else(unproven)?;
        let fence = ObjectRef::new(
            "ltm/data-group/internal",
            &format!("/{}/{fence}", original.partition()),
        );
        let view = self
            .device
            .load_fresh(&call.fresh(), Read::key(fence.clone()))?;
        let fence_entry = fence
            .clone()
            .part("ltm/data-group/internal/records", winner);
        let recorded = view.observation(&fence).and_then(|seen| {
            (seen.presence == bigip_object::Presence::Present
                && seen.parts.len() == 1
                && seen.field("type").value() == Some(&Value::from("string")))
            .then(|| seen.parts.values().next())
            .flatten()
        });
        if !recorded.is_some_and(|entry| {
            entry.key == fence_entry
                && entry.presence == bigip_object::Presence::Present
                && entry.field("data").value() == Some(&Value::from(record.id.as_str()))
        }) {
            return Err(unproven().into());
        }
        Ok(())
    }

    fn attach_intent(&self, mut preview: Preview) -> Preview {
        preview.typed_intent.clone_from(&self.typed_intent);
        preview.creation_claims.clone_from(&self.creation_claims);
        preview.owner.clone_from(&self.owner);
        preview
    }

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
        let run = bigip_execution::run_id(&self.request_id);
        self.claimed = bigip_execution::claims_against(
            &*self.device.adaptor.0.store,
            &self.device.authority,
            &self.edits,
            self.owner(),
            Some(&run),
        )?;
        Ok(())
    }

    /// The request ID. Store it before the submit.
    #[must_use]
    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    /// Borrows the run handle recorded after admission. Clone the handle to
    /// retain it after dropping the draft.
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
        for edit in handle.edits {
            self.push(edit);
        }
    }

    /// The generic edit, for a kind that was not known when the program was
    /// compiled.
    pub fn set(&mut self, key: &ObjectRef, path: &[&str], value: Value) {
        self.push(Edit::Set {
            key: key.clone(),
            path: FieldPath::new(path.iter().copied()),
            value,
        });
    }

    /// Adds any edit of the planner, such as a clear or a converge. A field
    /// of an object that this transaction makes goes into its `add`.
    pub fn push(&mut self, edit: Edit) {
        edit.record(&mut self.edits);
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
    /// catalogue. With [`Activation::InPlace`](crate::Activation::InPlace) the store and the apply run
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

    /// Lets an edit of an original change the copy that a switch put in its place.
    /// Off by default: such a change is then the blocker `bigip.copy.superseded`.
    /// [`Self::load`] gives the edits the names of the copy, and the preview names
    /// both objects in the warning `bigip.copy.followed`. It refuses the change
    /// unless the records of the SDK name the one copy that traffic uses, and the
    /// commit checks this again. The setting has no effect on a typed workload. No
    /// I/O.
    pub fn follow_copies(&mut self) {
        self.follow_copies = true;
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
        self.load_for_qualification(call, false)
    }

    fn load_for_qualification(&mut self, call: &Call, exact: bool) -> Result<(), Error> {
        self.check_typed_intent()?;
        if self
            .edits
            .iter()
            .any(|edit| edit.key().kind.path() == bigip_planner::baseline::first_contact::KIND)
        {
            self.baseline = Some(bigip_adaptor::observed(&self.device.authority, vec![])?);
            return Ok(());
        }
        let mut keys: Vec<ObjectRef> = self.edits.iter().map(|e| e.read_key().clone()).collect();
        keys.extend(bigip_adaptor::cycle::draft_reads(&self.edits));
        keys.extend(bigip_planner::baseline::extensions::workload_read(
            &self.edits,
        ));
        keys.extend(bigip_adaptor::copy::successor::records(&self.edits));
        keys.sort();
        keys.dedup();
        self.baseline = Some(self.device.load_live(call, &keys)?);
        // A second read has the objects that the copies need.
        if self.follow_copies
            && self.typed_intent.is_none()
            && self.approved.is_none()
            && let Some(baseline) = &self.baseline
            && let Some(edits) =
                bigip_adaptor::copy::successor::on_copies(&self.edits, baseline.observations())
        {
            self.edits = edits;
            return self.load_for_qualification(call, exact);
        }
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
            {
                *recorded = None;
                let owner = bigip_planner::root(key);
                let Some(owner) = baseline.and_then(|view| view.observation(owner)) else {
                    continue;
                };
                let (target, field) = match path.0.as_slice() {
                    [field] => (&*key, field),
                    // A field of an entry, such as the passphrase of a
                    // certificate entry.
                    [parts, part, field] => match bigip_planner::part_of(owner, parts, part) {
                        Some(entry) => (&entry.key, field),
                        None => continue,
                    },
                    _ => continue,
                };
                let now = Some(bigip_adaptor::port::baseline_digest(owner));
                *recorded = bigip_execution::recorded_secret(
                    store.as_ref(),
                    &self.device.authority,
                    target,
                    field,
                    now.as_deref(),
                )?
                .map(|record| record.token);
            }
        }
        self.is_repeat = bigip_execution::is_repeat(store.as_ref(), &self.request_id)?;
        let appliance = self.device.adaptor.appliance(&self.device.authority)?;
        self.facts = bigip_adaptor::Facts::default();
        if let Some(baseline) = &self.baseline {
            self.facts = appliance.facts(call, baseline, &self.preview());
        }
        self.read_as3_ownership(call, &appliance, exact);
        self.read_claims()
    }

    fn read_as3_ownership(
        &mut self,
        call: &Call,
        appliance: &bigip_adaptor::Appliance,
        exact: bool,
    ) {
        let changed = bigip_execution::changed_partitions(&self.edits);
        self.partitions = if exact {
            appliance.fresh_as3_partitions(call, &changed)
        } else {
            appliance.as3_partitions(call, &changed)
        };
    }

    /// Compares each AS3 tenant of the transaction with the device, then reads the
    /// baselines as [`Self::load`] does. The preview then names each object that
    /// AS3 makes, changes or deletes.
    ///
    /// This is not only a read. AS3 makes and removes objects of its own, keeps a
    /// record of the comparison, and can write the ID of the comparison to its
    /// stored declaration. So a program calls it only when it has permission to
    /// change the device. A protected input is sent to the device.
    ///
    /// # Errors
    /// `conflict` if another owner has the tenant, `unsupported` for a device
    /// without AS3 or without a route for writes, or the refusal of AS3.
    pub fn compare(&mut self, call: &Call) -> Result<(), Error> {
        use bigip_planner::as3;

        self.check_typed_intent()?;
        self.read_claims()?;
        if let Some(problem) = self.claimed.first() {
            return Err(problem.clone().into());
        }
        let appliance = self.device.adaptor.appliance(&self.device.authority)?;
        for edit in &mut self.edits {
            let Some(mut request) = as3::of_edit(edit) else {
                continue;
            };
            let key = edit.key().clone();
            request.review = Some(appliance.compare_tenant(call, &key, &request.action)?);
            *edit = request.edit(key);
        }
        self.approved = None;
        self.load(call)
    }

    /// Compares the undo of an AS3 request, and refuses it if someone changed the
    /// tenant after the run with this readback.
    fn compare_undo(&mut self, call: &Call, readback: Option<&str>) -> Result<(), Error> {
        self.compare(call)?;
        let now = self.baseline.iter().flat_map(View::observations);
        let mut tenants = now.filter(|(key, _)| bigip_planner::as3::tenant(key).is_some());
        let digest = bigip_adaptor::port::baseline_digest;
        let changed = tenants.find(|(_, now)| readback != Some(&*digest(now)));
        changed.map_or(Ok(()), |(key, _)| {
            Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "nothing proves that AS3 has the tenant as the run left it, so an undo can remove a later change",
            )
            .target(key.to_string())
            .into())
        })
    }

    /// What the last [`Self::compare`] found for each AS3 tenant, by its name.
    #[must_use]
    pub fn tenant_reviews(&self) -> BTreeMap<String, bigip_planner::as3::Review> {
        let review = |edit| {
            let review = bigip_planner::as3::of_edit(edit)?.review?;
            Some((bigip_planner::as3::tenant(edit.key())?.to_owned(), review))
        };
        self.edits.iter().filter_map(review).collect()
    }

    fn has_tenant(&self) -> bool {
        let mut edits = self.edits.iter();
        edits.any(|edit| bigip_planner::as3::tenant(edit.key()).is_some())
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
        if let Err(problem) = self.check_typed_intent() {
            let mut preview = Preview::default();
            preview.blockers.push(problem);
            return self.attach_intent(preview);
        }
        let empty = || bigip_adaptor::observed(&self.device.authority, vec![]);
        let preview = match self.device.adaptor.appliance(&self.device.authority) {
            Ok(appliance) => match self.baseline.clone().map_or_else(empty, Ok) {
                Ok(baseline) => {
                    let mut preview = appliance.preview_on(&baseline, &self.edits, &self.facts);
                    preview.blockers.extend(
                        self.claimed
                            .iter()
                            .chain(&self.partitions.blockers)
                            .cloned(),
                    );
                    preview
                        .warnings
                        .extend(self.partitions.warnings.iter().cloned());
                    let absent = self.absent_deletes(&preview);
                    preview.blockers.extend(absent);
                    if self.creation_claims == Some(bigip_adaptor::CreationClaims::Create) {
                        let units = preview.units_for_execution();
                        let unclaimed = bigip_execution::unclaimable(units, &self.edits);
                        preview.blockers.extend(unclaimed);
                    }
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
        };
        self.attach_intent(preview)
    }

    /// One blocker for each object or entry that the program deletes and that the
    /// read does not show. The retirement of an application and a revert can find
    /// that nothing is left to do.
    fn absent_deletes(&self, preview: &Preview) -> Vec<Problem> {
        if self.is_repeat || self.typed_intent.is_some() {
            return vec![];
        }
        let absent = bigip_execution::absent_deletes(preview, &self.edits);
        let blocker = |key: &&ObjectRef| {
            let text = format!("{key} is not present");
            Problem::new(Class::NotFound, "bigip.preview.absent", text).target(key.to_string())
        };
        absent.iter().map(blocker).collect()
    }

    /// Reads the footprint again, and checks the capability, the baseline and
    /// the route. No effect.
    ///
    /// # Errors
    /// `stale` with the code `bigip.preview.changed` when a baseline changed;
    /// `unsupported` without a capability record.
    pub fn qualify(&mut self, call: &Call) -> Result<Preview, Error> {
        self.qualify_native(call, false)
    }

    pub(crate) fn qualify_native(&mut self, call: &Call, exact: bool) -> Result<Preview, Error> {
        self.check_typed_intent()?;
        self.verify_draft_source(call)?;
        let appliance = self.device.adaptor.appliance(&self.device.authority)?;
        // Ownership is read again at each qualify, so a claim that another
        // owner made after the preview stops the write.
        self.read_claims()?;
        if let Some(problem) = self.claimed.first() {
            return Err(problem.clone().into());
        }
        if self.approved.is_some() || self.baseline.is_none() {
            self.load_for_qualification(call, exact)?;
        } else {
            self.read_as3_ownership(call, &appliance, exact);
        }
        if let Some(problem) = self.claimed.iter().chain(&self.partitions.blockers).next() {
            return Err(problem.clone().into());
        }
        if exact && let Some(problem) = self.partitions.warnings.first() {
            return Err(problem.clone().into());
        }
        let Some(approved) = &self.approved else {
            let preview = self.preview();
            let qualified = appliance.qualify(call, &preview, &self.edits)?;
            return Ok(self.attach_intent(qualified));
        };
        // After a change, preview() gives the new preview from the fresh read.
        let stored = Preview::from_units(approved.clone());
        match appliance.qualify(call, &stored, &self.edits) {
            Ok(fresh) => match self.absent_deletes(&fresh).pop() {
                Some(problem) => Err(problem.into()),
                None => Ok(self.attach_intent(fresh)),
            },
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
            Some(units) => self.attach_intent(Preview::from_units(units.clone())),
            None => self.preview(),
        }
        .to_json();
        let mut stored = json!({
            "version": STORED_VERSION,
            "authority": self.device.authority,
            "request_id": self.request_id,
            "owner": self.owner,
            "audit": self.audit.as_str(),
            "edits": self.edits.iter().map(bigip_execution::edit_json).collect::<Vec<_>>(),
            "digest": preview_digest(&preview),
            "preview": preview,
        });
        if let Some(source) = &self.draft_source {
            stored["draft_source"] = source.as_str().into();
        }
        stored
    }

    /// Qualifies the preview and records the admitted run with the request
    /// ID. This synchronous call returns before [`Run::outcome`] drives the
    /// run. Submitting the same request ID and preview gives the same run
    /// if the change is still valid.
    ///
    /// # Errors
    /// As [`Self::qualify`], or `conflict` for a reused request ID. A request ID
    /// whose run committed is also refused when the device no longer has the
    /// change, as after a restore.
    pub fn submit(&mut self, call: &Call) -> Result<Run, Error> {
        self.submit_native(call, false)
    }

    pub(crate) fn submit_native(&mut self, call: &Call, exact_fences: bool) -> Result<Run, Error> {
        if let Some(run) = &self.run {
            return Ok(run.clone());
        }
        let is_committed = self.has_committed()?;
        let preview = self.qualify_native(call, exact_fences)?;
        if exact_fences && !self.same_reviewed_fences(&preview) {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the approved native transaction fence changed before admission",
            )
            .into());
        }
        if is_committed {
            self.check_change_is_there(&preview)?;
        }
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
                    .for_owner(self.owner.as_deref())
                    .with_exact_fences(exact_fences)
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

    pub(crate) fn same_reviewed_fences(&self, preview: &Preview) -> bool {
        self.approved.as_ref().is_some_and(|approved| {
            bigip_execution::same_fences(approved, preview.units_for_execution())
        })
    }

    pub(crate) fn seal_missing_native(&self) -> Result<Run, Error> {
        let units = self.approved.as_ref().ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.preview.requirements",
                "inspection needs the stored native review",
            )
        })?;
        let preview = self.attach_intent(Preview::from_units(units.clone()));
        let adaptor = &self.device.adaptor;
        let authority = &self.device.authority;
        let id = adaptor.with_executor(authority, |executor| {
            Ok(executor
                .audit(self.audit)
                .for_owner(self.owner.as_deref())
                .with_exact_fences(true)
                .seal_missing_native(&self.request_id, &preview, &self.edits)?)
        })?;
        Ok(Run {
            adaptor: adaptor.clone(),
            id,
            authority: authority.clone(),
        })
    }

    /// Whether the journal has a run of this request ID that committed.
    fn has_committed(&self) -> Result<bool, Error> {
        let id = bigip_execution::run_id(&self.request_id);
        let run = self.device.adaptor.0.store.get(&id)?;
        Ok(run.is_some_and(|run| run.state == RunState::Committed))
    }

    /// Refuses the request ID of a run that committed before this read, when the
    /// read still shows the baseline of that run. A restore of the device does
    /// this. The outcome of the run is then not the state of the device.
    fn check_change_is_there(&self, preview: &Preview) -> Result<(), Error> {
        let id = bigip_execution::run_id(&self.request_id);
        let is_same = self
            .device
            .adaptor
            .0
            .store
            .get(&id)?
            .is_some_and(|run| run.digest == preview.digest());
        let mut units = preview.units_for_execution().iter().flat_map(Unit::each);
        // A read does not show a secret, so only another change is proof.
        let is_missing = units.any(|unit| {
            unit.guarantee != Guarantee::PerStep
                && unit
                    .operations
                    .iter()
                    .any(|op| !matches!(op.change, Change::Secret(_)))
        });
        if !is_same || !is_missing {
            return Ok(());
        }
        Err(Problem::new(
            Class::Conflict,
            "bigip.request.reused",
            format!(
                "{id} committed with this request ID, but the device does not have its change now, as after a restore; use a new request ID to make the change again"
            ),
        )
        .operation("adaptor.submit")
        .into())
    }

    /// Finds the run that this request ID already has for the same change,
    /// such as one of an earlier process, or none. It reads only the journal
    /// and needs no baseline, so a program calls it before `load`. A found
    /// run is then the run of this transaction.
    ///
    /// # Errors
    /// `conflict` with `bigip.request.reused` if the run has another device,
    /// owner or edits, or the problem of the journal.
    pub fn find_run(&mut self) -> Result<Option<Run>, Error> {
        if self.run.is_none() {
            self.run = self
                .device
                .adaptor
                .with_executor(&self.device.authority, |e| {
                    Ok(e.for_owner(self.owner.as_deref()).find(
                        &self.request_id,
                        &self.edits,
                        self.creation_claims.as_ref(),
                    )?)
                })?
                .map(|id| Run {
                    adaptor: self.device.adaptor.clone(),
                    id,
                    authority: self.device.authority.clone(),
                });
        }
        Ok(self.run.clone())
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
    /// device carries runs as ordered groups, each in its own native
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

    /// Submits, then drives the admitted run to an outcome.
    ///
    /// A time limit or cancellation can end this call after admission. Use
    /// [`Self::run`] to check for the run, then use a fresh [Call] with
    /// [`Run::outcome`] to continue it. Use [`Run::stop`] to request a safe stop.
    ///
    /// See [recover the run after a lost reply](../../../crates/control/docs/errors-and-recovery.html#replay-a-lost-rest-commit-reply).
    ///
    /// # Errors
    /// The error of the outcome: `InDoubt` with the run, `Conflict` for a lost
    /// race, `Stale`, `Refused`, or the problem of the submit.
    pub fn commit(&mut self, call: &Call) -> Result<CommitOutcome, Error> {
        self.submit(call)?.outcome(call)
    }

    /// Sets how long a prepared transaction waits for the program before
    /// it aborts. The default is [`HOLD_LIMIT`].
    pub fn set_hold_limit(&mut self, limit: Duration) {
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
        self.prepare_with_admission(call, None, |_| Ok(()))
    }

    fn prepare_with_admission(
        &mut self,
        call: &Call,
        estate: Option<&str>,
        admitted: impl FnOnce(&RunRef) -> Result<(), Error>,
    ) -> Result<Prepared, Error> {
        if self.run.is_some() {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.prepare.submitted",
                "the transaction was submitted already",
            )
            .into());
        }
        let is_committed = self.has_committed()?;
        let preview = self.qualify(call)?;
        if is_committed {
            self.check_change_is_there(&preview)?;
        }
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
                let id = e
                    .audit(self.audit)
                    .for_owner(self.owner.as_deref())
                    .prepare(&self.request_id, &preview, &self.edits, limit)?;
                admitted(&id)?;
                let record = e.for_estate(estate).drive(call, &id)?;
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
        Ok(Prepared::new(run, preview, estate))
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
    estate: Option<String>,
    keeper: Option<Keeper>,
}

#[derive(Debug)]
struct Keeper {
    stop: Arc<Stop>,
    thread: std::thread::JoinHandle<()>,
}

type Stop = (std::sync::Mutex<bool>, std::sync::Condvar);

/// Waits for the stop. A stop from before the wait counts: its notification does not come again.
fn stopped_within((flag, wake): &Stop, limit: Duration) -> bool {
    let stopped = flag.lock().unwrap_or_else(PoisonError::into_inner);
    let (stopped, _) = wake
        .wait_timeout_while(stopped, limit, |stopped| !*stopped)
        .unwrap_or_else(PoisonError::into_inner);
    *stopped
}

impl Prepared {
    fn new(run: Run, preview: Preview, estate: Option<&str>) -> Self {
        let estate = estate.map(str::to_owned);
        let stop = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let thread = {
            let (run, stop, estate) = (run.clone(), Arc::clone(&stop), estate.clone());
            std::thread::spawn(move || {
                let every = Duration::from_secs(bigip_execution::LOCK_SECONDS / 4);
                while !stopped_within(&stop, every) {
                    let kept = run.adaptor.with_executor(&run.authority, |e| {
                        Ok(e.for_estate(estate.as_deref())
                            .keep(&Call::new(), &run.id)?)
                    });
                    if kept.is_ok_and(|r| r.state != RunState::Prepared) {
                        return;
                    }
                }
            })
        };
        Self {
            run,
            preview,
            estate,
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
        let record = self.run.adaptor.with_executor(&self.run.authority, |e| {
            Ok(e.for_estate(self.estate.as_deref())
                .proceed(call, &self.run.id)?)
        })?;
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
        self.run.adaptor.with_executor(&self.run.authority, |e| {
            Ok(e.for_estate(self.estate.as_deref())
                .stop(&self.run.id)?
                .into())
        })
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
    /// Why the run did not commit or is in doubt. `None` for a commit and for
    /// a run that has not ended. A revert that committed, or that had nothing
    /// to do, has `bigip.revert.gone` here when the device no longer shows an
    /// object or an entry that the reverted run made. The message names each.
    pub cause: Option<Problem>,
    /// Who ended this run in doubt with [`Run::close`], and why.
    pub closed: Option<RunClosure>,
}

impl From<RunRecord> for RunStatus {
    fn from(record: RunRecord) -> Self {
        let cause = match record.state {
            RunState::Admitted | RunState::Prepared => None,
            _ => problem_of(&record).or_else(|| bigip_execution::not_found(&record)),
        };
        let state = serde_json::to_value(record.state)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        Self {
            id: record.id,
            state,
            attempts: record.attempts.len(),
            cause,
            closed: record.closed,
        }
    }
}

/// A cloneable handle to an admitted run.
///
/// Read the journal with [`status`](Self::status). Continue the run with
/// [`outcome`](Self::outcome), or request a safe stop with [`stop`](Self::stop).
/// Dropping the handle leaves the admitted run available for recovery.
/// Store the [ID](Self::id) to reopen the run with [`Adaptor::run`].
/// To reopen it in a new process, configure the same authority and persistent
/// journal. If you have only the request ID, use [`Adaptor::run_for_request`].
///
/// See the [Rust recovery guide](../../../crates/control/docs/errors-and-recovery.html#inspect-or-continue-a-run)
/// and the [recovery sequence](../../../docs/design/execution-timelines.html#recover-an-uncertain-result).
/// See also the [checked run example](../../../crates/control/docs/check-a-change.html#verify-the-run-and-its-inverse).
/// For awaitable calls, see [`crate::Run`].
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

    pub(crate) fn authority(&self) -> &str {
        &self.authority
    }

    /// Reads a journal snapshot with the state, attempt count and cause.
    /// This synchronous call makes no device requests. The [`RunStatus`]
    /// owns its data.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn status(&self) -> Result<RunStatus, Error> {
        Ok(self.record()?.into())
    }

    pub(crate) fn record(&self) -> Result<RunRecord, Error> {
        self.adaptor
            .with_executor(&self.authority, |e| Ok(e.status(&self.id)?))
    }

    /// Returns a recorded final outcome or continues the same run, which
    /// can contact the device to verify or complete work.
    ///
    /// A timeout or [`Call::cancel`] can end the wait. Use a fresh [`Call`]
    /// with the same run to wait again. To request a safe stop, use
    /// [`Self::stop`]. See [admission and caller waits](../../../docs/design/async-calls.html#run-admission-and-caller-waits).
    ///
    /// See [recover the run after a lost reply](../../../crates/control/docs/errors-and-recovery.html#replay-a-lost-rest-commit-reply).
    ///
    /// # Errors
    /// As [`Transaction::commit`].
    pub fn outcome(&self, call: &Call) -> Result<CommitOutcome, Error> {
        let record = self
            .adaptor
            .with_executor(&self.authority, |e| Ok(e.drive(call, &self.id)?))?;
        outcome_of(&self.adaptor, &self.authority, &record)
    }

    /// Inspect the original attempt without issuing a new device submission.
    ///
    /// # Errors
    /// The problem of the journal or original inspection route.
    pub fn inspect_attempt(&self, call: &Call) -> Result<RunStatus, Error> {
        self.adaptor.with_executor(&self.authority, |executor| {
            Ok(executor.inspect_attempt(call, &self.id)?.into())
        })
    }

    /// The temporary files that an AS3 deployment made, and which of them stay on
    /// the device. Empty while the run has no result, because AS3 can still need
    /// them. It reads only the journal.
    ///
    /// # Errors
    /// The problem of the journal.
    pub fn temporary_files(&self) -> Result<Vec<bigip_planner::as3::files::TemporaryFile>, Error> {
        let record = self
            .adaptor
            .with_executor(&self.authority, |e| Ok(e.status(&self.id)?))?;
        let receipts = record
            .attempts
            .iter()
            .filter_map(|one| one.receipt.as_ref());
        let files = receipts.filter_map(bigip_adaptor::port::Receipt::from_json);
        Ok(files
            .flat_map(|receipt| match receipt {
                bigip_adaptor::port::Receipt::As3 { files, .. } => files,
                _ => vec![],
            })
            .collect())
    }

    /// Requests a stop at the next safe point. If the run is prepared,
    /// this can contact the device to release staged work. After a possible
    /// submission, this returns the current [`RunStatus`]. Use
    /// [`Self::outcome`] to continue recovery as needed.
    ///
    /// # Errors
    /// A problem reading the journal or stopping the run.
    pub fn stop(&self) -> Result<RunStatus, Error> {
        self.adaptor
            .with_executor(&self.authority, |e| Ok(e.stop(&self.id)?.into()))
    }

    /// Reads what the device shows for a run in doubt that no later read can
    /// settle: a change of an iApp service or an iApps LX block whose answer
    /// was lost. The digest of the review is the input of [`Self::close`].
    /// It changes nothing on the device.
    ///
    /// # Errors
    /// `conflict` with `bigip.run.not-closable` for each other run, or the
    /// problem of the read or the journal.
    pub fn review(&self, call: &Call) -> Result<RunReview, Error> {
        self.adaptor
            .with_executor(&self.authority, |e| Ok(e.review(call, &self.id)?))
    }

    /// Ends a run in doubt that a person reviewed. The run no longer holds the
    /// device and is never sent again. Its state stays `in-doubt`, because the
    /// result is still not known. It changes nothing on the device, and gives
    /// no owner to an object that the run made: [`Device::adopt`] does.
    ///
    /// # Errors
    /// `stale` with `bigip.preview.changed` if the device shows something else
    /// than the review; `conflict` with `bigip.lock.held` before
    /// [`RunReview::close_after`]; `invalid` with `bigip.run.closure` without
    /// an actor or a reason; or as [`Self::review`].
    pub fn close(
        &self,
        call: &Call,
        digest: &str,
        actor: &str,
        reason: &str,
    ) -> Result<RunStatus, Error> {
        self.adaptor.with_executor(&self.authority, |e| {
            Ok(e.close(call, &self.id, digest, (actor, reason))?.into())
        })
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
                "another run changed the object first, so this run changed nothing",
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
    /// The status of the run of the revert has the cause `bigip.revert.gone` if
    /// an object or an entry that this run made is no longer there under its
    /// name. The revert puts back all the rest.
    ///
    /// A revert that ended and changed nothing, such as for a change of another
    /// writer, can run again when its reason is gone.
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
        if self.run.adaptor.0.store.estates()?.iter().any(|estate| {
            estate.participants.iter().any(|participant| {
                participant.sync.is_some()
                    && participant.authority == self.run.authority
                    && (participant.run.as_deref() == Some(&self.run.id.0)
                        || participant.retries.contains(&self.run.id.0)
                        || participant.revert.as_deref() == Some(&self.run.id.0))
            })
        }) {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.revert.unit",
                "a ConfigSync participant requires a coordinated group revert",
            )
            .into());
        }
        let store = self.run.adaptor.0.store.as_ref();
        let (request, earlier) = bigip_execution::next_revert(store, &self.run.id.0)?;
        let mut tx = self.inverse_draft()?;
        tx.request_id = request;
        if tx.has_tenant() {
            // A new comparison differs from the one of an earlier revert.
            if let Some(run) = tx.find_run()? {
                return run.outcome(call);
            }
            let id = &self.run.id;
            let readback = store.get(&id.0)?.and_then(|record| record.readback);
            tx.compare_undo(call, readback.as_deref())?;
        }
        tx.commit(call).map_err(|error| match earlier {
            Some(run) if error.problem().code == "bigip.request.reused" => {
                let mut problem = error.problem().clone();
                problem.message = reverted_before(&run);
                problem.into()
            }
            _ => error,
        })
    }

    /// The owner of the units that a run committed before it ended without its
    /// switch, so that the coordinator of a stage can revert them.
    fn before_switch(run: Run) -> Self {
        Self {
            run,
            committed: true,
            attempt: None,
            irreversible: Irreversible::Refuse,
            ordered: false,
            audit: None,
        }
    }

    /// Builds the inverse without qualifying, admitting, or driving a run.
    ///
    /// The request ID is stable for the source run. A coordinator must review
    /// the draft against the forward readback and persist this exact inverse
    /// run's admission before allowing a drive. Recover an admitted inverse
    /// by its recorded run ID when its effect is uncertain.
    fn inverse_draft(&self) -> Result<Transaction, Error> {
        let record = self
            .run
            .adaptor
            .with_executor(&self.run.authority, |e| Ok(e.status(&self.run.id)?))?;
        let switched = record.state == RunState::Committed;
        if !switched && (!record.state.is_final() || record.done == 0) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.revert.not-owned",
                "this run did not commit, so it owns nothing to revert",
            )
            .into());
        }
        // Every unit up to the last committed one, the last first. A unit
        // of an apply cycle that only applies has no operations: the plan of
        // the inverse edits makes its own apply.
        let units = record.in_effect()?;
        if units.is_empty() {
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
        tx.owner = record.owner;
        let stages = units.iter().flat_map(Unit::each);
        let copies: Vec<_> = stages.filter_map(bigip_adaptor::copy::staged).collect();
        for unit in units.iter().rev() {
            // A switch of several units: the joined units, the last first.
            let mut each: Vec<&Unit> = unit.each().collect();
            each.reverse();
            for one in each {
                for op in one.inverse() {
                    let original = copies.iter().find_map(|(original, copy)| {
                        bigip_adaptor::copy::successor::on_original(&op, copy, original)
                    });
                    match original {
                        // The copy stays as it is. The original still has the
                        // earlier values, or gets them again.
                        Some(op)
                            if op.field.is_some()
                                && !matches!(
                                    op.change,
                                    Change::Secret(_) | Change::Irreversible
                                ) =>
                        {
                            tx.push(edit_of(op.owner(), &op)?);
                        }
                        Some(_) => {}
                        None => tx.push(edit_of(&one.key, &op)?),
                    }
                }
            }
        }
        // The earlier actions of a rule and the earlier profiles of a virtual
        // server can name an original.
        let users: std::collections::BTreeSet<_> = tx
            .edits
            .iter()
            .map(|edit| bigip_planner::root(edit.key()))
            .filter(|key| ["ltm/policy", "ltm/virtual"].contains(&&*key.kind.path()))
            .cloned()
            .collect();
        for key in users {
            tx.push(Edit::AsNamed { key });
        }
        for (key, copy) in copies {
            tx.push(Edit::SwitchBack { key, copy });
        }
        for edit in record.edits.iter().filter_map(bigip_execution::json_edit) {
            match edit {
                // The revert of a switch back gives traffic to the copy again.
                Edit::SwitchBack { key, copy } if switched => tx.push(Edit::SwitchBack {
                    key: copy,
                    copy: key,
                }),
                // A change that went in place goes back in place.
                Edit::Activation {
                    ref key,
                    mode: crate::Activation::InPlace,
                } => {
                    tx.push(Edit::AsNamed { key: key.clone() });
                    tx.push(edit);
                }
                _ => {}
            }
        }
        tx.creation_claims = match record.creation_claims {
            Some(bigip_adaptor::CreationClaims::Create) => {
                Some(bigip_adaptor::CreationClaims::Release { run: record.id })
            }
            Some(bigip_adaptor::CreationClaims::Release { .. }) => {
                Some(bigip_adaptor::CreationClaims::Create)
            }
            None => None,
        };
        if tx.creation_claims.is_some() {
            tx.bind_intent();
        }
        Ok(tx)
    }
}

/// Why a run has no other revert, and what the program can do.
fn reverted_before(run: &bigip_execution::RunRecord) -> String {
    let id = &run.id;
    match run.state {
        RunState::Committed | RunState::Satisfied => {
            format!("the run was reverted before, by {id}")
        }
        state if !state.is_final() => {
            format!("an earlier revert, {id}, has no result yet: recover it first")
        }
        _ if run.done > 0 => {
            let cause = run.cause.as_ref().map_or("", |(_, message)| message);
            format!(
                "an earlier revert, {id}, ended before it was complete ({cause}): finish what is not completed, then change back the rest with a new transaction"
            )
        }
        _ => format!(
            "an earlier revert, {id}, was refused by the device, and a part of it can have an effect: change back the rest with a new transaction"
        ),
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
    parallel: usize,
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
            parallel: PARALLEL,
        }
    }

    /// The largest number of devices that a read or a stage uses at the same time.
    /// The default is [`PARALLEL`], and a limit of 0 is 1.
    #[must_use]
    pub fn parallel(mut self, limit: usize) -> Self {
        self.parallel = limit.max(1);
        self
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

    /// Audits one expected `ConfigSync` commit against every named peer.
    ///
    /// # Errors
    /// An invalid audit request or a problem from any peer.
    pub fn audit_config_sync(
        &self,
        call: &Call,
        audit: &crate::baseline::ha::GroupAudit,
    ) -> Result<crate::baseline::ha::Convergence, Error> {
        audit.inspect(|authority, group| {
            self.adaptor
                .device(authority)?
                .config_sync_group(call, group)
        })
    }

    /// Previews one manual `ConfigSync` push from an explicitly named writer.
    ///
    /// # Errors
    /// Invalid topology or revision, or the problem of reading a peer.
    pub fn preview_config_sync(
        &self,
        call: &Call,
        intent: &crate::baseline::ha::GroupSync,
    ) -> Result<crate::baseline::ha::SyncPreview, Error> {
        intent.preview(|authority, group| {
            self.adaptor
                .device(authority)?
                .config_sync_group(call, group)
        })
    }

    /// Reads the selected writer's native cache headers between independent
    /// peer precondition reads. The result establishes a contiguous revision
    /// window. An exact reviewed push also requires a complete change delta.
    ///
    /// # Errors
    /// Changed peers, incomplete cache evidence, or an unqualified writer.
    pub fn preview_config_sync_cache(
        &self,
        call: &Call,
        intent: &crate::baseline::ha::GroupSync,
    ) -> Result<crate::baseline::ha::CacheStatus, Error> {
        let stale = || {
            Problem::new(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                "the exact pending revision window was not established on the selected peers",
            )
        };
        let before = self.preview_config_sync(call, intent)?;
        if !before.ready() {
            return Err(stale().into());
        }
        let appliance = self.adaptor.appliance(&intent.writer)?;
        let (writer, _) = appliance.qualify_config_sync_writer(call)?;
        let cache = writer
            .pending_cache(call, &intent.target.group)?
            .ok_or_else(|| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.qualify.capability",
                    "the ConfigSync route cannot read the group's native cache headers",
                )
            })?;
        let after = self.preview_config_sync(call, intent)?;
        if cache.group != intent.target.group
            || cache
                .window(&intent.previous, &intent.target.expected)
                .is_none()
            || !after.ready()
            || before.evidence != after.evidence
        {
            return Err(stale().into());
        }
        Ok(cache)
    }

    /// The transaction of one stage of a release.
    #[must_use]
    pub fn transaction(&self, release: &str, stage: &Stage) -> EstateTransaction {
        EstateTransaction {
            estate: self.clone(),
            release: release.into(),
            stage: stage.clone(),
            transactions: vec![],
            workload_scope: None,
            sync_groups: BTreeMap::new(),
            allocations: BTreeMap::new(),
            controlled: None,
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
    workload_scope: Option<String>,
    sync_groups: BTreeMap<String, bigip_execution::estate::SyncParticipant>,
    /// The reservations of the stage, with the objects that use them.
    allocations: BTreeMap<String, Binding>,
    controlled: Option<release::Controlled>,
}

impl EstateTransaction {
    pub(crate) fn runs_on_caller(&self) -> bool {
        self.stage
            .devices
            .iter()
            .chain(self.estate.paths.iter().map(|path| &path.dns))
            .chain(
                self.sync_groups
                    .values()
                    .flat_map(|group| group.before.peers.keys()),
            )
            .any(|authority| self.estate.adaptor.place(authority) == Place::Caller)
    }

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
        self.workload_scope = None;
        self.controlled = None;
        Ok(())
    }

    /// Drafts the native workload for each authority selected by this stage.
    ///
    /// The stage order is retained. The compiled plans may contain other
    /// authorities for later stages. This call does no I/O.
    ///
    /// # Errors
    /// The stage is empty, names an authority more than once, lacks a matching
    /// workload or device, or already has a submitted participant.
    pub fn use_workload(
        &mut self,
        workloads: &BTreeMap<String, crate::application::native::Workload>,
    ) -> Result<(), Error> {
        self.draft_workload(workloads, None)
    }

    /// Drafts a workload stage bound to a host's management connection scope.
    ///
    /// The scope is included in the journal's intent digest. Use the same
    /// scope to read or recover the stage through the draft.
    ///
    /// # Errors
    /// The stage is invalid or already has a submitted participant.
    pub fn use_scoped_workload(
        &mut self,
        workloads: &BTreeMap<String, crate::application::native::Workload>,
        scope: String,
        accept_irreversible: bool,
    ) -> Result<(), Error> {
        self.draft_workload(workloads, Some(scope))?;
        if accept_irreversible {
            for tx in &mut self.transactions {
                tx.accept_irreversible();
            }
        }
        Ok(())
    }

    /// Whether this stage is bound to an explicit management scope.
    #[must_use]
    pub fn has_workload_scope(&self) -> bool {
        self.workload_scope.is_some()
    }

    fn draft_workload(
        &mut self,
        workloads: &BTreeMap<String, crate::application::native::Workload>,
        scope: Option<String>,
    ) -> Result<(), Error> {
        if self.transactions.iter().any(|tx| tx.run.is_some()) {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.prepare.submitted",
                "the transaction was submitted already",
            )
            .into());
        }
        let mut distinct = std::collections::BTreeSet::new();
        if self.stage.devices.is_empty() || !self.stage.devices.iter().all(|a| distinct.insert(a)) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                "a native workload stage needs distinct device authorities",
            )
            .into());
        }
        for (index, authority) in self.stage.devices.iter().enumerate() {
            let bridges = workloads.get(authority).map_or(&[][..], |w| w.bridges());
            if let Some(bridge) = bridges
                .iter()
                .find(|bridge| self.stage.devices[index + 1..].contains(&bridge.authority))
            {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.estate.violations",
                    format!(
                        "{} on {authority} needs {} first: put {} before it in the stage",
                        bridge.consumer, bridge.provider, bridge.authority
                    ),
                )
                .into());
            }
        }
        let transactions = self
            .stage
            .devices
            .iter()
            .map(|authority| {
                let workload = workloads.get(authority).ok_or_else(|| {
                    Problem::new(
                        Class::Invalid,
                        "bigip.estate.violations",
                        format!("the native workload has no plan for {authority}"),
                    )
                })?;
                let device = self.estate.adaptor.device(authority)?;
                device.workload(
                    workload,
                    Some(&format!("{}/{}/{authority}", self.release, self.stage.name)),
                )
            })
            .collect::<Result<_, Error>>()?;
        self.transactions = transactions;
        self.workload_scope = scope;
        self.controlled = None;
        Ok(())
    }

    /// The journal ID of this release and stage, available before prepare.
    #[must_use]
    pub fn id(&self) -> String {
        bigip_execution::estate::EstateRecord::id_for(&self.release, &self.stage.name)
    }

    /// Copies a device draft into its participant while retaining the stage request ID.
    /// The baseline is reloaded by the estate. An approved preview still requires
    /// qualification against fresh evidence.
    ///
    /// # Errors
    /// The draft belongs to another adaptor or authority, or prepare already admitted a run.
    pub fn use_draft(&mut self, draft: &Transaction) -> Result<(), Error> {
        if draft.run.is_some() || self.transactions.iter().any(|tx| tx.run.is_some()) {
            return Err(Problem::new(
                Class::Conflict,
                "bigip.prepare.submitted",
                "the transaction was submitted already",
            )
            .into());
        }
        let authority = draft.device.authority();
        if !Arc::ptr_eq(&self.estate.adaptor.0, &draft.device.adaptor.0) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                "the participant draft belongs to another adaptor",
            )
            .into());
        }
        let tx = self
            .transactions
            .iter_mut()
            .find(|tx| tx.device.authority() == authority)
            .ok_or_else(|| {
                Problem::new(
                    Class::Invalid,
                    "bigip.estate.violations",
                    format!("{authority} has no draft in this stage"),
                )
            })?;
        draft.check_typed_intent()?;
        tx.copy_draft_from(draft);
        self.controlled = None;
        Ok(())
    }

    /// Loads each baseline, previews each device and checks the rules of the
    /// estate on each adaptor preview.
    ///
    /// # Errors
    /// `invalid` with each violation, or the problem of a load.
    pub fn preview(&mut self, call: &Call) -> Result<Vec<(String, Preview)>, Error> {
        Ok(self.preview_with_sync(call)?.participants)
    }

    /// Loads the participant previews and retains the `ConfigSync` evidence
    /// verified for the same preview call.
    /// # Errors
    /// A group disagrees, a baseline cannot be loaded or an estate rule fails.
    pub fn preview_with_sync(&mut self, call: &Call) -> Result<EstatePreview, Error> {
        let config_sync = self.preview_sync_groups(call)?;
        let mut out = Vec::new();
        let mut violations = Vec::new();
        for tx in &mut self.transactions {
            tx.load(call)?;
            let preview = tx.preview();
            for (name, rule) in &self.estate.rules {
                call.check()?;
                let decision = rule(&tx.device.authority, &preview);
                call.check()?;
                if let Err(reason) = decision {
                    violations.push(format!("{name} on {}: {reason}", tx.device.authority));
                }
            }
            out.push((tx.device.authority.clone(), preview));
        }
        self.check_shares()?;
        if !violations.is_empty() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.estate.violations",
                violations.join("; "),
            )
            .into());
        }
        Ok(EstatePreview {
            participants: out,
            config_sync,
        })
    }
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_revert_that_ended_partway_says_what_is_left() {
        let mut run: bigip_execution::RunRecord = serde_json::from_value(serde_json::json!({
            "id": "r1", "request_id": "revert-r0", "authority": "a", "digest": "",
            "edits": [], "units": [], "attempts": [], "state": "refused",
            "cause": null, "winner": null, "committed_at": null, "released": false,
        }))
        .unwrap();
        assert!(reverted_before(&run).contains("r1, was refused by the device"));

        let cause =
            "after 1 of 2 units committed: lost; not completed: apply apm profile access /P/a";
        run.done = 1;
        run.cause = Some(("bigip.commit.lost".into(), cause.into()));
        for state in [RunState::Refused, RunState::NotCommitted] {
            run.state = state;
            let text = reverted_before(&run);
            assert!(text.contains(cause) && !text.contains("refused"), "{text}");
        }
    }

    #[test]
    fn a_stop_before_the_wait_ends_it_at_once() {
        let stop = Stop::default();
        *stop.0.lock().unwrap() = true;
        stop.1.notify_all();
        let start = Instant::now();
        assert!(stopped_within(&stop, Duration::from_secs(5)));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}

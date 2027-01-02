// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A cache over a driver, for a program that can use data that is some minutes
//! old, such as a query or an agent.
//!
//! [`Cached`] takes a [`Source`] and is one, so it can stand in front of a list
//! of drivers, behind one, or in front of another cache. It keeps whole kinds,
//! single objects and lists of names, in memory. Only a call with
//! [`Call::accept_kept`] uses it, and only [`crate::load_kept`] and
//! [`Appliance::names_kept`](crate::Appliance::names_kept) make one. Every other
//! read takes that off the call, so an old answer never protects a write.
//!
//! All caches of one device share its [`Changes`]. Each write empties them all,
//! because BIG-IP also changes objects that a write does not name. While a
//! write runs or is in doubt, each read goes to the device and nothing is kept.
//!
//! The cache does not notice a change that another program makes, such as the
//! GUI, or a `ConfigSync` from a peer. Such a change shows when the answer is
//! older than [`CacheOptions::new`] permits.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bigip_call::clock::{self, Moment};
use bigip_call::{Call, Class, Problem};
use bigip_object::{FieldState, Input, Kind, ObjectRef, Observation, Value, ValueRange};

use crate::port::{ChangeSet, Outcome, Receipt, Recorder, Step, Transactions, Unit};
use crate::{Batch, DeviceIdentity, Reach, ReadPlan, Source, View, Writes, in_kinds};

/// The memory limit of a cache that sets none, in bytes.
pub const MAX_BYTES: usize = 64 << 20;

/// The longest wait between two checks of the call.
const TICK: Duration = Duration::from_millis(100);

// From 500 objects on a lab device over REST: an object in a list of virtual
// servers cost 5 ms and one of its own request 20 ms, and for a pool 0.6 ms
// and 10 ms. The time on a slower network favours the list.
/// The least number of missing objects for which a read of the whole kind can
/// replace a request for each one.
const WHOLE_FROM: usize = 8;
/// The number of objects in a list that cost as much as one request.
const WHOLE_SHARE: usize = 10;

type Clock = Arc<dyn Fn() -> Moment + Send + Sync>;

/// How old an answer can be, and how much memory the cache can use.
#[derive(Clone)]
pub struct CacheOptions {
    max_age: Duration,
    max_bytes: usize,
    clock: Option<Clock>,
}

impl std::fmt::Debug for CacheOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CacheOptions")
            .field("max_age", &self.max_age)
            .field("max_bytes", &self.max_bytes)
            .finish_non_exhaustive()
    }
}

impl CacheOptions {
    /// A cache whose answers are less than this old.
    #[must_use]
    pub fn new(max_age: Duration) -> Self {
        Self {
            max_age,
            max_bytes: MAX_BYTES,
            clock: None,
        }
    }

    /// Sets the memory limit. It is approximate. The oldest answers go first,
    /// and an answer that is larger than the limit is not kept.
    #[must_use]
    pub fn max_bytes(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }

    /// Sets the clock, for a test.
    #[doc(hidden)]
    #[must_use]
    pub fn clock(mut self, clock: impl Fn() -> Moment + Send + Sync + 'static) -> Self {
        self.clock = Some(Arc::new(clock));
        self
    }
}

/// What a cache holds now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStatus {
    /// The answers that it keeps.
    pub entries: usize,
    /// Their approximate size.
    pub bytes: usize,
    /// The answers that it gave.
    pub hits: u64,
    /// The questions that it asked the device.
    pub misses: u64,
    /// The writes that run or are in doubt. If there is one, each read goes to
    /// the device.
    pub writes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Entry {
    Kind(Kind),
    Key(ObjectRef),
    Names(Kind),
    Partition(Box<str>),
    Folder(Box<str>),
}

#[derive(Clone)]
enum Held {
    Batch(Arc<Indexed>),
    /// `None` if the driver has no read of names.
    Names(Option<Arc<Vec<ObjectRef>>>),
    Visible(bool),
    Owner(Option<Box<str>>),
}

struct Kept {
    /// When the read of it started, or the read of its oldest part.
    at: Moment,
    bytes: usize,
    held: Held,
}

#[derive(Default)]
struct State {
    entries: BTreeMap<Entry, Kept>,
    bytes: usize,
    hits: u64,
    misses: u64,
    /// The epoch of [`Changes`] that the entries belong to.
    epoch: u64,
    /// Counts [`Cached::clear`].
    cleared: u64,
    /// The entries that a thread reads now.
    filling: BTreeSet<Entry>,
    /// The source is a text or an archive, which has no list of one kind.
    text: bool,
}

impl State {
    fn empty(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    fn remove(&mut self, entry: &Entry) {
        if let Some(old) = self.entries.remove(entry) {
            self.bytes -= old.bytes;
        }
    }

    fn insert(&mut self, entry: Entry, kept: Kept, limit: usize) {
        self.remove(&entry);
        if kept.bytes > limit {
            return;
        }
        while self.bytes + kept.bytes > limit {
            let oldest = self.entries.iter().min_by_key(|(_, kept)| kept.at.steady);
            let Some(oldest) = oldest.map(|(entry, _)| entry.clone()) else {
                break;
            };
            self.remove(&oldest);
        }
        self.bytes += kept.bytes;
        self.entries.insert(entry, kept);
    }
}

/// The writes to one device. Every cache of the device compares its answers
/// with them. A clone is the same record.
#[derive(Clone, Default)]
pub struct Changes {
    /// Changes when a write starts or ends on this device or on a peer.
    epoch: Arc<AtomicU64>,
    /// The writes that run or are in doubt.
    writes: Arc<Mutex<BTreeSet<String>>>,
}

impl std::fmt::Debug for Changes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Changes")
            .field("writes", &self.writes().len())
            .finish_non_exhaustive()
    }
}

impl Changes {
    /// The record of another device that can get the changes of this one, such
    /// as a peer with automatic `ConfigSync`. A write to one empties the caches
    /// of both. A write that is in doubt on one does not stop those of the other.
    #[must_use]
    pub fn peer(&self) -> Self {
        Self {
            epoch: Arc::clone(&self.epoch),
            writes: Arc::default(),
        }
    }

    /// Starts a write that does not go through [`Self::watch`]. Until
    /// [`Self::end`] with the same name, no cache gives or keeps an answer.
    pub fn begin(&self, name: impl Into<String>) {
        let mut writes = self.writes();
        writes.insert(name.into());
        self.empty();
    }

    /// Ends [`Self::begin`].
    pub fn end(&self, name: &str) {
        let mut writes = self.writes();
        self.empty();
        writes.remove(name);
    }

    /// A write that is not in the journal, such as an upload. It ends when the
    /// guard drops.
    #[must_use]
    pub fn during(&self, what: &str) -> Ongoing {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("{what} {}", NEXT.fetch_add(1, Ordering::Relaxed));
        self.begin(name.clone());
        Ongoing {
            changes: self.clone(),
            name,
        }
    }

    /// Empties each cache, after a change that no driver of the device made.
    pub fn empty(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }

    /// The writes that run or are in doubt.
    #[must_use]
    pub fn running(&self) -> usize {
        self.writes().len()
    }

    /// The same writes, which this record then has. Use it once, around all the
    /// drivers of the device.
    #[must_use]
    pub fn watch(&self, writes: Writes) -> Writes {
        Writes {
            transactions: Arc::new(Watched {
                inner: writes.transactions,
                changes: self.clone(),
            }),
            source: writes.source,
        }
    }

    fn writes(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.writes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The epoch, or `None` while a write runs.
    fn quiet(&self) -> Option<u64> {
        let writes = self.writes();
        writes.is_empty().then(|| self.epoch.load(Ordering::SeqCst))
    }
}

/// The end of [`Changes::during`].
#[derive(Debug)]
pub struct Ongoing {
    changes: Changes,
    name: String,
}

impl Drop for Ongoing {
    fn drop(&mut self) {
        self.changes.end(&self.name);
    }
}

struct Shared {
    source: Arc<dyn Source>,
    max_age: Duration,
    max_bytes: usize,
    clock: Clock,
    changes: Changes,
    state: Mutex<State>,
    filled: Condvar,
}

/// A source that keeps what another source gave. A clone has the same cache.
#[derive(Clone)]
pub struct Cached {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Cached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cached")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

/// Gives the entry free when its read ends, also after a panic.
struct Filling<'a> {
    shared: &'a Shared,
    entry: &'a Entry,
}

impl Drop for Filling<'_> {
    fn drop(&mut self) {
        self.shared.lock().filling.remove(self.entry);
        self.shared.filled.notify_all();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state without answers from before a write, and its epoch. The epoch
    /// is `None` while a write runs: the cache then gives and keeps nothing.
    fn state(&self) -> (MutexGuard<'_, State>, Option<u64>) {
        let mut state = self.lock();
        let epoch = self.changes.quiet();
        if epoch != Some(state.epoch) {
            state.empty();
            state.epoch = epoch.unwrap_or(state.epoch);
        }
        (state, epoch)
    }
}

/// The answers that one call can use.
#[derive(Clone, Copy)]
struct Limit {
    start: Moment,
    age: Duration,
}

impl Limit {
    fn permits(self, kept: &Kept, now: Moment) -> bool {
        // A read that another thread started after this call is always new.
        kept.at
            .age_at(now)
            .is_some_and(|age| age < self.age || kept.at.steady > self.start.steady)
    }
}

impl Cached {
    /// A cache over a source. `changes` is the record of the device, which
    /// also has its writes.
    #[must_use]
    pub fn new(source: Arc<dyn Source>, options: CacheOptions, changes: &Changes) -> Self {
        Self {
            shared: Arc::new(Shared {
                source,
                max_age: options.max_age,
                max_bytes: options.max_bytes,
                clock: options.clock.unwrap_or_else(|| Arc::new(Moment::now)),
                changes: changes.clone(),
                state: Mutex::default(),
                filled: Condvar::new(),
            }),
        }
    }

    /// Removes each answer of this cache only. [`Changes::empty`] does it for
    /// all caches of the device.
    pub fn clear(&self) {
        let mut state = self.shared.lock();
        state.empty();
        state.cleared += 1;
    }

    /// What the cache holds now.
    #[must_use]
    pub fn status(&self) -> CacheStatus {
        let (state, _) = self.shared.state();
        CacheStatus {
            entries: state.entries.len(),
            bytes: state.bytes,
            hits: state.hits,
            misses: state.misses,
            writes: self.shared.changes.running(),
        }
    }

    fn now(&self) -> Moment {
        (self.shared.clock)()
    }

    /// What a call can use, or `None` for a call that goes past the cache.
    fn limit(&self, call: &Call) -> Option<Limit> {
        Some(Limit {
            age: call.accepts_kept()?.min(self.shared.max_age),
            start: self.now(),
        })
    }

    /// Asks the source, which can be a cache too, and gives the time of its
    /// oldest answer.
    fn ask<T>(
        &self,
        call: &Call,
        limit: Limit,
        work: impl FnOnce(&Call, &dyn Source) -> Result<T, Problem>,
    ) -> Result<(T, Moment), Problem> {
        let start = self.now();
        let inner = call.accept_kept(limit.age);
        let answer = work(&inner, self.shared.source.as_ref())?;
        let oldest = inner.oldest_answer();
        let at = oldest.map_or(start, |oldest| oldest.earlier(start));
        call.answered_from(at);
        Ok((answer, at))
    }

    /// Gives the kept answer, or reads it. One thread reads an entry, and the
    /// others wait for it. `work` tells if its answer can be kept.
    fn fill(
        &self,
        call: &Call,
        limit: Limit,
        entry: &Entry,
        work: impl FnOnce(&Call, &dyn Source) -> Result<(Held, bool), Problem>,
    ) -> Result<Held, Problem> {
        let shared = &*self.shared;
        let from = loop {
            call.check()?;
            let (mut state, epoch) = shared.state();
            let Some(epoch) = epoch else {
                state.misses += 1;
                drop(state);
                return self.ask(call, limit, work).map(|((held, _), _)| held);
            };
            let now = self.now();
            let kept = state.entries.get(entry);
            if let Some(kept) = kept.filter(|kept| limit.permits(kept, now)) {
                let held = kept.held.clone();
                call.answered_from(kept.at);
                state.hits += 1;
                return Ok(held);
            }
            if state.filling.insert(entry.clone()) {
                state.misses += 1;
                break (epoch, state.cleared);
            }
            if !clock::can_wait() {
                return Err(clock::no_wait());
            }
            let wait = call.remaining().map_or(TICK, |left| left.min(TICK));
            drop(shared.filled.wait_timeout(state, wait));
        };
        let _filling = Filling { shared, entry };
        let ((held, keep), at) = self.ask(call, limit, work)?;
        if keep {
            self.keep(entry.clone(), held.clone(), at, from);
        }
        Ok(held)
    }

    /// Keeps an answer, unless the cache was emptied after its read started.
    fn keep(&self, entry: Entry, held: Held, at: Moment, from: (u64, u64)) {
        let bytes = size(&entry, &held);
        let (mut state, epoch) = self.shared.state();
        if epoch.map(|epoch| (epoch, state.cleared)) == Some(from) {
            state.insert(entry, Kept { at, bytes, held }, self.shared.max_bytes);
        }
    }

    fn whole(&self, call: &Call, limit: Limit, kind: &Kind) -> Result<Arc<Indexed>, Problem> {
        let held = self.fill(call, limit, &Entry::Kind(kind.clone()), |call, source| {
            let plan = ReadPlan {
                kinds: BTreeSet::from([kind.clone()]),
                ..ReadPlan::default()
            };
            let mut batch = crate::read_settled(call, source, &plan)?;
            let unread = &batch.joined.unread;
            let all = unread.names.is_empty()
                && unread.kinds.is_empty()
                && batch.joined.failed.is_empty();
            let keep = batch.reach == Reach::Kinds && all && seal_batch(&mut batch);
            Ok((Held::Batch(Arc::new(Indexed::new(batch))), keep))
        })?;
        let Held::Batch(batch) = held else {
            unreachable!("an entry of a kind holds a batch")
        };
        if batch.batch.reach != Reach::Kinds {
            self.shared.lock().text = true;
        }
        Ok(batch)
    }

    fn kept(&self, call: &Call, limit: Limit, key: &ObjectRef) -> Option<Batch> {
        let (mut state, epoch) = self.shared.state();
        epoch?;
        let (batch, at) = find(&state, key, limit, self.now())?;
        state.hits += 1;
        drop(state);
        call.answered_from(at);
        batch.only(key)
    }

    /// True if a read of the whole kind costs less than a request for each of
    /// these objects.
    fn whole_is_cheaper(&self, limit: Limit, kind: &Kind, missing: usize) -> bool {
        if missing < WHOLE_FROM || !is_plain(kind) {
            return false;
        }
        let (state, _) = self.shared.state();
        let now = self.now();
        state
            .entries
            .get(&Entry::Names(kind.clone()))
            .filter(|kept| limit.permits(kept, now))
            .is_some_and(|kept| match &kept.held {
                Held::Names(Some(names)) => missing * WHOLE_SHARE >= names.len(),
                _ => false,
            })
    }

    /// Reads objects by name, and keeps each one.
    fn read_keys(
        &self,
        call: &Call,
        limit: Limit,
        names: Vec<ObjectRef>,
    ) -> Result<Batch, Problem> {
        let from = {
            let (mut state, epoch) = self.shared.state();
            state.misses += 1;
            epoch.map(|epoch| (epoch, state.cleared))
        };
        let plan = ReadPlan {
            names,
            ..ReadPlan::default()
        };
        let read = |call: &Call, source: &dyn Source| crate::read_settled(call, source, &plan);
        let (mut batch, at) = self.ask(call, limit, read)?;
        if batch.reach != Reach::Kinds {
            self.shared.lock().text = true;
            return Ok(batch);
        }
        let Some(from) = from.filter(|_| seal_batch(&mut batch)) else {
            return Ok(batch);
        };
        let all = Indexed::new(batch);
        for key in &plan.names {
            let joined = &all.batch.joined;
            if joined.unread.names.contains_key(key) || joined.failed.contains_key(key) {
                continue;
            }
            if let Some(one) = all.only(key) {
                let held = Held::Batch(Arc::new(Indexed::new(one)));
                self.keep(Entry::Key(key.clone()), held, at, from);
            }
        }
        Ok(all.batch)
    }
}

/// The newest answer that has the object, and when its read started.
fn find(
    state: &State,
    key: &ObjectRef,
    limit: Limit,
    now: Moment,
) -> Option<(Arc<Indexed>, Moment)> {
    let own = state.entries.get(&Entry::Key(key.clone()));
    let lists = state.entries.iter().filter_map(|(entry, kept)| {
        let Entry::Kind(kind) = entry else {
            return None;
        };
        let covers = *kind == key.kind || in_kinds(&BTreeSet::from([kind.clone()]), &key.kind);
        (covers && is_plain(&key.kind)).then_some(kept)
    });
    own.into_iter()
        .chain(lists)
        .filter(|kept| limit.permits(kept, now))
        .filter_map(|kept| match &kept.held {
            Held::Batch(batch) if batch.has(key) => Some((Arc::clone(batch), kept.at)),
            _ => None,
        })
        .max_by_key(|(_, at)| at.steady)
}

impl Source for Cached {
    fn read(&self, call: &Call, plan: &ReadPlan) -> Result<Batch, Problem> {
        let source = self.shared.source.as_ref();
        let limit = match self.limit(call) {
            Some(limit) if !plan.last => limit,
            _ => return source.read(call, plan),
        };
        let through = || crate::read_settled(call, source, plan);
        let all = plan.names.iter().map(|key| &key.kind).chain(&plan.kinds);
        if self.shared.lock().text || !all.clone().all(is_kept) {
            return through();
        }
        let mut lists = Vec::new();
        for kind in &plan.kinds {
            let list = self.whole(call, limit, kind)?;
            if list.batch.reach != Reach::Kinds {
                return through();
            }
            lists.push(list);
        }
        let mut answer = Answer::default();
        let mut missing: BTreeMap<&Kind, Vec<&ObjectRef>> = BTreeMap::new();
        for key in &plan.names {
            match self.kept(call, limit, key) {
                Some(one) => answer.add(one),
                None => missing.entry(&key.kind).or_default().push(key),
            }
        }
        let mut names = Vec::new();
        for (kind, mut keys) in missing {
            if self.whole_is_cheaper(limit, kind, keys.len()) {
                match self.whole(call, limit, kind) {
                    Ok(list) => keys.retain(|key| match list.only(key) {
                        Some(one) => {
                            answer.add(one);
                            false
                        }
                        None => true,
                    }),
                    Err(problem)
                        if matches!(
                            problem.class,
                            Class::Cancelled | Class::Deadline | Class::Integrity
                        ) =>
                    {
                        return Err(problem);
                    }
                    // An account can have a right to one object and not to the list.
                    Err(_) => {}
                }
            }
            names.extend(keys.into_iter().cloned());
        }
        if !names.is_empty() {
            let batch = self.read_keys(call, limit, names)?;
            if batch.reach != Reach::Kinds {
                return through();
            }
            answer.add(batch);
        }
        for list in lists {
            answer.add(list.batch.clone());
        }
        match answer.batch {
            Some(batch) => Ok(batch),
            None => through(),
        }
    }

    fn settled(&self) -> bool {
        true
    }

    fn names(&self, call: &Call, kind: &Kind) -> Result<Option<Vec<ObjectRef>>, Problem> {
        let limit = match self.limit(call) {
            Some(limit) if is_kept(kind) && !self.shared.lock().text => limit,
            _ => return self.shared.source.names(call, kind),
        };
        let listed = {
            let (state, _) = self.shared.state();
            let list = state.entries.get(&Entry::Kind(kind.clone()));
            let now = self.now();
            list.is_some_and(|kept| limit.permits(kept, now))
        };
        if !listed {
            let entry = Entry::Names(kind.clone());
            let held = self.fill(call, limit, &entry, |call, source| {
                let names = source.names(call, kind)?.map(Arc::new);
                Ok((Held::Names(names), true))
            })?;
            if let Held::Names(Some(names)) = held {
                return Ok(Some(names.to_vec()));
            }
        }
        let list = self.whole(call, limit, kind)?;
        crate::names_in(&list.batch, kind).map(Some)
    }

    fn sees_partition(&self, call: &Call, partition: &str) -> Result<bool, Problem> {
        let Some(limit) = self.limit(call) else {
            return self.shared.source.sees_partition(call, partition);
        };
        let entry = Entry::Partition(partition.into());
        let held = self.fill(call, limit, &entry, |call, source| {
            let visible = source.sees_partition(call, partition)?;
            Ok((Held::Visible(visible), true))
        })?;
        Ok(matches!(held, Held::Visible(true)))
    }

    fn as3_partition_owner(&self, call: &Call, partition: &str) -> Result<Option<bool>, Problem> {
        self.shared
            .source
            .as3_partition_owner(&call.fresh(), partition)
    }

    fn folder_owner(&self, call: &Call, folder: &str) -> Result<Option<Box<str>>, Problem> {
        let Some(limit) = self.limit(call) else {
            return self.shared.source.folder_owner(call, folder);
        };
        let entry = Entry::Folder(folder.into());
        let held = self.fill(call, limit, &entry, |call, source| {
            let owner = source.folder_owner(call, folder)?;
            Ok((Held::Owner(owner), true))
        })?;
        Ok(match held {
            Held::Owner(owner) => owner,
            _ => None,
        })
    }

    // The rest is state of the running device, or evidence for a write.
    fn identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        self.shared.source.identity(call)
    }

    fn hardware(&self, call: &Call) -> Result<Option<String>, Problem> {
        self.shared.source.hardware(call)
    }

    fn baseline_readiness(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::Readiness>, Problem> {
        self.shared.source.baseline_readiness(call)
    }

    fn own_fields(
        &self,
        call: &Call,
        key: &ObjectRef,
    ) -> Result<Option<BTreeSet<Box<str>>>, Problem> {
        self.shared.source.own_fields(call, key)
    }

    fn service_states(
        &self,
        call: &Call,
        services: &[crate::baseline::services::Service],
    ) -> Result<Option<crate::baseline::services::Report>, Problem> {
        self.shared.source.service_states(call, services)
    }

    fn license_status(
        &self,
        call: &Call,
    ) -> Result<Option<crate::baseline::LicenseStatus>, Problem> {
        self.shared.source.license_status(call)
    }

    fn config_sync_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::GroupStatus>, Problem> {
        self.shared.source.config_sync_group(call, group)
    }

    fn waf_sync_groups(&self, call: &Call) -> Result<Option<BTreeSet<String>>, Problem> {
        self.shared.source.waf_sync_groups(call)
    }

    fn traffic_group(
        &self,
        call: &Call,
        group: &str,
    ) -> Result<Option<crate::baseline::ha::TrafficStatus>, Problem> {
        self.shared.source.traffic_group(call, group)
    }

    fn persistence_count(
        &self,
        call: &Call,
        query: &crate::stats::persistence::PersistenceQuery,
    ) -> Result<Option<crate::stats::persistence::PersistenceCount>, Problem> {
        self.shared.source.persistence_count(call, query)
    }

    fn config_sync_writer(&self) -> Option<&dyn crate::baseline::ha::GroupWriter> {
        self.shared.source.config_sync_writer()
    }

    fn onboarding(&self) -> Option<&dyn crate::baseline::onboarding::OnboardingSource> {
        self.shared.source.onboarding()
    }

    fn read_statistics(
        &self,
        call: &Call,
        view: &View,
        kind: &Kind,
    ) -> Result<Option<crate::stats::Joined>, Problem> {
        self.shared.source.read_statistics(call, view, kind)
    }
}

/// Writes that [`Changes`] knows.
struct Watched {
    inner: Arc<dyn Transactions>,
    changes: Changes,
}

/// Ends a write when it returns, also after a panic.
struct Running<'a> {
    changes: &'a Changes,
    name: &'a str,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.changes.end(self.name);
    }
}

impl Watched {
    /// Runs a write that has its result when it returns.
    fn during<T>(&self, step: &str, work: impl FnOnce() -> T) -> T {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{step} {next}");
        self.changes.begin(name.clone());
        let _running = Running {
            changes: &self.changes,
            name: &name,
        };
        work()
    }

    /// Only the outcome of an attempt ends its doubt. The end of another run of
    /// the same object proves nothing about it.
    fn outcome(&self, attempt: &str, outcome: Outcome) -> Outcome {
        if matches!(outcome, Outcome::InDoubt { .. }) {
            self.changes.begin(attempt);
        } else {
            self.changes.end(attempt);
        }
        outcome
    }
}

impl Transactions for Watched {
    fn units(&self, change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
        self.inner.units(change)
    }

    fn arrange(
        &self,
        baselines: &BTreeMap<ObjectRef, Observation>,
        change: &ChangeSet,
        choices: &crate::cycle::Choices,
    ) -> Result<Vec<Unit>, Problem> {
        self.inner.arrange(baselines, change, choices)
    }

    fn owns(&self, unit: &Unit) -> bool {
        self.inner.owns(unit)
    }

    fn driver_name(&self, unit: &Unit) -> Option<String> {
        self.inner.driver_name(unit)
    }

    fn drivers(&self) -> Vec<String> {
        self.inner.drivers()
    }

    fn engines(&self) -> bool {
        self.inner.engines()
    }

    fn shell(&self) -> bool {
        self.inner.shell()
    }

    fn tmsh(&self) -> bool {
        self.inner.tmsh()
    }

    fn carries_secrets(&self) -> Result<(), Problem> {
        self.inner.carries_secrets()
    }

    fn carries_secrets_for(&self, unit: &Unit) -> Result<(), Problem> {
        self.inner.carries_secrets_for(unit)
    }

    fn lock(
        &self,
        call: &Call,
        op: crate::lock::LockOp<'_>,
        key: &ObjectRef,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        self.during("lock", || self.inner.lock(call, op, key, token, expiry))
    }

    fn renew(&self, call: &Call, key: &ObjectRef, token: &str, expiry: u64) -> Result<(), Problem> {
        self.during("renew", || self.inner.renew(call, key, token, expiry))
    }

    fn steal(
        &self,
        call: &Call,
        key: &ObjectRef,
        old: &str,
        token: &str,
        expiry: u64,
    ) -> Result<(), Problem> {
        self.during("steal", || self.inner.steal(call, key, old, token, expiry))
    }

    fn unlock(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<(), Problem> {
        self.during("unlock", || self.inner.unlock(call, key, token))
    }

    fn holds(&self, call: &Call, key: &ObjectRef, token: &str) -> Result<bool, Problem> {
        self.inner.holds(call, key, token)
    }

    fn holder(&self, call: &Call, key: &ObjectRef) -> Result<Option<crate::lock::Holder>, Problem> {
        self.inner.holder(call, key)
    }

    fn release_steps(&self, held: &[(ObjectRef, String)]) -> Result<Vec<Step>, Problem> {
        self.inner.release_steps(held)
    }

    fn release_steps_for(
        &self,
        unit: &Unit,
        held: &[(ObjectRef, String)],
    ) -> Result<Vec<Step>, Problem> {
        self.inner.release_steps_for(unit, held)
    }

    fn compare_tenant(
        &self,
        call: &Call,
        key: &ObjectRef,
        action: &bigip_planner::as3::Action,
    ) -> Result<bigip_planner::as3::Review, Problem> {
        self.during("compare", || self.inner.compare_tenant(call, key, action))
    }

    #[cfg(feature = "document-types")]
    fn render_fast(
        &self,
        call: &Call,
        request: &bigip_application::fast::deployment::RenderRequest,
    ) -> Result<bigip_application::fast::deployment::Rendered, Problem> {
        self.inner.render_fast(call, request)
    }

    fn tidy(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: &Receipt,
        outcome: &Outcome,
    ) -> Option<Receipt> {
        self.inner.tidy(call, unit, attempt, receipt, outcome)
    }

    fn stage(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.during("stage", || self.inner.stage(call, unit))
    }

    fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        self.changes.begin(attempt);
        let outcome = self.inner.submit(call, unit, run, attempt, recorder);
        self.outcome(attempt, outcome)
    }

    fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        run: &str,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let outcome = self.inner.resolve(call, unit, run, attempt, receipt);
        self.outcome(attempt, outcome)
    }

    fn revoke(&self, call: &Call, unit: &Unit, receipt: Option<&Receipt>) -> Result<(), Problem> {
        self.during("revoke", || self.inner.revoke(call, unit, receipt))
    }

    fn release(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.during("release", || self.inner.release(call, unit))
    }

    fn unstage(&self, call: &Call, unit: &Unit) -> Result<(), Problem> {
        self.during("unstage", || self.inner.unstage(call, unit))
    }

    fn fence_epoch(&self, call: &Call, key: &ObjectRef) -> Result<Option<u64>, Problem> {
        self.inner.fence_epoch(call, key)
    }
}

/// True for a kind of configuration. The others are evidence for one step of a
/// device or an engine, or can show a private key.
fn is_kept(kind: &Kind) -> bool {
    use bigip_planner::baseline;
    let path = kind.path();
    let step = matches!(
        path.as_str(),
        baseline::PROVISION
            | baseline::software::KIND
            | baseline::software_boot::KIND
            | baseline::network::KIND
            | baseline::first_contact::KIND
    );
    !step
        && path != "sys/crypto/key"
        && !baseline::step::is_step(kind)
        && !crate::codec::is_runtime(kind)
        && !crate::codec::is_service_kind(kind)
        && !crate::codec::iapps::is_iapp_kind(kind)
        && !crate::codec::zonerunner::is_zonerunner(kind)
        && !crate::codec::tmui::is_tmui(kind)
}

/// True for a kind whose list gives the same facts as a read of one object.
pub(crate) fn is_plain(kind: &Kind) -> bool {
    is_kept(kind) && !crate::codec::asm::is_waf(kind)
}

/// A batch, with the place of each object.
struct Indexed {
    batch: Batch,
    inputs: BTreeMap<ObjectRef, Vec<usize>>,
    absent: BTreeSet<ObjectRef>,
    others: Vec<Indexed>,
}

impl Indexed {
    fn new(batch: Batch) -> Self {
        let mut inputs: BTreeMap<ObjectRef, Vec<usize>> = BTreeMap::new();
        for (place, native) in batch.inputs.iter().enumerate() {
            inputs.entry(object(&native.input)).or_default().push(place);
        }
        Self {
            absent: batch.absent.iter().cloned().collect(),
            others: batch.joined.others.iter().cloned().map(Self::new).collect(),
            inputs,
            batch,
        }
    }

    fn has(&self, key: &ObjectRef) -> bool {
        self.inputs.contains_key(key) || self.absent.contains(key)
    }

    /// The part of the batch for one object, if it has the object.
    fn only(&self, key: &ObjectRef) -> Option<Batch> {
        fn one<V: Clone>(map: &BTreeMap<ObjectRef, V>, key: &ObjectRef) -> BTreeMap<ObjectRef, V> {
            let value = map.get(key).cloned();
            value
                .map(|value| (key.clone(), value))
                .into_iter()
                .collect()
        }
        if !self.has(key) {
            return None;
        }
        let from = &self.batch;
        let places = self.inputs.get(key).into_iter().flatten();
        Some(Batch {
            inputs: places.map(|place| from.inputs[*place].clone()).collect(),
            absent: self.absent.get(key).cloned().into_iter().collect(),
            epochs: one(&from.epochs, key),
            source: from.source.clone(),
            complete: from.complete,
            supplied: from.supplied,
            reach: from.reach,
            activations: one(&from.activations, key),
            joined: crate::Joined {
                fields: one(&from.joined.fields, key),
                others: self.others.iter().filter_map(|o| o.only(key)).collect(),
                failed: one(&from.joined.failed, key),
                objects: one(&from.joined.objects, key),
                unread: crate::Unread::default(),
            },
        })
    }
}

fn object(input: &Input) -> ObjectRef {
    ObjectRef::new(
        input.kind.clone(),
        input.name.as_deref().unwrap_or_default(),
    )
}

/// One batch from answers of different ages. The first answer that has an
/// object gives it, so an object never shows two times with two values.
#[derive(Default)]
struct Answer {
    batch: Option<Batch>,
    seen: HashSet<(Kind, Option<Box<str>>)>,
}

impl Answer {
    fn add(&mut self, mut next: Batch) {
        let name = |native: &crate::Native| (native.input.kind.clone(), native.input.name.clone());
        next.inputs.retain(|n| !self.seen.contains(&name(n)));
        self.seen.extend(next.inputs.iter().map(name));
        let Some(batch) = &mut self.batch else {
            self.batch = Some(next);
            return;
        };
        let has = |key: &ObjectRef| {
            self.seen
                .contains(&(key.kind.clone(), key.name.clone().filter(|n| !n.is_empty())))
        };
        next.absent.retain(|key| !has(key));
        batch.absent.retain(|key| !has(key));
        add(batch, next);
    }
}

fn add(batch: &mut Batch, next: Batch) {
    if next.source != batch.source {
        let given = next.inputs.iter().map(|native| object(&native.input));
        for key in given.chain(next.absent.iter().cloned()) {
            let objects = &mut batch.joined.objects;
            objects.entry(key).or_insert_with(|| next.source.clone());
        }
    }
    batch.inputs.extend(next.inputs);
    batch.absent.extend(next.absent);
    batch.epochs.extend(next.epochs);
    batch.activations.extend(next.activations);
    batch.complete &= next.complete;
    batch.supplied &= next.supplied;
    let joined = &mut batch.joined;
    joined.fields.extend(next.joined.fields);
    joined.failed.extend(next.joined.failed);
    joined.objects.extend(next.joined.objects);
    joined.unread.names.extend(next.joined.unread.names);
    joined.unread.kinds.extend(next.joined.unread.kinds);
    for other in next.joined.others {
        match joined.others.iter_mut().find(|o| o.source == other.source) {
            Some(same) => add(same, other),
            None => joined.others.push(other),
        }
    }
}

/// Replaces each secret with what the view shows of it. False if a text that
/// the catalogue does not describe can still hold one.
fn seal_batch(batch: &mut Batch) -> bool {
    let mut all = true;
    for native in &mut batch.inputs {
        all &= seal(&mut native.input);
    }
    for other in &mut batch.joined.others {
        all &= seal_batch(other);
    }
    all
}

fn seal(input: &mut Input) -> bool {
    let range = input.words.get(bigip_planner::variables::RANGE);
    let range = range.map(|text| ValueRange::read(text));
    let (kind, name) = (input.kind.clone(), input.name.clone().unwrap_or_default());
    let secret =
        |field: &str| bigip_planner::variables::is_secret_of(&kind, &name, range.as_ref(), field);
    if bigip_planner::variables::is_variable(&kind) {
        // This text shows that a variable has no value.
        let words = input.words.iter_mut();
        words
            .filter(|(name, text)| secret(name) && ***text != *"<null>")
            .for_each(|(_, text)| seal_text(text));
        return input.unread.is_empty() && input.lists.is_empty();
    }
    for (_, text) in input.words.iter_mut().filter(|(name, _)| secret(name)) {
        seal_text(text);
    }
    for (_, texts) in input.lists.iter_mut().filter(|(name, _)| secret(name)) {
        texts.iter_mut().for_each(seal_text);
    }
    let known = crate::schema().get(&input.kind);
    let described = |name: &str| known.is_some_and(|known| known.get(name).is_some());
    let lists = input.lists.iter().filter(|(name, _)| !secret(name));
    let clean = lists
        .flat_map(|(name, texts)| texts.iter().map(move |text| (described(name), text)))
        .chain(input.words.values().map(|text| (true, text)))
        .chain(input.unread.iter().map(|text| (false, text)))
        .all(|(described, text)| {
            !text.contains("$M$") && (described || !names_a_secret(&kind.path(), text))
        });
    let parts = input.parts.iter_mut();
    parts.fold(clean, |all, part| seal(part) && all)
}

fn seal_text(text: &mut Box<str>) {
    let state = FieldState::explicit(Value::Text(text.clone()));
    if let FieldState::Opaque(shown) = crate::sealed(&state) {
        *text = shown;
    }
}

/// True for a text with a secret field that has a value, such as
/// `password hunter2` or `{"password":"hunter2"}`.
fn names_a_secret(kind: &str, text: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    let words: Vec<&str> = text.split(|c| !word(c)).filter(|w| !w.is_empty()).collect();
    words.windows(2).any(|pair| {
        bigip_call::secret::is_secret(kind, pair[0]) && !matches!(pair[1], "none" | "null")
    })
}

/// The approximate size of an entry in memory.
fn size(entry: &Entry, held: &Held) -> usize {
    const EACH: usize = 64;
    fn input(one: &Input) -> usize {
        let words = one.words.iter().map(|(k, v)| EACH + k.len() + v.len());
        let lists = one
            .lists
            .iter()
            .map(|(k, all)| EACH + k.len() + all.iter().map(|v| EACH / 2 + v.len()).sum::<usize>());
        let names = one.code_names.iter().flatten();
        EACH * 4
            + one.name.as_ref().map_or(0, |name| name.len())
            + words.chain(lists).sum::<usize>()
            + one.code.as_ref().map_or(0, |code| code.len())
            + one.unread.iter().map(|v| EACH / 2 + v.len()).sum::<usize>()
            + names.map(|n| EACH + n.name.len()).sum::<usize>()
            + one.not_given.iter().map(|v| EACH + v.len()).sum::<usize>()
            + one.parts.iter().map(input).sum::<usize>()
    }
    fn batch(one: &Batch) -> usize {
        // Two for the batch and its index, which has each name again.
        let inputs = one.inputs.iter().map(|n| EACH * 2 + input(&n.input));
        let absent = one.absent.len() * EACH * 4;
        inputs.sum::<usize>() + absent + one.joined.others.iter().map(batch).sum::<usize>() * 2
    }
    let key = |key: &ObjectRef| EACH + key.name.as_ref().map_or(0, |name| name.len());
    let entry = match entry {
        Entry::Kind(kind) | Entry::Names(kind) => kind.as_str().len(),
        Entry::Key(one) => key(one),
        Entry::Partition(name) | Entry::Folder(name) => name.len(),
    };
    let held = match held {
        Held::Batch(one) => batch(&one.batch),
        Held::Names(names) => names.iter().flat_map(|names| names.iter()).map(key).sum(),
        Held::Visible(_) => 0,
        Held::Owner(owner) => owner.as_ref().map_or(0, |owner| owner.len()),
    };
    EACH + entry + held
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The functions of a trait, from its text.
    fn functions<'t>(text: &'t str, start: &str) -> BTreeSet<&'t str> {
        let body = text.split_once(start).expect("the start is there").1;
        let body = body.split("\n}\n").next().unwrap_or_default();
        let lines = body.lines().filter_map(|line| line.strip_prefix("    fn "));
        lines
            .filter_map(|line| line.split(['(', '<']).next())
            .collect()
    }

    /// A default of the trait would hide the function of the driver.
    #[test]
    fn each_shim_has_each_function_of_a_driver() {
        let sources = (include_str!("lib.rs"), "Source");
        let writes = (include_str!("port.rs"), "Transactions");
        let (cache, ordered) = (include_str!("cache.rs"), include_str!("ordered.rs"));
        let leaf = include_str!("leaf.rs");
        for ((text, of), own, shim) in [
            (sources, cache, "Cached"),
            (writes, cache, "Watched"),
            (sources, ordered, "Ordered"),
            (writes, ordered, "Ordered"),
            (sources, leaf, "NamedSource"),
            (writes, leaf, "NamedWrites"),
        ] {
            let wanted = functions(text, &format!("pub trait {of}: Send + Sync {{"));
            assert!(wanted.len() > 10, "{of}: {wanted:?}");
            let mut has = functions(own, &format!("impl {of} for {shim} {{"));
            if (of, shim) == ("Transactions", "Ordered") {
                // The first three go through `lock`. A list is not one codec.
                has.extend(["renew", "steal", "unlock", "tmsh"]);
            }
            assert_eq!(wanted, has, "{of} for {shim}");
        }
    }

    #[test]
    fn a_secret_is_sealed_or_the_answer_is_not_kept() {
        let mut input = Input::new("auth/radius-server", "/Common/r");
        input.words.insert("secret".into(), "$M$ab$c2VjcmV0".into());
        assert!(seal(&mut input));
        let shown = input.words["secret"].clone();
        assert!(shown.starts_with(crate::ENCRYPTED), "{shown}");
        assert!(seal(&mut input));
        assert_eq!(
            input.words["secret"], shown,
            "a second seal changes nothing"
        );
        input.words.insert("secret".into(), "hunter2".into());
        assert!(seal(&mut input));
        assert_eq!(&*input.words["secret"], crate::CLEAR);

        let mut input = Input::new("sys/db", "proxy.password");
        input.words.insert("value".into(), "hunter2".into());
        input.words.insert("default-value".into(), "<null>".into());
        input.words.insert("value-range".into(), "string".into());
        assert!(seal(&mut input));
        assert_eq!(&*input.words["value"], crate::CLEAR);
        assert_eq!(&*input.words["default-value"], "<null>");

        for (text, kept) in [
            ("password hunter2", false),
            ("{\"user\":\"a\",\"password\":\"hunter2\"}", false),
            ("other $M$ab$c2VjcmV0", false),
            ("password none", true),
            ("description plain", true),
        ] {
            let mut input = Input::new("ltm/pool", "/Common/p");
            input.unread.push(text.into());
            assert_eq!(seal(&mut input), kept, "{text}");
        }
    }
}

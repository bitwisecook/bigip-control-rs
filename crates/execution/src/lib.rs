// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Admission, the durable store, attempts and runs.
//!
//! A run is admitted with its request ID before any effect. Each attempt is
//! recorded before the codec sends anything, and each receipt as soon as the
//! codec has it. Execution runs each attempt through the
//! [`Transactions`] of the adaptor, so it
//! never names a driver.

pub mod allocation;
mod claim;
mod closing;
pub mod config_sync;
mod created_claims;
mod deferred_switch;
mod writer;
pub use deferred_switch::has_deferred_group_route;
pub mod estate;
mod gate;
mod identity_gate;
mod journal_gate;
#[cfg(unix)]
mod journal_scope;
mod prepare;

pub use claim::{
    Claim, Creation, changed_partitions, claim_changed, claim_id, claimed_by_other, claims_against,
    claims_inside, no_claims, owned_object,
};
pub use closing::{InQuestion, RunClosure, RunReview};
pub use created_claims::unclaimable;
pub use gate::{Gate, PARALLEL, Pass};
use prepare::arrange_request;
pub use prepare::{DraftLeft, LOCK_SECONDS, LockRecord, LockState, arrange};
pub use writer::{LastWriter, Unproven, last_writer};

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bigip_adaptor::audit::{Audit, Verdict};
use bigip_adaptor::port::{Outcome, Proof, Receipt, Recorder, Transactions, Unit};
use bigip_adaptor::{Appliance, CreationClaims, Preview};
use bigip_call::{Call, Class, Delivery, Problem, RunRef};
use bigip_object::ObjectRef;
use bigip_planner::{Change, Classification, Desired, Edit, FieldPath, Proposed};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

/// How long a native transaction can still commit after it was built: the
/// execution limit of a REST transaction.
pub const LATE_COMMIT: Duration = Duration::from_secs(300);

/// One attempt, as the store keeps it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AttemptRecord {
    /// Its ID.
    pub id: String,
    /// The unit, in its stored form.
    pub unit: Json,
    /// The receipt, once the codec has one.
    pub receipt: Option<Json>,
    /// True once execution revoked it.
    pub revoked: bool,
    /// The index of its unit in the run: an apply cycle runs several units
    /// in order.
    #[serde(default)]
    pub index: usize,
}

/// The state of a run.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RunState {
    /// Admitted; no attempt has a final result.
    Admitted,
    /// An effect was possibly applied.
    InDoubt,
    /// An attempt of this run committed.
    Committed,
    /// The desired state is there, but this run did not make it.
    Satisfied,
    /// Nothing took effect.
    NotCommitted,
    /// The device refused the change.
    Refused,
    /// An attempt of a different run won.
    LostRace,
    /// The program stopped it before an effect.
    Stopped,
    /// Every unit before the switch committed, and the run holds its locks
    /// until the program goes on or stops.
    Prepared,
}

impl RunState {
    /// True for a state that does not change again.
    #[must_use]
    pub fn is_final(self) -> bool {
        !matches!(self, Self::Admitted | Self::InDoubt | Self::Prepared)
    }
}

/// One run, as the store keeps it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RunRecord {
    /// The run ID.
    pub id: String,
    /// The request ID of the program.
    pub request_id: String,
    /// The estate whose durable decision authorizes this deferred direct switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deferred_estate: Option<String>,
    /// The authority.
    pub authority: String,
    /// The owner that this transaction represents, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The owner and edits that the typed entry point supplied, if it bound them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed_intent: Option<String>,
    /// Authorised creation or release of workload claims.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation_claims: Option<CreationClaims>,
    /// An exact native review included fence names and verified ownership.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact_fences: bool,
    /// The digest of the approved preview.
    pub digest: String,
    /// The approved edits: key, path and value.
    pub edits: Vec<Json>,
    /// The approved units.
    pub units: Vec<Json>,
    /// The attempts, in order.
    pub attempts: Vec<AttemptRecord>,
    /// The state.
    pub state: RunState,
    /// The code and message of the cause of a final state that is not a
    /// commit.
    pub cause: Option<(String, String)>,
    /// The class of the cause. A run of an older version has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause_class: Option<String>,
    /// The message ID of the device in the cause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// The winning attempt.
    pub winner: Option<String>,
    /// Seconds since 1970 of the last commit of a unit, for the release of
    /// fences.
    pub committed_at: Option<u64>,
    /// True once the fences of the run were removed.
    pub released: bool,
    /// The digest of the object in the readback after the commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readback: Option<String>,
    /// The places that the device gave to new entries, where they are not
    /// the places that the run sent, and the parts that it added by itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placed: Vec<Json>,
    /// Secret fields that showed clear text in the readback after the
    /// commit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<String>,
    /// What the reverted run made and this revert did not find.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<String>,
    /// Why nothing took effect, for a run that did not commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
    /// Seconds since 1970 of the next check of a run in doubt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_check: Option<u64>,
    /// Seconds since 1970 when the run was first in doubt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doubt_since: Option<u64>,
    /// The longest time in seconds after which a review found that the request
    /// in doubt can still take effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_request: Option<u64>,
    /// The decision of a person that this run in doubt does not go on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<RunClosure>,
    /// The audit of the last recovery, with the three images of each field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<Json>,
    /// The number of units that committed, in order. A run of an apply
    /// cycle commits its units one after the other.
    #[serde(default)]
    pub done: usize,
    /// The index of the switch of a virtual transaction: the units before
    /// it prepare, under the locks of the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch: Option<usize>,
    /// Why a draft of the run stayed on the device, for a run that did not
    /// publish it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_left: Option<DraftLeft>,
    /// The locks of a virtual transaction.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<LockRecord>,
    /// The hold limit in seconds, while the run waits for the program
    /// before its switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<u64>,
    /// Seconds since 1970 when a prepared run aborts, if the program has not
    /// gone on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_until: Option<u64>,
    /// When the run audits a commit.
    #[serde(default, skip_serializing_if = "AuditPolicy::is_default")]
    pub audit_policy: AuditPolicy,
}

impl RunRecord {
    fn can_seal_unstarted(&self) -> bool {
        self.exact_fences
            && self.state == RunState::Admitted
            && self.attempts.is_empty()
            && self.done == 0
            && self.hold.is_none()
            && self.switch.is_none()
            && self.deferred_estate.is_none()
            && self.locks.is_empty()
    }

    fn seal_unstarted(&mut self) {
        self.state = RunState::NotCommitted;
        self.proof = Some(Proof::NotSent.as_str().into());
        self.released = true;
        self.cause = Some((
            "bigip.preview.changed".into(),
            "inspection sealed the original native request before its first submission".into(),
        ));
    }

    /// True for a run that can still have an effect or an outcome: it is not
    /// final, and no person closed it.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.state.is_final() && self.closed.is_none()
    }

    /// The places that the device gave to new entries of the run.
    #[must_use]
    pub fn places(&self) -> Vec<bigip_adaptor::port::Expect> {
        let places = self.placed.iter();
        places
            .filter_map(bigip_adaptor::port::Expect::from_json)
            .collect()
    }

    /// Whether the run ended with the proof that it changed nothing, so a new run can
    /// make the same change. A refusal of a native transaction is such a proof. Steps
    /// that go one by one can have an effect before the refusal.
    #[must_use]
    pub fn changed_nothing(&self) -> bool {
        self.done == 0
            && match self.state {
                RunState::NotCommitted => true,
                RunState::Refused => {
                    let whole = |unit: &Json| {
                        Unit::from_json(unit).is_ok_and(|unit| {
                            unit.guarantee != bigip_adaptor::port::Guarantee::PerStep
                        })
                    };
                    self.attempts.is_empty() || self.units.first().is_some_and(whole)
                }
                _ => false,
            }
    }

    /// The unit whose result is not known: the run sent it, or possibly sent
    /// it, and nothing settled it yet.
    ///
    /// # Errors
    /// `integrity` for a unit that does not parse.
    pub fn in_question(&self) -> Result<Option<Unit>, Problem> {
        let sent = |attempt: &AttemptRecord| attempt.index == self.done && !attempt.revoked;
        let open = !self.state.is_final()
            && (self.state == RunState::InDoubt || self.attempts.iter().any(sent));
        let unit = self.units.get(self.done).filter(|_| open);
        unit.map(Unit::from_json).transpose()
    }

    /// The attempts whose fences this run made: those of its committed units.
    /// Any other attempt made none, and a fence with its name is of the run that
    /// won the race.
    fn fenced(&self) -> impl Iterator<Item = &AttemptRecord> {
        let committed = self.done + usize::from(self.state == RunState::Committed);
        let own = move |a: &&AttemptRecord| a.index < committed && !a.revoked;
        self.attempts.iter().filter(own)
    }

    /// True for an ended run with fences on the device and no draft that a
    /// recovery still removes.
    fn keeps_fences(&self) -> bool {
        !self.is_open()
            && !self.released
            && self.draft_left != Some(DraftLeft::NotRemoved)
            && self.fenced().next().is_some()
    }

    /// The committed units whose changes stay on the device, in order: every
    /// unit of a run that committed. A run that ended before its switch removes
    /// its drafts and copies, so only the changes in place stay.
    ///
    /// # Errors
    /// `integrity` for a unit that does not parse.
    pub fn in_effect(&self) -> Result<Vec<Unit>, Problem> {
        use bigip_adaptor::copy::{staged, successor::on_original};
        let committed = match self.state {
            RunState::Committed => self.units.get(..=self.done),
            RunState::Satisfied => None,
            _ => self.units.get(..self.done),
        };
        let mut units = committed
            .unwrap_or_default()
            .iter()
            .map(Unit::from_json)
            .collect::<Result<Vec<_>, _>>()?;
        if self.state == RunState::Committed {
            return Ok(units);
        }
        let copies: Vec<_> = units
            .iter()
            .flat_map(Unit::each)
            .filter_map(staged)
            .collect();
        let in_copy = |op: &bigip_planner::Operation| {
            copies
                .iter()
                .any(|(original, copy)| on_original(op, copy, original).is_some())
        };
        for unit in &mut units {
            unit.operations.retain(|op| !in_copy(op));
            for one in &mut unit.joined {
                one.operations.retain(|op| !in_copy(op));
            }
        }
        units.retain(|unit| unit.each().any(|one| !one.operations.is_empty()));
        Ok(units)
    }
}

/// The durable store of runs. A host gives one; the journal is one
/// implementation.
pub trait Store: Send + Sync {
    /// Whether a new process can recover a submitted attempt from this store.
    fn durable(&self) -> bool {
        false
    }

    /// Writes a run durably.
    ///
    /// # Errors
    /// The problem of the store.
    fn put(&self, run: &RunRecord) -> Result<(), Problem>;
    /// Creates a run only if its ID is free. Stores shared by executors
    /// override this with an atomic insertion.
    /// # Errors
    /// The problem of the store.
    fn create_run(&self, run: &RunRecord) -> Result<bool, Problem> {
        if self.get(&run.id)?.is_some() {
            return Ok(false);
        }
        self.put(run)?;
        Ok(true)
    }

    /// Whether `create_run` atomically wins or loses concurrent insertion of
    /// the same ID across every executor sharing this store.
    fn creates_runs_atomically(&self) -> bool {
        false
    }
    /// Holds this authority for execution. A key takes the authority in
    /// shared mode and the key exclusively. No key takes it exclusively.
    /// A returned guard means the executor also checks unsettled journal
    /// records for conflicts before it drives the run.
    /// # Errors
    /// A storage error, cancellation or deadline.
    fn execution_lock(
        &self,
        _call: &Call,
        _authority: &str,
        _key: Option<&str>,
    ) -> Result<Option<Box<dyn Send>>, Problem> {
        Ok(None)
    }
    /// Reads a run.
    ///
    /// # Errors
    /// The problem of the store.
    fn get(&self, id: &str) -> Result<Option<RunRecord>, Problem>;
    /// Every run.
    ///
    /// # Errors
    /// The problem of the store.
    fn all(&self) -> Result<Vec<RunRecord>, Problem>;
    /// Writes an estate transaction durably. A store without estate
    /// records refuses.
    ///
    /// # Errors
    /// The problem of the store.
    fn put_estate(&self, record: &estate::EstateRecord) -> Result<(), Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.journal.estate",
            format!(
                "this journal keeps no estate records, so {} cannot run",
                record.id
            ),
        ))
    }
    /// Takes the dedicated coordinator lock of one estate stage.
    ///
    /// # Errors
    /// The problem of the journal or a cancelled or expired wait.
    fn estate_lock(&self, _call: &Call, _id: &str) -> Result<Option<Box<dyn Send>>, Problem> {
        Ok(None)
    }
    /// Reads an estate transaction.
    ///
    /// # Errors
    /// The problem of the store.
    fn get_estate(&self, _id: &str) -> Result<Option<estate::EstateRecord>, Problem> {
        Ok(None)
    }
    /// Every estate transaction.
    ///
    /// # Errors
    /// The problem of the store.
    fn estates(&self) -> Result<Vec<estate::EstateRecord>, Problem> {
        Ok(vec![])
    }
    /// Stores one manual group sync record.
    ///
    /// # Errors
    /// The journal does not support group sync or could not store the record.
    fn put_config_sync(&self, _record: &config_sync::Record) -> Result<(), Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.journal.estate",
            "this journal keeps no ConfigSync records",
        ))
    }

    /// Takes the dedicated lock of one group sync request.
    ///
    /// # Errors
    /// The problem of the journal or a cancelled or expired wait.
    fn config_sync_lock(&self, _call: &Call, _id: &str) -> Result<Option<Box<dyn Send>>, Problem> {
        Ok(None)
    }

    /// Reads a journalled group sync by its ID.
    ///
    /// # Errors
    /// The problem of the store.
    fn get_config_sync(&self, _id: &str) -> Result<Option<config_sync::Record>, Problem> {
        Ok(None)
    }

    /// Lists group sync records to check for pending effects.
    ///
    /// # Errors
    /// The problem of the store.
    fn config_sync_records(&self) -> Result<Vec<config_sync::Record>, Problem> {
        Ok(vec![])
    }

    /// Writes a reservation of an allocator durably. A store without
    /// reservations refuses.
    ///
    /// # Errors
    /// The problem of the store.
    fn put_allocation(&self, _record: &allocation::Record) -> Result<(), Problem> {
        Err(Problem::new(
            Class::Unsupported,
            "bigip.journal.allocations",
            "this journal keeps no reservations",
        ))
    }

    /// Takes the lock of one reservation, or of one scope of an allocator.
    ///
    /// # Errors
    /// The problem of the journal or a cancelled or expired wait.
    fn allocation_lock(&self, _call: &Call, _name: &str) -> Result<Option<Box<dyn Send>>, Problem> {
        Ok(None)
    }

    /// Reads a reservation by its operation ID.
    ///
    /// # Errors
    /// The problem of the store.
    fn get_allocation(&self, _id: &str) -> Result<Option<allocation::Record>, Problem> {
        Ok(None)
    }

    /// Every reservation.
    ///
    /// # Errors
    /// The problem of the store.
    fn allocations(&self) -> Result<Vec<allocation::Record>, Problem> {
        Ok(vec![])
    }

    /// Writes an ownership claim, only if the claim of its object is now
    /// `replaces`: none for a new claim. Otherwise `conflict`, with the code
    /// `bigip.ownership.changed`. A store without claims refuses.
    ///
    /// # Errors
    /// The problem of the store, or the conflict.
    fn put_claim(&self, _claim: &Claim, _replaces: Option<&Claim>) -> Result<(), Problem> {
        Err(no_claims())
    }
    /// Removes an ownership claim, only if it is the claim of its object now.
    ///
    /// # Errors
    /// The problem of the store, or the conflict.
    fn remove_claim(&self, _claim: &Claim) -> Result<(), Problem> {
        Err(no_claims())
    }
    /// The claim with an ID, as [`claim_id`] makes it.
    ///
    /// # Errors
    /// The problem of the store.
    fn get_claim(&self, _id: &str) -> Result<Option<Claim>, Problem> {
        Ok(None)
    }
    /// Every ownership claim, also of an object that a run reserves. There is
    /// no default: a store that keeps claims and gives none here would let
    /// another owner change a claimed entry.
    ///
    /// # Errors
    /// The problem of the store.
    fn claims(&self) -> Result<Vec<Claim>, Problem>;
}

fn store_problem(error: impl std::fmt::Display) -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.journal.io",
        format!("the journal failed: {error}"),
    )
}

/// A local journal: one file for each run, written to a new file and then
/// renamed, so a stop of the process leaves the old or the new record.
#[derive(Debug)]
pub struct FileStore {
    directory: PathBuf,
    #[cfg(unix)]
    scope: Option<journal_scope::JournalScope>,
}

impl FileStore {
    /// A journal in a directory.
    ///
    /// # Errors
    /// The problem of the file system.
    pub fn open(directory: &Path) -> Result<Self, Problem> {
        fs::create_dir_all(directory).map_err(store_problem)?;
        Ok(Self {
            directory: directory.into(),
            #[cfg(unix)]
            scope: None,
        })
    }
}

/// Writes a record to a new file, then renames it.
fn write_record(directory: &Path, id: &str, record: &impl Serialize) -> Result<(), Problem> {
    let path = directory.join(format!("{id}.json"));
    let temporary = directory.join(format!(".{id}.json.new"));
    let text = serde_json::to_vec_pretty(record).map_err(store_problem)?;
    let file = fs::File::create(&temporary).map_err(store_problem)?;
    std::io::Write::write_all(&mut &file, &text).map_err(store_problem)?;
    file.sync_all().map_err(store_problem)?;
    fs::rename(&temporary, &path).map_err(store_problem)?;
    sync_directory(directory)
}

fn sync_directory(directory: &Path) -> Result<(), Problem> {
    #[cfg(unix)]
    fs::File::open(directory)
        .and_then(|directory| directory.sync_all())
        .map_err(store_problem)?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

fn read_record<T: serde::de::DeserializeOwned>(
    directory: &Path,
    id: &str,
) -> Result<Option<T>, Problem> {
    match fs::read(directory.join(format!("{id}.json"))) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(store_problem),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(store_problem(e)),
    }
}

fn read_records<T: serde::de::DeserializeOwned>(directory: &Path) -> Result<Vec<T>, Problem> {
    let mut records = Vec::new();
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(records),
        Err(e) => return Err(store_problem(e)),
    };
    for entry in entries {
        let path = entry.map_err(store_problem)?.path();
        if path.extension().is_some_and(|e| e == "json")
            && !path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        {
            records.push(
                serde_json::from_slice(&fs::read(&path).map_err(store_problem)?)
                    .map_err(store_problem)?,
            );
        }
    }
    Ok(records)
}

impl FileStore {
    /// The folder of the estate records, apart from the runs.
    fn estate_directory(&self) -> PathBuf {
        self.directory.join("estates")
    }

    fn config_sync_directory(&self) -> PathBuf {
        self.directory.join("config-sync")
    }

    fn allocation_directory(&self) -> PathBuf {
        self.directory.join("allocations")
    }

    fn journal_lock(
        &self,
        directory: &Path,
        call: &Call,
        authority: &str,
        key: Option<&str>,
    ) -> Result<Option<Box<dyn Send>>, Problem> {
        #[cfg(unix)]
        self.validate_scope()?;
        let guard = journal_gate::enter(directory, call, authority, key)?;
        #[cfg(unix)]
        self.validate_scope()?;
        Ok(Some(guard))
    }

    /// The folder of the ownership claims.
    fn claim_directory(&self) -> PathBuf {
        self.directory.join("claims")
    }
}

/// Writes a new record only if there is none with its ID: a link of a
/// complete file to its name fails if the name exists.
fn create_record(directory: &Path, id: &str, record: &impl Serialize) -> Result<bool, Problem> {
    static TEMPORARY: AtomicU64 = AtomicU64::new(0);
    let path = directory.join(format!("{id}.json"));
    let text = serde_json::to_vec_pretty(record).map_err(store_problem)?;
    let (temporary, file) = loop {
        let nonce = TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let name = directory.join(format!(".{id}.json.{}.{nonce}", std::process::id()));
        match fs::File::create_new(&name) {
            Ok(file) => break (name, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(store_problem(error)),
        }
    };
    std::io::Write::write_all(&mut &file, &text).map_err(store_problem)?;
    file.sync_all().map_err(store_problem)?;
    let linked = fs::hard_link(&temporary, &path);
    fs::remove_file(&temporary).map_err(store_problem)?;
    match linked {
        Ok(()) => {
            sync_directory(directory)?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(store_problem(e)),
    }
}

impl Store for FileStore {
    fn durable(&self) -> bool {
        true
    }

    fn put(&self, run: &RunRecord) -> Result<(), Problem> {
        write_record(&self.directory, &run.id, run)
    }

    fn create_run(&self, run: &RunRecord) -> Result<bool, Problem> {
        create_record(&self.directory, &run.id, run)
    }

    fn creates_runs_atomically(&self) -> bool {
        true
    }

    fn execution_lock(
        &self,
        call: &Call,
        authority: &str,
        key: Option<&str>,
    ) -> Result<Option<Box<dyn Send>>, Problem> {
        self.journal_lock(&self.directory, call, authority, key)
    }

    fn get(&self, id: &str) -> Result<Option<RunRecord>, Problem> {
        read_record(&self.directory, id)
    }

    fn all(&self) -> Result<Vec<RunRecord>, Problem> {
        read_records(&self.directory)
    }

    fn put_estate(&self, record: &estate::EstateRecord) -> Result<(), Problem> {
        let directory = self.estate_directory();
        fs::create_dir_all(&directory).map_err(store_problem)?;
        write_record(&directory, &record.id, record)
    }

    fn estate_lock(&self, call: &Call, id: &str) -> Result<Option<Box<dyn Send>>, Problem> {
        self.journal_lock(&self.estate_directory(), call, id, None)
    }

    fn get_estate(&self, id: &str) -> Result<Option<estate::EstateRecord>, Problem> {
        read_record(&self.estate_directory(), id)
    }

    fn estates(&self) -> Result<Vec<estate::EstateRecord>, Problem> {
        read_records(&self.estate_directory())
    }

    fn put_config_sync(&self, record: &config_sync::Record) -> Result<(), Problem> {
        let directory = self.config_sync_directory();
        fs::create_dir_all(&directory).map_err(store_problem)?;
        write_record(&directory, &record.id, record)
    }

    fn config_sync_lock(&self, call: &Call, id: &str) -> Result<Option<Box<dyn Send>>, Problem> {
        self.journal_lock(&self.config_sync_directory(), call, id, None)
    }

    fn get_config_sync(&self, id: &str) -> Result<Option<config_sync::Record>, Problem> {
        read_record(&self.config_sync_directory(), id)
    }

    fn config_sync_records(&self) -> Result<Vec<config_sync::Record>, Problem> {
        read_records(&self.config_sync_directory())
    }

    fn put_allocation(&self, record: &allocation::Record) -> Result<(), Problem> {
        let directory = self.allocation_directory();
        fs::create_dir_all(&directory).map_err(store_problem)?;
        write_record(&directory, &record.id, record)
    }

    fn allocation_lock(&self, call: &Call, name: &str) -> Result<Option<Box<dyn Send>>, Problem> {
        self.journal_lock(&self.allocation_directory(), call, name, None)
    }

    fn get_allocation(&self, id: &str) -> Result<Option<allocation::Record>, Problem> {
        read_record(&self.allocation_directory(), id)
    }

    fn allocations(&self) -> Result<Vec<allocation::Record>, Problem> {
        read_records(&self.allocation_directory())
    }

    // A new claim is created atomically, so two owners cannot both adopt one
    // object. A change or a removal checks the claim, then writes: the owner
    // of the claim is the only one that changes it.
    fn put_claim(&self, claim: &Claim, replaces: Option<&Claim>) -> Result<(), Problem> {
        let directory = self.claim_directory();
        fs::create_dir_all(&directory).map_err(store_problem)?;
        let id = claim.id();
        let _claim_lock = journal_gate::enter(&self.claim_directory(), &Call::new(), &id, None)?;
        match replaces {
            None => {
                if create_record(&directory, &id, claim)? {
                    Ok(())
                } else {
                    Err(claim_changed(&id))
                }
            }
            Some(old) => {
                if self.get_claim(&id)?.as_ref() != Some(old) {
                    return Err(claim_changed(&id));
                }
                write_record(&directory, &id, claim)
            }
        }
    }

    fn remove_claim(&self, claim: &Claim) -> Result<(), Problem> {
        let id = claim.id();
        let _claim_lock = journal_gate::enter(&self.claim_directory(), &Call::new(), &id, None)?;
        if self.get_claim(&id)?.as_ref() != Some(claim) {
            return Err(claim_changed(&id));
        }
        fs::remove_file(self.claim_directory().join(format!("{id}.json"))).map_err(store_problem)
    }

    fn get_claim(&self, id: &str) -> Result<Option<Claim>, Problem> {
        read_record(&self.claim_directory(), id)
    }

    fn claims(&self) -> Result<Vec<Claim>, Problem> {
        read_records(&self.claim_directory())
    }
}

/// A store in memory, for tests and previews.
#[derive(Debug, Default)]
pub struct MemoryStore(
    Mutex<BTreeMap<String, RunRecord>>,
    Mutex<BTreeMap<String, estate::EstateRecord>>,
    Mutex<BTreeMap<String, Claim>>,
);

impl Store for MemoryStore {
    fn put(&self, run: &RunRecord) -> Result<(), Problem> {
        self.0
            .lock()
            .map_err(store_problem)?
            .insert(run.id.clone(), run.clone());
        Ok(())
    }

    fn create_run(&self, run: &RunRecord) -> Result<bool, Problem> {
        use std::collections::btree_map::Entry;
        let mut runs = self.0.lock().map_err(store_problem)?;
        let Entry::Vacant(slot) = runs.entry(run.id.clone()) else {
            return Ok(false);
        };
        slot.insert(run.clone());
        Ok(true)
    }

    fn creates_runs_atomically(&self) -> bool {
        true
    }

    fn get(&self, id: &str) -> Result<Option<RunRecord>, Problem> {
        Ok(self.0.lock().map_err(store_problem)?.get(id).cloned())
    }

    fn all(&self) -> Result<Vec<RunRecord>, Problem> {
        Ok(self
            .0
            .lock()
            .map_err(store_problem)?
            .values()
            .cloned()
            .collect())
    }

    fn put_estate(&self, record: &estate::EstateRecord) -> Result<(), Problem> {
        self.1
            .lock()
            .map_err(store_problem)?
            .insert(record.id.clone(), record.clone());
        Ok(())
    }

    fn get_estate(&self, id: &str) -> Result<Option<estate::EstateRecord>, Problem> {
        Ok(self.1.lock().map_err(store_problem)?.get(id).cloned())
    }

    fn estates(&self) -> Result<Vec<estate::EstateRecord>, Problem> {
        Ok(self
            .1
            .lock()
            .map_err(store_problem)?
            .values()
            .cloned()
            .collect())
    }

    fn put_claim(&self, claim: &Claim, replaces: Option<&Claim>) -> Result<(), Problem> {
        let mut claims = self.2.lock().map_err(store_problem)?;
        let id = claim.id();
        if claims.get(&id) != replaces {
            return Err(claim_changed(&id));
        }
        claims.insert(id, claim.clone());
        Ok(())
    }

    fn remove_claim(&self, claim: &Claim) -> Result<(), Problem> {
        let mut claims = self.2.lock().map_err(store_problem)?;
        let id = claim.id();
        if claims.get(&id) != Some(claim) {
            return Err(claim_changed(&id));
        }
        claims.remove(&id);
        Ok(())
    }

    fn get_claim(&self, id: &str) -> Result<Option<Claim>, Problem> {
        Ok(self.2.lock().map_err(store_problem)?.get(id).cloned())
    }

    fn claims(&self) -> Result<Vec<Claim>, Problem> {
        Ok(self
            .2
            .lock()
            .map_err(store_problem)?
            .values()
            .cloned()
            .collect())
    }
}

/// The run ID of a request ID.
#[must_use]
pub fn run_id(request_id: &str) -> String {
    format!("run-{}", &hex::encode(Sha256::digest(request_id))[..16])
}

/// How often one run can be reverted, with each refused revert.
const REVERTS: usize = 100;

/// The request IDs of the reverts of a run, in order. A revert that changed nothing
/// ends its run, so the next try has an ID of its own.
fn revert_requests(run: &str) -> impl Iterator<Item = String> {
    let first = format!("revert-{run}");
    let later = (2..=REVERTS).map({
        let first = first.clone();
        move |count| format!("{first}/{count}")
    });
    std::iter::once(first).chain(later)
}

/// The run that a request reverts, for each ID of [`revert_requests`].
fn reverted_run(request: &str) -> Option<&str> {
    let run = request.strip_prefix("revert-")?;
    Some(match run.rsplit_once('/') {
        Some((run, count)) if count.parse::<usize>().is_ok() => run,
        _ => run,
    })
}

/// The request ID for a revert of this run now, and the run that already has it.
/// An earlier revert keeps its ID, unless it ended and changed nothing.
///
/// # Errors
/// The problem of the store.
pub fn next_revert(store: &dyn Store, run: &str) -> Result<(String, Option<RunRecord>), Problem> {
    let mut last = (format!("revert-{run}"), None);
    for request in revert_requests(run) {
        let earlier = store.get(&run_id(&request))?;
        let again = earlier.as_ref().is_some_and(RunRecord::changed_nothing);
        last = (request, earlier);
        if !again {
            break;
        }
    }
    Ok(last)
}

/// Binds the edits of a typed plan to its owner. Earlier secret observations
/// are evidence read during planning and do not change the desired edits.
#[must_use]
pub fn intent_digest(
    owner: Option<&str>,
    edits: &[Edit],
    claims: Option<&CreationClaims>,
) -> String {
    let edits = desired(edits.iter().map(edit_json));
    let mut intent = serde_json::json!({"owner": owner, "edits": edits});
    if let Some(claims) = claims {
        intent["creation_claims"] = serde_json::json!(claims);
    }
    bigip_adaptor::stored_digest(&intent)
}

/// The stored edits without the evidence that a load adds to a secret, and
/// without the comparison of an AS3 tenant with the device.
fn desired(edits: impl IntoIterator<Item = Json>) -> Vec<Json> {
    edits
        .into_iter()
        .map(|mut edit| {
            if edit["op"] == "secret" {
                edit["recorded"] = Json::Null;
            }
            if edit["op"] == "set"
                && let Some(one) = json_edit(&edit)
                && let Some(mut request) = bigip_planner::as3::of_edit(&one)
            {
                request.review = None;
                edit = edit_json(&request.edit(one.key().clone()));
            }
            edit
        })
        .collect()
}

fn request_reused() -> Problem {
    Problem::new(
        Class::Conflict,
        "bigip.request.reused",
        "the request ID was used for a different preview",
    )
    .operation("execution.admit")
}

/// Refuses changes to a typed plan's edited objects, values, dependencies or owner.
/// # Errors
/// A changed typed plan.
pub fn check_typed_intent(
    expected: Option<&str>,
    owner: Option<&str>,
    edits: &[Edit],
    claims: Option<&CreationClaims>,
) -> Result<(), Problem> {
    if (expected.is_none() && claims.is_some())
        || expected.is_some_and(|expected| expected != intent_digest(owner, edits, claims))
    {
        return Err(Problem::new(
            Class::Stale,
            "bigip.preview.changed",
            "the typed plan's edits or owner changed; draft it again through its onboarding or workload entry point",
        ));
    }
    Ok(())
}

/// The last write of a secret field that the store records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretRecord {
    /// The token that the write used.
    pub token: bigip_call::secret::SecretToken,
    /// The digest of the object in the readback after the write.
    pub readback: Option<String>,
}

/// The write of a secret field that the store records for an authority and
/// that the object as read now proves: the token of the committed run that
/// wrote the field and whose readback has the digest `now`. Each write gives
/// a new digest, so the match does not depend on the time of the commit,
/// which has a resolution of one second. Among more than one match, the
/// newest.
///
/// # Errors
/// The problem of the store.
pub fn recorded_secret(
    store: &dyn Store,
    authority: &str,
    target: &bigip_object::ObjectRef,
    field: &str,
    now: Option<&str>,
) -> Result<Option<SecretRecord>, Problem> {
    let Some(now) = now else {
        return Ok(None);
    };
    let mut newest: Option<(u64, SecretRecord)> = None;
    for run in store.all()? {
        if run.authority != authority
            || run.state != RunState::Committed
            || run.readback.as_deref() != Some(now)
        {
            continue;
        }
        let Some(unit) = run
            .attempts
            .iter()
            .find(|a| Some(&a.id) == run.winner.as_ref())
            .and_then(|a| Unit::from_json(&a.unit).ok())
        else {
            continue;
        };
        let token = unit.operations.iter().find_map(|op| match &op.change {
            Change::Secret(token) if op.target == *target && op.field.as_deref() == Some(field) => {
                Some(token.clone())
            }
            _ => None,
        });
        let at = run.committed_at.unwrap_or_default();
        if let Some(token) = token
            && newest.as_ref().is_none_or(|(when, _)| at >= *when)
        {
            newest = Some((
                at,
                SecretRecord {
                    token,
                    readback: run.readback.clone(),
                },
            ));
        }
    }
    Ok(newest.map(|(_, record)| record))
}

/// The stored form of an edit. It is lossless.
#[must_use]
pub fn edit_json(edit: &Edit) -> Json {
    use bigip_adaptor::port::{key_json, tagged};
    let path = |path: &FieldPath| path.0.iter().map(ToString::to_string).collect::<Vec<_>>();
    let fields = |fields: &std::collections::BTreeMap<Box<str>, bigip_object::Value>| {
        fields
            .iter()
            .map(|(name, value)| (name.to_string(), tagged(value)))
            .collect::<serde_json::Map<_, _>>()
    };
    match edit {
        Edit::Set {
            key,
            path: p,
            value,
        } => {
            serde_json::json!({"op": "set", "key": key_json(key), "path": path(p), "value": tagged(value)})
        }
        Edit::Pending {
            key,
            path: p,
            source,
        } => {
            serde_json::json!({"op": "pending", "key": key_json(key), "path": path(p), "source": source.as_ref()})
        }
        Edit::Clear { key, path: p } => {
            serde_json::json!({"op": "clear", "key": key_json(key), "path": path(p)})
        }
        Edit::Add { key, fields: f } => {
            serde_json::json!({"op": "add", "key": key_json(key), "fields": fields(f)})
        }
        Edit::Restore { key, fields: f } => {
            serde_json::json!({"op": "restore", "key": key_json(key), "fields": fields(f)})
        }
        Edit::Delete { key } => serde_json::json!({"op": "delete", "key": key_json(key)}),
        Edit::Ensure { key, fields: f } => {
            serde_json::json!({"op": "ensure", "key": key_json(key), "fields": fields(f)})
        }
        Edit::RequirePresent { key } => {
            serde_json::json!({"op": "require-present", "key": key_json(key)})
        }
        Edit::RequireLink { key, field, name } => serde_json::json!({
            "op": "require-link", "key": key_json(key), "field": field, "name": name,
        }),
        Edit::Secret {
            key,
            path: p,
            token,
            recorded,
        } => serde_json::json!({
            "op": "secret", "key": key_json(key), "path": path(p), "token": token,
            "recorded": recorded,
        }),
        Edit::Converge {
            key,
            desired,
            managed,
        } => serde_json::json!({
            "op": "converge", "key": key_json(key),
            "desired": desired.iter().map(|(name, d)| (name.to_string(), match d {
                Desired::Value(value) => serde_json::json!({"value": tagged(value)}),
                Desired::Null => serde_json::json!("null"),
                Desired::Pending(source) => serde_json::json!({"pending": source.as_ref()}),
            })).collect::<serde_json::Map<_, _>>(),
            "managed": managed.iter().map(AsRef::as_ref).collect::<Vec<&str>>(),
        }),
        Edit::SwitchBack { key, copy } => {
            serde_json::json!({"op": "switch-back", "key": key_json(key), "copy": key_json(copy)})
        }
        Edit::UseCopy { key, copy } => {
            serde_json::json!({"op": "use-copy", "key": key_json(key), "copy": key_json(copy)})
        }
        Edit::AsNamed { key } => serde_json::json!({"op": "as-named", "key": key_json(key)}),
        Edit::Activation { key, mode } => {
            serde_json::json!({"op": "activation", "key": key_json(key), "mode": mode.as_str()})
        }
    }
}

/// An edit from its stored form.
#[must_use]
pub fn json_edit(value: &Json) -> Option<Edit> {
    use bigip_adaptor::port::{json_key, untagged};
    let key = json_key(&value["key"])?;
    let path = || {
        Some(FieldPath::new(
            value["path"].as_array()?.iter().filter_map(Json::as_str),
        ))
    };
    let fields = || {
        value["fields"]
            .as_object()?
            .iter()
            .map(|(name, v)| Some((name.as_str().into(), untagged(v)?)))
            .collect::<Option<_>>()
    };
    Some(match value["op"].as_str()? {
        "set" => Edit::Set {
            key,
            path: path()?,
            value: untagged(&value["value"])?,
        },
        "pending" => Edit::Pending {
            key,
            path: path()?,
            source: value["source"].as_str()?.into(),
        },
        "clear" => Edit::Clear { key, path: path()? },
        "add" => Edit::Add {
            key,
            fields: fields()?,
        },
        "restore" => Edit::Restore {
            key,
            fields: fields()?,
        },
        "ensure" => Edit::Ensure {
            key,
            fields: fields()?,
        },
        "delete" => Edit::Delete { key },
        "require-present" => Edit::RequirePresent { key },
        "require-link" => Edit::RequireLink {
            key,
            field: value["field"].as_str()?.into(),
            name: value["name"].as_str()?.into(),
        },
        "secret" => Edit::Secret {
            key,
            path: path()?,
            token: serde_json::from_value(value["token"].clone()).ok()?,
            recorded: match &value["recorded"] {
                Json::Null => None,
                recorded => Some(serde_json::from_value(recorded.clone()).ok()?),
            },
        },
        "switch-back" => Edit::SwitchBack {
            key,
            copy: json_key(&value["copy"])?,
        },
        "use-copy" => Edit::UseCopy {
            key,
            copy: json_key(&value["copy"])?,
        },
        "as-named" => Edit::AsNamed { key },
        "activation" => Edit::Activation {
            key,
            mode: bigip_planner::Activation::parse(value["mode"].as_str()?)?,
        },
        "converge" => Edit::Converge {
            key,
            desired: value["desired"]
                .as_object()?
                .iter()
                .map(|(name, d)| {
                    let desired = match d {
                        Json::String(text) if text == "null" => Desired::Null,
                        _ => match (d.get("value"), d.get("pending")) {
                            (Some(v), _) => Desired::Value(untagged(v)?),
                            (_, Some(source)) => Desired::Pending(source.as_str()?.into()),
                            _ => return None,
                        },
                    };
                    Some((name.as_str().into(), desired))
                })
                .collect::<Option<_>>()?,
            managed: value["managed"]
                .as_array()?
                .iter()
                .map(|m| m.as_str().map(Into::into))
                .collect::<Option<_>>()?,
        },
        _ => return None,
    })
}

fn now() -> u64 {
    bigip_call::clock::since_epoch().as_secs()
}

struct StoreRecorder<'a> {
    store: &'a dyn Store,
    run: &'a Mutex<RunRecord>,
    /// The last read before the commit of a native transaction.
    look: Option<&'a dyn Fn() -> Result<(), Problem>>,
}

impl StoreRecorder<'_> {
    fn put(&self, attempt: &str, receipt: Option<Json>) -> Result<Option<Json>, Problem> {
        let mut run = self.run.lock().map_err(store_problem)?;
        let earlier = run
            .attempts
            .iter_mut()
            .find(|a| a.id == attempt)
            .and_then(|record| std::mem::replace(&mut record.receipt, receipt));
        self.store.put(&run)?;
        Ok(earlier)
    }
}

impl Recorder for StoreRecorder<'_> {
    fn receipt(&self, attempt: &str, receipt: &Receipt) -> Result<(), Problem> {
        let earlier = self.put(attempt, Some(receipt.to_json()))?;
        let commits = matches!(
            receipt,
            Receipt::Rest {
                commit_sent: true,
                ..
            } | Receipt::Tmsh { submit_sent: true }
                | Receipt::Merge { sent: true, .. }
        );
        if let Some(look) = self.look.filter(|_| commits)
            && let Err(cause) = look()
        {
            // Nothing is sent after this problem, so the receipt goes back.
            self.put(attempt, earlier)?;
            return Err(cause);
        }
        Ok(())
    }
}

/// The local executor of one device.
#[derive(Clone, Copy)]
pub struct Executor<'a> {
    store: &'a dyn Store,
    appliance: &'a Appliance,
    gate: Option<&'a Gate>,
    owner: Option<&'a str>,
    estate: Option<&'a str>,
    audit: AuditPolicy,
    exact_fences: bool,
}

/// When a run audits a commit: the readback with the three images of each
/// field. A recovery always audits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuditPolicy {
    /// Only after a recovery. The default and the minimum.
    #[default]
    OnRecovery,
    /// Also after a commit with no failure.
    Always,
}

impl AuditPolicy {
    /// The policy of its name: `on-recovery` or `always`.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "on-recovery" => Some(Self::OnRecovery),
            "always" => Some(Self::Always),
            _ => None,
        }
    }

    /// The name of the policy.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OnRecovery => "on-recovery",
            Self::Always => "always",
        }
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "skip_serializing_if passes a reference"
    )]
    fn is_default(&self) -> bool {
        *self == Self::OnRecovery
    }
}

impl std::fmt::Debug for Executor<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Executor")
            .field("appliance", self.appliance)
            .finish_non_exhaustive()
    }
}

/// The first conflict key, unless any unit holds the whole authority.
fn run_scope(record: &RunRecord) -> Result<Option<String>, Problem> {
    let mut key = String::new();
    for (index, unit) in record.units.iter().enumerate() {
        let unit = Unit::from_json(unit)?;
        if unit.device_wide() {
            return Ok(None);
        }
        if index == 0 {
            key = unit.key.to_string();
        }
    }
    Ok(Some(key))
}

/// The part of a message that names the units without a commit.
fn not_completed(units: &[Json]) -> String {
    const SHOWN: usize = 5;
    let units: Vec<_> = units.iter().flat_map(Unit::from_json).collect();
    let mut names: Vec<_> = units.iter().flat_map(Unit::actions).collect();
    if names.is_empty() {
        return String::new();
    }
    let more = names.len().saturating_sub(SHOWN);
    names.truncate(SHOWN);
    if more > 0 {
        names.push(format!("and {more} more"));
    }
    format!("; not completed: {}", names.join(", "))
}

/// The runs of a device that can still change it, or whose effect nobody knows,
/// and the `ConfigSync` pushes of its group in the same state. A cache cannot trust its answers while there is one.
///
/// # Errors
/// The problem of the journal.
pub fn unsettled(store: &dyn Store, authority: &str) -> Result<Vec<RunRef>, Problem> {
    let runs = store.all()?.into_iter();
    let runs = runs.filter(|run| run.authority == authority && unsettled_effect(run));
    let pushes = store.config_sync_records()?.into_iter();
    let pushes = pushes.filter(|push| push.reserves(authority));
    Ok(runs
        .map(|run| RunRef(run.id))
        .chain(pushes.map(|push| RunRef(push.id)))
        .collect())
}

fn unsettled_effect(run: &RunRecord) -> bool {
    run.is_open()
        && (matches!(run.state, RunState::InDoubt | RunState::Prepared)
            || !run.locks.is_empty()
            || run
                .attempts
                .iter()
                .any(|attempt| attempt.index == run.done && !attempt.revoked))
}

struct ExecutionGuard<'a> {
    _local: Option<Pass<'a>>,
    shared: Option<Box<dyn Send>>,
    key: Option<String>,
}

impl<'a> Executor<'a> {
    /// An executor over a store and a device.
    #[must_use]
    pub fn new(store: &'a dyn Store, appliance: &'a Appliance) -> Self {
        Self {
            store,
            appliance,
            gate: None,
            owner: None,
            estate: None,
            audit: AuditPolicy::OnRecovery,
            exact_fences: false,
        }
    }

    fn execution_guard(
        &self,
        call: &Call,
        record: &RunRecord,
    ) -> Result<ExecutionGuard<'_>, Problem> {
        if record.authority != self.appliance.authority() {
            return Err(Problem::new(
                Class::NotFound,
                "bigip.run.not-found",
                "the run belongs to another authority",
            ));
        }
        let key = run_scope(record)?;
        let local = self
            .gate
            .map(|gate| match &key {
                Some(key) => gate.enter(call, key),
                None => gate.enter_exclusive(call),
            })
            .transpose()?;
        let shared = self
            .store
            .execution_lock(call, &record.authority, key.as_deref())?;
        if shared.is_none() || !self.store.durable() {
            for unit in &record.units {
                if Unit::from_json(unit)?.needs_durable_onboarding_receipt() {
                    return Err(Problem::new(
                        Class::Unsupported,
                        "bigip.qualify.capability",
                        "this device-wide operation needs a durable journal with shared exclusion",
                    ));
                }
            }
        }
        Ok(ExecutionGuard {
            _local: local,
            shared,
            key,
        })
    }

    fn check_unsettled(
        &self,
        call: &Call,
        record: &RunRecord,
        guard: &ExecutionGuard<'_>,
    ) -> Result<(), Problem> {
        if guard.shared.is_none() {
            return Ok(());
        }
        config_sync::check_pending(self.store, &record.authority)?;
        estate::check_reserved(
            self.store,
            &record.authority,
            self.estate.map(|estate| (estate, record.id.as_str())),
        )?;
        self.check_reserved_native_alias(call)?;
        for other in self.store.all()? {
            if other.id != record.id
                && other.authority == record.authority
                && unsettled_effect(&other)
                && (guard.key.is_none() || run_scope(&other)?.is_none())
            {
                return Err(Problem::new(
                    Class::Conflict,
                    "bigip.lock.held",
                    format!("run {} still holds a conflicting footprint", other.id),
                )
                .operation("execution.gate"));
            }
        }
        Ok(())
    }

    /// The executor that admits runs with an audit policy.
    #[must_use]
    pub fn audit(mut self, policy: AuditPolicy) -> Self {
        self.audit = policy;
        self
    }

    /// Binds the fence names and their native form at admission and dispatch.
    #[must_use]
    pub fn with_exact_fences(mut self, exact: bool) -> Self {
        self.exact_fences = exact;
        self
    }

    /// Sets the owner whose claims this run may change.
    #[must_use]
    pub fn for_owner(mut self, owner: Option<&'a str>) -> Self {
        self.owner = owner;
        self
    }

    /// Executes the writer run authorised by this estate's group reservation.
    #[must_use]
    pub fn for_estate(mut self, estate: Option<&'a str>) -> Self {
        self.estate = estate;
        self
    }

    /// The executor with the gate of its appliance, which the threads of one
    /// process share.
    #[must_use]
    pub fn gated(mut self, gate: &'a Gate) -> Self {
        self.gate = Some(gate);
        self
    }

    /// Admits a qualified preview. The same request ID and the same preview
    /// give the same run, and send nothing again.
    ///
    /// # Errors
    /// `conflict` for the same request ID with a different preview, or the
    /// problem of the store.
    pub fn admit(
        &self,
        request_id: &str,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<RunRef, Problem> {
        self.admit_with(request_id, preview, edits, None, None)
    }

    /// Seal an exact native attempt whose device journal entry is absent.
    /// The same atomic create that would admit a writer run establishes that
    /// it cannot start after this refusal. A racing admission keeps its record.
    ///
    /// # Errors
    /// The reviewed intent is invalid, an existing request belongs to a
    /// different scope, or the journal cannot confirm the write.
    pub fn seal_missing_native(
        &self,
        request_id: &str,
        preview: &Preview,
        edits: &[Edit],
    ) -> Result<RunRef, Problem> {
        if !self.exact_fences || preview.typed_intent.is_none() {
            return Err(request_reused());
        }
        if !self.store.creates_runs_atomically() {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.qualify.capability",
                "sealing an absent native attempt requires atomic run creation",
            ));
        }
        let mut record = self.draft_record(request_id, preview, edits, None, None)?;
        record.seal_unstarted();
        let run = RunRef(record.id.clone());
        if self.store.create_run(&record)? {
            return Ok(run);
        }
        let existing = self.status(&run)?;
        if existing.request_id != record.request_id
            || existing.authority != record.authority
            || existing.owner != record.owner
            || existing.typed_intent != record.typed_intent
            || existing.exact_fences != record.exact_fences
            || existing.deferred_estate.is_some()
        {
            return Err(request_reused());
        }
        Ok(run)
    }

    /// Admits a qualified preview, as [`Self::admit`] does, for a run that
    /// stops before its switch: it prepares and holds its locks until
    /// [`Self::proceed`] or [`Self::stop`], or until the hold limit after
    /// the prepare, when [`Self::keep`] aborts it.
    ///
    /// # Errors
    /// As [`Self::admit`], or `unsupported` for a change without a switch.
    pub fn prepare(
        &self,
        request_id: &str,
        preview: &Preview,
        edits: &[Edit],
        limit: Duration,
    ) -> Result<RunRef, Problem> {
        self.admit_with(request_id, preview, edits, Some(limit.as_secs()), None)
    }

    fn check_durable(&self, preview: &Preview) -> Result<(), Problem> {
        let mut units = preview.units_for_execution().iter();
        if self.store.durable() || !units.any(Unit::needs_durable_onboarding_receipt) {
            return Ok(());
        }
        Err(Problem::new(
            Class::Unsupported,
            "bigip.qualify.capability",
            "this device-wide operation needs a durable journal",
        ))
    }

    fn admit_with(
        &self,
        request_id: &str,
        preview: &Preview,
        edits: &[Edit],
        hold: Option<u64>,
        deferred_estate: Option<&str>,
    ) -> Result<RunRef, Problem> {
        let record = self.draft_record(request_id, preview, edits, hold, deferred_estate)?;
        let run = RunRef(record.id.clone());
        if self.store.create_run(&record)? {
            return Ok(run);
        }
        let existing = self.status(&run)?;
        let requirements = |edits: &[Json]| {
            edits
                .iter()
                .filter(|edit| {
                    let checks = ["require-present", "require-link", "ensure"];
                    edit["op"].as_str().is_some_and(|op| checks.contains(&op))
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        if existing.authority != record.authority
            || existing.deferred_estate != record.deferred_estate
            || existing.digest != record.digest
            || existing.owner != record.owner
            || existing.exact_fences != record.exact_fences
            || requirements(&existing.edits) != requirements(&record.edits)
        {
            return Err(request_reused());
        }
        Ok(run)
    }

    fn draft_record(
        &self,
        request_id: &str,
        preview: &Preview,
        edits: &[Edit],
        hold: Option<u64>,
        deferred_estate: Option<&str>,
    ) -> Result<RunRecord, Problem> {
        check_typed_intent(
            preview.typed_intent.as_deref(),
            self.owner,
            edits,
            preview.creation_claims.as_ref(),
        )?;
        self.check_durable(preview)?;
        let (units, mut switch) = arrange_request(request_id, preview.units_for_execution())?;
        // A satisfied participant still waits for the estate decision.
        // It has no native switch or locks, and rechecks the no-op on proceed.
        if hold.is_some() && units.is_empty() {
            switch = Some(0);
        }
        // A held run of one unit of the configuration database: the unit is
        // the switch, and the prepare takes its locks. A unit of an apply
        // cycle has no native transaction to give up the locks in.
        if hold.is_some()
            && switch.is_none()
            && units.len() == 1
            && units[0].guarantee != bigip_adaptor::port::Guarantee::PerStep
            && bigip_adaptor::cycle::cycle_of(&units[0].key.kind).is_none()
        {
            switch = Some(0);
        }
        if hold.is_some() && switch.is_none() {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.prepare.switch",
                "this change has no switch to hold: it is one apply cycle",
            )
            .operation("execution.admit"));
        }
        let digest = preview.digest();
        let gone = match reverted_run(request_id) {
            Some(source) if self.store.get(source)?.is_some() => gone(preview, edits),
            _ => vec![],
        };
        let edits: Vec<Json> = edits.iter().map(edit_json).collect();
        Ok(RunRecord {
            id: run_id(request_id),
            request_id: request_id.into(),
            deferred_estate: deferred_estate.map(str::to_owned),
            authority: self.appliance.authority().into(),
            owner: self.owner.map(str::to_owned),
            typed_intent: preview.typed_intent.clone(),
            creation_claims: preview.creation_claims.clone(),
            exact_fences: self.exact_fences,
            digest,
            edits,
            units: units.iter().map(Unit::to_json).collect(),
            attempts: vec![],
            state: RunState::Admitted,
            cause: None,
            cause_class: None,
            message_id: None,
            winner: None,
            committed_at: None,
            released: false,
            readback: None,
            placed: vec![],
            clear: vec![],
            gone,
            proof: None,
            next_check: None,
            doubt_since: None,
            late_request: None,
            closed: None,
            audit: None,
            done: 0,
            switch,
            draft_left: None,
            locks: vec![],
            hold,
            held_until: None,
            audit_policy: self.audit,
        })
    }

    /// Finds the run that a request ID already has for the same change, or
    /// none. It compares the authority, the owner, the claims and the edits,
    /// so it needs no baseline.
    ///
    /// # Errors
    /// `conflict` with `bigip.request.reused` if the run is for another
    /// change, or the problem of the store.
    pub fn find(
        &self,
        request_id: &str,
        edits: &[Edit],
        claims: Option<&CreationClaims>,
    ) -> Result<Option<RunRef>, Problem> {
        let Some(record) = self.store.get(&run_id(request_id))? else {
            return Ok(None);
        };
        if record.deferred_estate.is_some()
            || record.authority != self.appliance.authority()
            || record.owner.as_deref() != self.owner
            || record.creation_claims.as_ref() != claims
            || desired(record.edits) != desired(edits.iter().map(edit_json))
        {
            return Err(request_reused());
        }
        Ok(Some(RunRef(record.id)))
    }

    /// The record of a run.
    ///
    /// # Errors
    /// `not-found` for a run that the store does not have.
    pub fn status(&self, run: &RunRef) -> Result<RunRecord, Problem> {
        self.store.get(&run.0)?.ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.run.not-found",
                format!("no run {run}"),
            )
        })
    }

    /// Stops a run before an effect. After a possible submission it records
    /// nothing new: the core cannot undo it.
    ///
    /// # Errors
    /// The problem of the store.
    pub fn stop(&self, run: &RunRef) -> Result<RunRecord, Problem> {
        let record = self.status(run)?;
        if record.state.is_final()
            || record.state == RunState::InDoubt
            || (record.state == RunState::Admitted
                && record
                    .attempts
                    .iter()
                    .any(|attempt| attempt.receipt.is_some()))
        {
            return Ok(record);
        }
        let guard = self.execution_guard(&Call::new(), &record)?;
        let record = self.status(run)?;
        // A prepared run gives up its locks, and removes the copies and
        // drafts that its prepare staged. A store in place stays: only its
        // inverse undoes it.
        if record.state == RunState::Prepared {
            self.check_unsettled(&Call::new(), &record, &guard)?;
            let shared = Mutex::new(record);
            if let Some(writes) = self.appliance.writes() {
                self.release_locks(&Call::new(), &shared, writes.transactions.as_ref())?;
            }
            let mut record = shared.into_inner().map_err(store_problem)?;
            record.state = RunState::Stopped;
            record.hold = None;
            self.release_created_reservations(&record)?;
            self.store.put(&record)?;
            return Ok(record);
        }
        let mut record = record;
        if record.state == RunState::Admitted && record.attempts.iter().all(|a| a.receipt.is_none())
        {
            record.state = RunState::Stopped;
            self.release_created_reservations(&record)?;
            self.store.put(&record)?;
        }
        Ok(record)
    }

    /// Lets a prepared run go on to its switch, then drives it.
    ///
    /// # Errors
    /// `conflict` for a run that is not prepared, or as [`Self::drive`].
    pub fn proceed(&self, call: &Call, run: &RunRef) -> Result<RunRecord, Problem> {
        self.drive_with(call, run, true)
    }

    /// Resolves the last attempt of the current unit that is not revoked.
    /// Gives its outcome when it settles the unit, and revokes it when
    /// nothing committed.
    fn resolve_last(
        &self,
        call: &Call,
        run: &RunRef,
        shared: &Mutex<RunRecord>,
        transactions: &dyn Transactions,
    ) -> Result<Option<Outcome>, Problem> {
        let last = {
            let record = shared.lock().map_err(store_problem)?;
            record
                .attempts
                .last()
                .filter(|a| a.index == record.done)
                .cloned()
        };
        let Some(last) = last.filter(|a| !a.revoked) else {
            return Ok(None);
        };
        let unit = Unit::from_json(&last.unit)?;
        let receipt = last.receipt.as_ref().and_then(Receipt::from_json);
        if unit.needs_durable_onboarding_receipt() && !transactions.owns(&unit) {
            return Ok(Some(Outcome::InDoubt {
                next_check: bigip_adaptor::port::next_check(),
                receipt,
                cause: Problem::new(
                    Class::Unsupported,
                    "bigip.connection.carrier",
                    "recovery needs the driver that owns this device-wide route",
                )
                .delivered(Delivery::MaybeDelivered),
            }));
        }
        let outcome = transactions.resolve(call, &unit, &run.0, &last.id, receipt.as_ref());
        self.tidy(call, transactions, shared, &unit, &last.id, &outcome);
        if !matches!(outcome, Outcome::NotCommitted { .. }) {
            return Ok(Some(outcome));
        }
        // A REST commit that was sent and proven lost ends the run: only a
        // new run of the program sends another one. The attempt is not marked
        // as revoked, so a stop before the end is recorded resolves it again.
        if let (
            Outcome::NotCommitted {
                proof: Proof::Revoked,
                ..
            },
            Some(Receipt::Rest { .. } | Receipt::Apply { .. }),
        ) = (&outcome, &receipt)
        {
            return Ok(Some(outcome));
        }
        transactions.revoke(call, &unit, receipt.as_ref())?;
        let mut record = shared.lock().map_err(store_problem)?;
        if let Some(a) = record.attempts.last_mut() {
            a.revoked = true;
        }
        self.store.put(&record)?;
        Ok(None)
    }

    /// After a commit of a unit that is not the last, counts it and gives
    /// true: the run goes on with the next unit.
    fn advance(&self, shared: &Mutex<RunRecord>, outcome: &Outcome) -> Result<bool, Problem> {
        if !matches!(outcome, Outcome::Committed { .. }) {
            return Ok(false);
        }
        let mut record = shared.lock().map_err(store_problem)?;
        if record.done + 1 >= record.units.len() {
            return Ok(false);
        }
        record.done += 1;
        record.committed_at = Some(now());
        record.doubt_since = None;
        record.late_request = None;
        self.store.put(&record)?;
        Ok(true)
    }

    /// The unit to submit now: the first after a fresh qualification, and
    /// each later unit of an apply cycle as it was approved. A refresh
    /// after the first commit would count the change of this run as a
    /// pending change of another writer; the fence of each unit protects it.
    fn next_unit(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
    ) -> Result<Result<Unit, Outcome>, Problem> {
        let later = {
            let record = shared.lock().map_err(store_problem)?;
            (record.done > 0).then(|| record.units.get(record.done).cloned())
        };
        match later {
            None => self.requalify(call, shared),
            Some(Some(unit)) => Ok(Ok(Unit::from_json(&unit)?)),
            Some(None) => Err(Problem::new(
                Class::Invalid,
                "bigip.run.units",
                "the run has no unit left to submit",
            )),
        }
    }

    /// Qualifies the approved edits again. Gives the unit to submit, or the
    /// outcome that ends the run without a submission.
    fn requalify(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
    ) -> Result<Result<Unit, Outcome>, Problem> {
        let (edits, approved, owner, run, request, exact_fences): (
            Vec<Edit>,
            Vec<Unit>,
            _,
            _,
            _,
            _,
        ) = {
            let record = shared.lock().map_err(store_problem)?;
            (
                record.edits.iter().filter_map(json_edit).collect(),
                record
                    .units
                    .iter()
                    .map(Unit::from_json)
                    .collect::<Result<_, _>>()?,
                record.owner.clone(),
                record.id.clone(),
                record.request_id.clone(),
                record.exact_fences,
            )
        };
        let authority = self.appliance.authority();
        let claimed = claims_against(self.store, authority, &edits, owner.as_deref(), Some(&run))?;
        let blocker = claimed
            .into_iter()
            .next()
            .or_else(|| self.as3_blocker(call, &edits, exact_fences));
        if let Some(cause) = blocker {
            return Ok(Err(Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause,
            }));
        }
        let approved_preview = Preview::from_units(approved.clone());
        let fresh = match self.appliance.refresh(call, &approved_preview, &edits) {
            Ok(fresh) => fresh,
            Err(cause) => {
                return Ok(Err(Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause,
                }));
            }
        };
        if !fresh.is_ready() {
            let cause = fresh.blockers.first().cloned().unwrap_or_else(|| {
                Problem::new(
                    Class::Stale,
                    "bigip.preview.changed",
                    "a required input is no longer available",
                )
            });
            return Ok(Err(Outcome::NotCommitted {
                proof: Proof::Stale,
                cause,
            }));
        }
        // The order of execution: the units of apply cycles before the
        // switch, as at admission.
        let units = match arrange_request(&request, fresh.units_for_execution()) {
            Ok((units, _)) => units,
            Err(cause) => {
                return Ok(Err(Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause,
                }));
            }
        };
        if units.is_empty() && fresh.blockers.is_empty() {
            return Ok(Err(Outcome::Satisfied {
                readback: bigip_adaptor::port::Evidence {
                    revision: None,
                    digest: None,
                    drift: vec![],
                    clear: vec![],
                    audit: None,
                },
            }));
        }
        if let Some(outcome) = self.stopped_by_other(call, shared, &units) {
            return Ok(Err(outcome));
        }
        Ok(reviewed_unit(
            approved.first(),
            units.into_iter().next(),
            exact_fences,
        )
        .ok_or_else(|| Outcome::NotCommitted {
            proof: Proof::Stale,
            cause: Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "a managed field, the footprint, the guarantee or a reviewed fence changed after admission",
            ),
        }))
    }

    fn as3_blocker(&self, call: &Call, edits: &[Edit], exact_fences: bool) -> Option<Problem> {
        let changed = changed_partitions(edits);
        let partitions = if exact_fences {
            self.appliance.fresh_as3_partitions(call, &changed)
        } else {
            self.appliance.as3_partitions(call, &changed)
        };
        partitions.blockers.into_iter().next().or_else(|| {
            if exact_fences {
                partitions.warnings.into_iter().next()
            } else {
                None
            }
        })
    }

    /// The outcome that ends a revert or a retry before its send, as
    /// [`Self::overtaken`] finds it.
    fn stopped_by_other(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        fresh: &[Unit],
    ) -> Option<Outcome> {
        let (proof, cause) = match self.overtaken(call, shared, fresh) {
            Ok(cause) => (Proof::Stale, cause?),
            Err(cause) => (Proof::NotSent, cause),
        };
        Some(Outcome::NotCommitted { proof, cause })
    }

    /// The problem of a revert or a retry whose starting point is not the
    /// state that the earlier run left. The admission of such a run reads the
    /// device late, so it can take the change of another writer as its
    /// baseline. The request names the earlier run, which also holds for a
    /// run that another process admitted.
    fn overtaken(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        fresh: &[Unit],
    ) -> Result<Option<Problem>, Problem> {
        let request = shared.lock().map_err(store_problem)?.request_id.clone();
        let earlier = |id: &str| {
            Ok::<_, Problem>(
                self.store
                    .get(id)?
                    .filter(|run| run.authority == self.appliance.authority()),
            )
        };
        let units = |run: &RunRecord| {
            let last = (run.done + 1).min(run.units.len());
            run.units[..last]
                .iter()
                .map(Unit::from_json)
                .collect::<Result<Vec<_>, _>>()
        };
        let stale = |message: String| {
            Problem::new(Class::Stale, "bigip.preview.changed", message)
                .device(self.appliance.authority())
        };
        if let Some(source) = reverted_run(&request) {
            let Some(source) = earlier(source)?.filter(|run| run.state.is_final()) else {
                return Ok(None);
            };
            let Some(writes) = self.appliance.writes() else {
                return Ok(None);
            };
            let changed = bigip_adaptor::port::overtaken(
                writes.source.as_ref(),
                call,
                &source.in_effect()?,
                &source.places(),
                fresh,
            )?;
            return Ok((!changed.is_empty()).then(|| {
                stale(format!(
                    "another writer changed {} after the run that this one reverts",
                    changed.join(", ")
                ))
            }));
        }
        if let Some(original) = request
            .strip_suffix("/retry")
            .filter(|_| self.estate.is_some())
        {
            let Some(original) = earlier(&run_id(original))?.filter(|run| {
                matches!(run.state, RunState::Refused | RunState::NotCommitted) && run.done == 0
            }) else {
                return Ok(None);
            };
            let same = units(&original)?
                .first()
                .zip(fresh.first())
                .is_none_or(|(old, new)| old.operations == new.operations);
            return Ok((!same).then(|| {
                stale(
                    "another writer changed the object after the run that this one retries".into(),
                )
            }));
        }
        Ok(None)
    }

    /// Drives a run until it has a final state or is in doubt.
    ///
    /// # Errors
    /// The problem of the store. Outcomes of the device are states of the run.
    pub fn drive(&self, call: &Call, run: &RunRef) -> Result<RunRecord, Problem> {
        self.drive_with(call, run, false)
    }

    /// Inspect one recorded attempt without sending a fresh unit or retrying
    /// a possible effect. If a run has never submitted, this returns its
    /// durable state without entering the forward executor.
    ///
    /// # Errors
    /// The problem of the journal, or missing access to the original route.
    pub fn inspect_attempt(&self, call: &Call, run: &RunRef) -> Result<RunRecord, Problem> {
        let record = self.status(run)?;
        if !record.is_open() || record.attempts.is_empty() && !record.can_seal_unstarted() {
            return Ok(record);
        }
        let guard = self.execution_guard(call, &record)?;
        let mut record = self.status(run)?;
        if guard.shared.is_some() && record.can_seal_unstarted() {
            self.release_created_reservations(&record)?;
            record.seal_unstarted();
            self.store.put(&record)?;
            return Ok(record);
        }
        let Some(last) = record
            .attempts
            .last()
            .filter(|attempt| attempt.index == record.done && !attempt.revoked && record.is_open())
        else {
            return Ok(record);
        };
        let transactions = self.appliance.writes().ok_or_else(|| {
            Problem::new(
                Class::Unsupported,
                "bigip.qualify.read-only",
                "the original inspection route is unavailable",
            )
        })?;
        let transactions = transactions.transactions.as_ref();
        let unit = Unit::from_json(&last.unit)?;
        if !transactions.owns(&unit) {
            return Err(Problem::new(
                Class::Unsupported,
                "bigip.connection.carrier",
                "inspect through the original delivery route",
            ));
        }
        let receipt = last.receipt.as_ref().and_then(Receipt::from_json);
        let outcome = transactions.resolve(call, &unit, &run.0, &last.id, receipt.as_ref());
        let switch = record.switch == Some(record.done);
        let shared = Mutex::new(record);
        self.settle_created_claims(&shared, &outcome)?;
        if switch && matches!(outcome, Outcome::Committed { .. }) {
            self.switched(&shared)?;
        }
        if self.advance(&shared, &outcome)? {
            return shared.into_inner().map_err(store_problem);
        }
        self.note_places(call, &shared, &outcome);
        self.end(call, &shared, transactions, &outcome)
    }

    fn drive_with(&self, call: &Call, run: &RunRef, proceed: bool) -> Result<RunRecord, Problem> {
        let record = self.status(run)?;
        if !proceed && !record.is_open() {
            return Ok(record);
        }
        let guard = self.execution_guard(call, &record)?;
        // Reread while the guards are held. A previous waiter may already
        // have resolved the same run and recorded its final state.
        let mut record = self.status(run)?;
        if record.typed_intent.is_some() || record.creation_claims.is_some() {
            let edits: Vec<_> = record.edits.iter().filter_map(json_edit).collect();
            check_typed_intent(
                record.typed_intent.as_deref(),
                record.owner.as_deref(),
                &edits,
                record.creation_claims.as_ref(),
            )?;
        }
        if proceed {
            if record.hold.is_none() {
                return Err(Problem::new(
                    Class::Conflict,
                    "bigip.run.not-prepared",
                    format!("run {run} does not wait before a switch"),
                ));
            }
            record.hold = None;
            if record.state == RunState::Prepared {
                record.state = RunState::Admitted;
            }
        }
        self.check_deferred_dispatch(call, &record)?;
        if !record.is_open() {
            return Ok(record);
        }
        self.check_unsettled(call, &record, &guard)?;
        if proceed {
            self.store.put(&record)?;
        }
        self.drive_locked(call, run, record)
    }

    fn drive_locked(
        &self,
        call: &Call,
        run: &RunRef,
        record: RunRecord,
    ) -> Result<RunRecord, Problem> {
        let closed = if record.attempts.is_empty() {
            None
        } else {
            estate::closed_stage(self.store, &record.id)?
        };
        let shared = Mutex::new(record);
        let transactions = &self
            .appliance
            .writes()
            .ok_or_else(|| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.qualify.read-only",
                    "no route for writes",
                )
            })?
            .transactions;
        let tx = transactions.as_ref();
        loop {
            // 1. An attempt with a possible effect is resolved first, never
            //    sent again.
            let switch = Self::at_switch(&shared)?;
            if let Some(outcome) = self.resolve_last(call, run, &shared, tx)? {
                self.settle_created_claims(&shared, &outcome)?;
                if switch && matches!(outcome, Outcome::Committed { .. }) {
                    self.switched(&shared)?;
                }
                if self.advance(&shared, &outcome)? {
                    continue;
                }
                return self.end(call, &shared, tx, &outcome);
            }
            if let Some(stage) = &closed {
                let ended = Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause: Problem::new(
                        Class::Cancelled,
                        "bigip.call.cancelled",
                        format!("a person ended the stage {stage}, so the run does not go on"),
                    ),
                };
                return self.end(call, &shared, tx, &ended);
            }
            // 2. The locks of a virtual transaction, before its first unit,
            //    and renewed before each later one.
            if let Some(outcome) = self.take_locks(call, &shared, tx)? {
                return self.end(call, &shared, tx, &outcome);
            }
            if Self::at_hold(&shared)? {
                let mut record = shared.lock().map_err(store_problem)?.clone();
                if record.state != RunState::Prepared {
                    record.state = RunState::Prepared;
                    record.held_until = record.hold.map(|limit| now() + limit);
                    self.store.put(&record)?;
                }
                return Ok(record);
            }
            if let Some(outcome) = self.renew_locks(call, &shared, tx)? {
                return self.end(call, &shared, tx, &outcome);
            }
            // 3. A fresh qualification against the approved edits.
            let unit = match self.next_unit(call, &shared)? {
                Ok(unit) if switch => Self::switch_unit(&shared, tx, unit)?,
                Ok(unit) => unit,
                Err(outcome) => return self.end(call, &shared, tx, &outcome),
            };
            if let Err(cause) = self.reserve_created_claims(&shared, &unit) {
                let refused = Outcome::NotCommitted {
                    proof: Proof::NotSent,
                    cause,
                };
                return self.end(call, &shared, tx, &refused);
            }
            // 4. Record the attempt before anything is sent, then submit one
            //    time.
            let attempt = {
                let mut record = shared.lock().map_err(store_problem)?;
                let attempt = format!("{}.{}", record.id, record.attempts.len() + 1);
                let index = record.done;
                record.attempts.push(AttemptRecord {
                    id: attempt.clone(),
                    unit: unit.to_json(),
                    receipt: None,
                    revoked: false,
                    index,
                });
                self.store.put(&record)?;
                attempt
            };
            tx.stage(call, &unit)?;
            let outcome = self.submit(call, tx, &shared, run, &unit, &attempt)?;
            self.tidy(call, tx, &shared, &unit, &attempt, &outcome);
            let outcome = self.audited(call, &shared, &unit, &attempt, outcome)?;
            self.settle_created_claims(&shared, &outcome)?;
            if switch && matches!(outcome, Outcome::Committed { .. }) {
                self.switched(&shared)?;
            }
            if self.advance(&shared, &outcome)? {
                continue;
            }
            self.note_places(call, &shared, &outcome);
            return self.end(call, &shared, tx, &outcome);
        }
    }

    /// Notes the places of new entries right after the commit of the last
    /// unit. Without them, a revert compares with what the run sent.
    fn note_places(&self, call: &Call, shared: &Mutex<RunRecord>, outcome: &Outcome) {
        let (Outcome::Committed { .. }, Some(writes)) = (outcome, self.appliance.writes()) else {
            return;
        };
        let units = |record: &RunRecord| -> Option<Vec<Unit>> {
            record
                .units
                .iter()
                .map(|unit| Unit::from_json(unit).ok())
                .collect()
        };
        let Some(units) = shared.lock().ok().and_then(|record| units(&record)) else {
            return;
        };
        let Ok(placed) = bigip_adaptor::port::placed(writes.source.as_ref(), call, &units) else {
            return;
        };
        if let Ok(mut record) = shared.lock() {
            record.placed = placed
                .iter()
                .map(bigip_adaptor::port::Expect::to_json)
                .collect();
        }
    }

    /// Submits one unit, with a last read of its baseline before the commit.
    fn submit(
        &self,
        call: &Call,
        tx: &dyn Transactions,
        shared: &Mutex<RunRecord>,
        run: &RunRef,
        unit: &Unit,
        attempt: &str,
    ) -> Result<Outcome, Problem> {
        // The baseline of a later unit is from the admission, and the units
        // before it changed the device since then.
        let first = shared.lock().map_err(store_problem)?.done == 0;
        let source = self.appliance.writes().map(|writes| &writes.source);
        let look = || match source {
            Some(source) => bigip_adaptor::port::unchanged(source.as_ref(), call, unit),
            None => Ok(()),
        };
        let recorder = StoreRecorder {
            store: self.store,
            run: shared,
            look: first.then_some(&look),
        };
        Ok(match tx.submit(call, unit, &run.0, attempt, &recorder) {
            Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause,
            } if cause.class == Class::Stale && cause.code == "bigip.preview.changed" => {
                Outcome::NotCommitted {
                    proof: Proof::Stale,
                    cause,
                }
            }
            outcome => outcome,
        })
    }

    /// Removes the temporary files of an attempt with an outcome, before the
    /// outcome is recorded: a recovery does it after a stop here. A failure does
    /// not change the outcome.
    fn tidy(
        &self,
        call: &Call,
        tx: &dyn Transactions,
        shared: &Mutex<RunRecord>,
        unit: &Unit,
        attempt: &str,
        outcome: &Outcome,
    ) {
        let receipt = shared.lock().ok().and_then(|record| {
            let mut attempts = record.attempts.iter();
            let one = attempts.find(|one| one.id == attempt)?;
            Receipt::from_json(one.receipt.as_ref()?)
        });
        let after = receipt.and_then(|one| tx.tidy(call, unit, attempt, &one, outcome));
        if let Some(after) = after {
            let recorder = StoreRecorder {
                store: self.store,
                run: shared,
                look: None,
            };
            // Without the record, the files are only not in the status.
            _ = recorder.receipt(attempt, &after);
        }
    }

    /// The outcome of a commit with no failure, audited when the policy of
    /// the run says so. A commit that a recovery settled has its audit.
    fn audited(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        unit: &Unit,
        attempt: &str,
        outcome: Outcome,
    ) -> Result<Outcome, Problem> {
        // Reauthentication through the replacement credential supplies the
        // readback. The ordinary session can still hold the old credential.
        if unit.route == bigip_planner::baseline::first_contact::ROUTE {
            return Ok(outcome);
        }
        let policy = shared.lock().map_err(store_problem)?.audit_policy;
        match &outcome {
            Outcome::Committed {
                attempt: winner,
                readback,
            } if policy == AuditPolicy::Always && readback.audit.is_none() => {
                let Some(writes) = self.appliance.writes() else {
                    return Ok(outcome);
                };
                // The generation of the readback of the commit: a later
                // write elsewhere is drift, not a fault of the commit.
                let audited = bigip_adaptor::audit::audit(
                    writes.source.as_ref(),
                    call,
                    unit,
                    attempt,
                    bigip_adaptor::audit::Settled::Fenced {
                        winner: winner.clone(),
                        generation: readback.revision,
                    },
                );
                Ok(match audited {
                    Outcome::Committed {
                        readback: mut audit,
                        ..
                    } => {
                        // Keep the evidence of the commit; add the audit.
                        let mut evidence = readback.clone();
                        evidence.audit = audit.audit.take();
                        Outcome::Committed {
                            attempt: winner.clone(),
                            readback: evidence,
                        }
                    }
                    // The commit is known. An audit that cannot read gives
                    // the commit without it.
                    _ => outcome,
                })
            }
            _ => Ok(outcome),
        }
    }

    /// Records the outcome of a run. A run that ends before its switch
    /// commits gives up its locks; a run in doubt keeps them until it
    /// settles.
    fn end(
        &self,
        call: &Call,
        shared: &Mutex<RunRecord>,
        tx: &dyn Transactions,
        outcome: &Outcome,
    ) -> Result<RunRecord, Problem> {
        if !matches!(outcome, Outcome::Committed { .. } | Outcome::InDoubt { .. }) {
            self.release_locks(call, shared, tx)?;
        }
        self.finish(shared, outcome)
    }

    fn finish(&self, shared: &Mutex<RunRecord>, outcome: &Outcome) -> Result<RunRecord, Problem> {
        let mut record = shared.lock().map_err(store_problem)?.clone();
        // A unit after the first of an apply cycle: the units before it are
        // on the device, such as a draft or a stored change not in effect.
        let (done, total) = (record.done, record.units.len());
        let fail = |record: &mut RunRecord, p: &Problem| {
            let mut message = if done > 0 {
                format!("after {done} of {total} units committed: {}", p.explained())
            } else {
                p.explained()
            };
            if let Some(units) = record.units.get(done..).filter(|_| done > 0)
                && matches!(record.state, RunState::NotCommitted | RunState::Refused)
            {
                message.push_str(&not_completed(units));
            }
            if let Some(left) = record.draft_left {
                message = format!("{message}; {}", left.explained());
            }
            record.cause = Some((p.code.clone(), message));
            record.cause_class = Some(p.class.as_str().to_owned());
            record.message_id.clone_from(&p.native.message_id);
        };
        record.proof = None;
        record.next_check = None;
        record.cause = None;
        record.cause_class = None;
        record.message_id = None;
        record.audit = None;
        match outcome {
            Outcome::Committed { attempt, readback } => {
                record.state = RunState::Committed;
                record.winner = Some(attempt.clone());
                record.committed_at = Some(now());
                record.readback.clone_from(&readback.digest);
                record.clear.clone_from(&readback.clear);
                if let Some(audit) = &readback.audit {
                    record.audit = Some(audit.to_json());
                    // The commit is the device's, but it does not show what
                    // the plan said: the run stops, and the program gets
                    // the audit.
                    if audit.verdict == Verdict::Integrity {
                        fail(&mut record, &bigip_adaptor::audit::integrity(audit));
                    }
                }
            }
            Outcome::Satisfied { readback } => {
                record.state = RunState::Satisfied;
                record.audit = readback.audit.as_ref().map(Audit::to_json);
            }
            Outcome::NotCommitted { proof, cause: c } => {
                record.state = RunState::NotCommitted;
                record.proof = Some(proof.as_str().to_owned());
                fail(&mut record, c);
            }
            Outcome::Refused { problem, .. } => {
                record.state = RunState::Refused;
                fail(&mut record, problem);
            }
            Outcome::LostRace { winner } => {
                record.state = RunState::LostRace;
                record.winner = Some(winner.clone());
            }
            Outcome::InDoubt {
                cause: c,
                next_check,
                ..
            } => {
                record.state = RunState::InDoubt;
                record.doubt_since.get_or_insert_with(now);
                record.next_check = next_check
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_secs());
                fail(&mut record, c);
            }
        }
        if record.state.is_final() {
            self.release_created_reservations(&record)?;
        }
        self.store.put(&record)?;
        Ok(record)
    }

    /// Continues every run without a final state, and removes what ended runs
    /// left: their locks, also one whose request had no reply, and the fences of
    /// the committed units that no late commit can still use.
    ///
    /// # Errors
    /// The problem of the store.
    pub fn recover(&self, call: &Call, late_commit: Duration) -> Result<Vec<RunRecord>, Problem> {
        let mut out = Vec::new();
        let mut runs = self.store.all()?;
        // Inspect possible effects before driving unopened runs that may
        // depend on those footprints being released.
        runs.sort_by_key(|run| !unsettled_effect(run));
        for record in runs {
            if record.authority != self.appliance.authority() {
                continue;
            }
            let run = RunRef(record.id.clone());
            let result = if record.state == RunState::Prepared {
                self.keep(call, &run).map(Some)
            } else if record.is_open() {
                self.drive(call, &run).map(Some)
            } else {
                self.clean_up(call, &run, &record, late_commit)
            };
            match result {
                Ok(Some(record)) => out.push(record),
                Ok(None) => {}
                Err(problem)
                    if problem.code == "bigip.lock.held"
                        && problem.operation.as_deref() == Some("execution.gate") => {}
                Err(problem) => return Err(problem),
            }
        }
        Ok(out)
    }

    /// Removes one kind of object that an ended run left on the device: a lock, a
    /// draft or its fences.
    fn clean_up(
        &self,
        call: &Call,
        run: &RunRef,
        record: &RunRecord,
        late_commit: Duration,
    ) -> Result<Option<RunRecord>, Problem> {
        if record.has_open_locks()
            && let Some(record) = self.release_left_locks(call, run, late_commit)?
        {
            return Ok(Some(record));
        }
        if record.draft_left == Some(DraftLeft::NotRemoved) {
            self.remove_left_draft(call, run)
        } else {
            self.reap(call, run, record, late_commit)
        }
    }

    /// Removes the fences of an ended run. Every attempt of the run is settled
    /// then, and a transaction of another program with the same baseline cannot
    /// commit any more once `late_commit` has passed since the last commit.
    fn reap(
        &self,
        call: &Call,
        run: &RunRef,
        record: &RunRecord,
        late_commit: Duration,
    ) -> Result<Option<RunRecord>, Problem> {
        let due = |record: &RunRecord| {
            record.keeps_fences()
                && record
                    .committed_at
                    .is_none_or(|t| now().saturating_sub(t) >= late_commit.as_secs())
        };
        if !due(record) {
            return Ok(None);
        }
        let guard = self.execution_guard(call, record)?;
        let mut record = self.status(run)?;
        if !due(&record) {
            return Ok(None);
        }
        self.check_unsettled(call, &record, &guard)?;
        // An older version did not record when the last unit committed.
        if record.committed_at.is_none() {
            record.committed_at = Some(now());
            self.store.put(&record)?;
            return Ok(None);
        }
        let transactions = &self
            .appliance
            .writes()
            .ok_or_else(|| {
                Problem::new(
                    Class::Unsupported,
                    "bigip.qualify.read-only",
                    "no route for writes",
                )
            })?
            .transactions;
        for attempt in record.fenced() {
            // A switch of several units has a fence for each.
            let unit = Unit::from_json(&attempt.unit)?;
            for one in unit.each() {
                transactions.release(call, one)?;
            }
        }
        record.released = true;
        self.store.put(&record)?;
        Ok(Some(record))
    }
}

/// True when every unit is part of one apply cycle: the stores, the draft
/// and the apply of one owner kind run in order in one run. Units of
/// separate objects need a virtual transaction.
fn one_cycle(units: &[Unit]) -> bool {
    let mut owners = units
        .iter()
        .map(|u| bigip_adaptor::cycle::cycle_of(&u.key.kind).map(|c| &c.owner));
    let Some(Some(first)) = owners.next() else {
        return false;
    };
    owners.all(|owner| owner == Some(first))
}

/// True when a new baseline changes a managed field, the footprint, the
/// guarantee or the route. A field that the program does not manage, such as
/// the session of a member that an operator disabled, is not material.
#[must_use]
pub fn material(old: &Unit, new: &Unit) -> bool {
    let footprint = |u: &Unit| u.writes();
    let other = |(old, new): (&String, &String)| old != new;
    old.key != new.key
        || old.route != new.route
        || old
            .driver
            .as_ref()
            .zip(new.driver.as_ref())
            .is_some_and(other)
        || old.guarantee != new.guarantee
        || old.operations != new.operations
        || old.needs != new.needs
        || footprint(old) != footprint(new)
        || old.joined.len() != new.joined.len()
        || old
            .joined
            .iter()
            .zip(&new.joined)
            .any(|(a, b)| material(a, b))
}

/// Whether two plans use the same fences for the same ordered units.
#[must_use]
pub fn same_fences(approved: &[Unit], current: &[Unit]) -> bool {
    fn scopes(units: &[Unit]) -> impl Iterator<Item = (&ObjectRef, &str)> {
        units
            .iter()
            .flat_map(Unit::each)
            .map(|unit| (&unit.key, unit.fence.as_str()))
    }
    scopes(approved).eq(scopes(current))
}

fn reviewed_unit(old: Option<&Unit>, fresh: Option<Unit>, exact_fences: bool) -> Option<Unit> {
    fresh.filter(|fresh| {
        old.is_some_and(|old| {
            !material(old, fresh)
                && (!exact_fences
                    || same_fences(std::slice::from_ref(old), std::slice::from_ref(fresh)))
        })
    })
}

/// The targets that the edits delete and that the read does not show. An object
/// stands for its parts.
#[must_use]
pub fn absent_deletes<'e>(preview: &Preview, edits: &'e [Edit]) -> Vec<&'e ObjectRef> {
    let absent = |key: &ObjectRef| {
        preview.differences.iter().any(|one| {
            one.key == *key
                && one.path.0.is_empty()
                && one.proposed == Proposed::Absent
                && one.classification == Classification::NoChange
        })
    };
    let keys: Vec<&ObjectRef> = edits
        .iter()
        .filter(|edit| matches!(edit, Edit::Delete { .. }))
        .map(Edit::key)
        .filter(|key| absent(key))
        .collect();
    let in_other = |key: &ObjectRef| {
        let owners = std::iter::successors(key.parent.as_deref(), |key| key.parent.as_deref());
        owners.into_iter().any(|owner| keys.contains(&owner))
    };
    keys.iter().filter(|key| !in_other(key)).copied().collect()
}

/// The targets that a revert deletes and that the device no longer shows.
fn gone(preview: &Preview, edits: &[Edit]) -> Vec<String> {
    let keys = absent_deletes(preview, edits);
    // The inverse has the last entry of the run first.
    keys.iter().rev().map(ToString::to_string).collect()
}

/// Whether the request reverts a run of the journal, or has a run already. An
/// object that such a request deletes can be absent.
///
/// # Errors
/// The problem of the store.
pub fn is_repeat(store: &dyn Store, request: &str) -> Result<bool, Problem> {
    if store.get(&run_id(request))?.is_some() {
        return Ok(true);
    }
    reverted_run(request).map_or(Ok(false), |run| Ok(store.get(run)?.is_some()))
}

/// What a revert that ended well did not find, as a problem for the program.
#[must_use]
pub fn not_found(run: &RunRecord) -> Option<Problem> {
    let ended = matches!(run.state, RunState::Committed | RunState::Satisfied);
    (ended && !run.gone.is_empty()).then(|| {
        Problem::new(
            Class::Stale,
            "bigip.revert.gone",
            format!(
                "the run made {}, and the device no longer shows it under this name: it was removed, or it stays on the device under another name",
                run.gone.join(", ")
            ),
        )
        .delivered(Delivery::Answered)
        .operation("adaptor.commit")
        .device(&run.authority)
    })
}

/// The problem that a final state gives to `commit`, or `None` for a commit.
#[must_use]
pub fn problem_of(run: &RunRecord) -> Option<Problem> {
    let (code, message) = run
        .cause
        .clone()
        .unwrap_or_else(|| ("bigip.run.failed".into(), "the run did not commit".into()));
    let class = match run.state {
        RunState::Committed if code == "bigip.audit.integrity" => Class::Integrity,
        RunState::Committed | RunState::Satisfied => return None,
        RunState::Refused => Class::Refused,
        RunState::LostRace => Class::Conflict,
        RunState::Stopped => Class::Cancelled,
        RunState::NotCommitted if code == "bigip.ownership.other" => Class::Conflict,
        RunState::NotCommitted if run.cause_class.as_deref() == Some(Class::Invalid.as_str()) => {
            Class::Invalid
        }
        RunState::NotCommitted
            if code == "bigip.preview.changed"
                || code.starts_with("bigip.preview")
                || run.proof.as_deref() == Some("stale") =>
        {
            Class::Stale
        }
        // The error of the cause, as errors.md says: a secret that the
        // carrier cannot protect is `denied`, not `unavailable`.
        RunState::InDoubt | RunState::NotCommitted => run
            .cause_class
            .as_deref()
            .map_or(Class::Unavailable, Class::parse),
        RunState::Admitted | RunState::Prepared => Class::Unavailable,
    };
    // A run that did not commit has the proof that no effect came: as for
    // an exchange that was not sent, the same request can go again.
    let delivery = match run.state {
        RunState::InDoubt => Delivery::MaybeDelivered,
        RunState::NotCommitted | RunState::Admitted | RunState::Prepared => Delivery::NotSent,
        _ => Delivery::Answered,
    };
    let mut problem = Problem::new(class, &code, message)
        .delivered(delivery)
        .operation("adaptor.commit");
    problem.native.message_id.clone_from(&run.message_id);
    Some(problem)
}

#[cfg(test)]
mod tests {
    use bigip_adaptor::codec::rest::access_apply_unit;
    use bigip_object::ObjectRef;
    use bigip_planner::Operation;

    use super::*;

    fn unit(change: Option<(Change, Change)>) -> Json {
        let mut unit = access_apply_unit(ObjectRef::new("ltm/pool", "/P/a"), None);
        if let Some((change, inverse)) = change {
            unit.route = "route:rest-object:1".into();
            unit.operations = vec![Operation {
                target: unit.key.clone(),
                field: None,
                change,
                inverse,
            }];
        }
        unit.to_json()
    }

    #[test]
    fn a_message_names_the_first_units_without_a_commit() {
        let create = || Change::Create(BTreeMap::new());
        let mut units = vec![
            unit(Some((create(), Change::Delete))),
            unit(Some((Change::Delete, create()))),
            unit(None),
        ];
        assert_eq!(
            not_completed(&units),
            "; not completed: create ltm pool /P/a, delete ltm pool /P/a, apply ltm pool /P/a"
        );
        units.resize(7, unit(None));
        assert!(not_completed(&units).ends_with(", and 2 more"));
        assert_eq!(not_completed(&[]), "");
    }
}

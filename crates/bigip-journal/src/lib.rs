// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Encrypted checkpoints on a local disk, for coordinators that share one
//! store.
//!
//! The store uses Unix file permissions and locks, so this package is empty on
//! other platforms.

#![cfg(unix)]

use std::{collections::BTreeMap, fmt, fs::File, io, os::unix::fs::MetadataExt, path::Path};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bigip_orchestrator::estate::{
    Backend, BackendError, DeployError, Journal, JournalStore, Mode, Pending, Plan,
    VirtualTransaction,
};
use redb::{
    Database, Durability, ReadableTable, ReadableTableMetadata, TableDefinition,
    backends::FileBackend,
};
use ring::{
    aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use rustix::{
    fs::{Mode as FileMode, OFlags, open, openat},
    process::geteuid,
};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const RECORDS: TableDefinition<&str, &[u8]> = TableDefinition::new("bigip_estate_checkpoints_v1");
const CLAIMS: TableDefinition<&str, &str> = TableDefinition::new("bigip_estate_claims_v1");
const KEY_CHECK: &str = "key_check_v1";
const STORE_LABEL: &[u8] = b"BIG-IP estate journal key v1";
const MAX_CHECKPOINT: usize = 32 * 1024 * 1024;
const NONCE_BYTES: usize = 12;

/// A coordinator session with an encrypted local database.
///
/// All processes must use the same private directory on a local file system.
/// After an interruption, the database keeps the claims of a plan until you
/// resume the plan or roll it back.
///
/// The database does not protect the appliance, so the backend must still
/// qualify each write.
pub struct DurableJournal<'a> {
    plan: &'a Plan,
    journal: Journal,
    store: Store,
}

/// Leaves out the key and the saved configuration, which can contain secrets.
impl fmt::Debug for DurableJournal<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DurableJournal")
            .field("application", &self.plan.application())
            .field("revision", &self.plan.revision())
            .field("mode", &self.journal.mode())
            .finish_non_exhaustive()
    }
}

struct Store {
    database: Database,
    cipher: LessSafeKey,
    identity: String,
    authorities: BTreeMap<String, String>,
    failed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Checkpoint {
    OpenNew,
    Resume,
    Update,
}

/// The reason that a journal did not open or did not write a checkpoint. The
/// text does not contain the source, so a report must include both.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum JournalError {
    #[error("the journal needs a private directory and database owned by the current user")]
    InsecureStorage,
    #[error("the journal storage failed")]
    Io(#[from] io::Error),
    #[error("the journal database failed")]
    Database(#[source] redb::Error),
    #[error("the journal key is incorrect or the checkpoint is damaged")]
    Authentication,
    #[error("unable to encrypt the journal checkpoint")]
    Encryption,
    #[error("journal checkpoint exceeds the size limit")]
    TooLarge,
    #[error("the stored checkpoint belongs to a different plan")]
    WrongPlan,
    #[error("authority {0} is claimed by an unresolved estate plan")]
    AuthorityClaimed(String),
    /// A decoding error has no source here, because its text can contain a value
    /// from the configuration.
    #[error("journal checkpoint or authority claims are inconsistent")]
    InvalidCheckpoint,
}

impl<'a> DurableJournal<'a> {
    /// Opens or resumes a plan.
    ///
    /// Keep the key in a secret store, and use the same key after a restart.
    ///
    /// # Errors
    /// Returns an error if:
    ///
    /// - the storage is not private, or the key is wrong
    /// - the checkpoint is for a different plan
    /// - a different plan has a claim on an authority.
    pub fn open(directory: &Path, plan: &'a Plan, key: &[u8; 32]) -> Result<Self, JournalError> {
        let database = open_database(directory)?;
        let cipher = LessSafeKey::new(
            UnboundKey::new(&CHACHA20_POLY1305, key).map_err(|_| JournalError::Encryption)?,
        );
        let store = Store {
            database,
            cipher,
            identity: digest(&["plan", plan.application(), plan.revision()]),
            authorities: plan
                .steps()
                .iter()
                .map(|step| {
                    let authority = &step.object.id.authority;
                    (authority.clone(), digest(&["authority", authority]))
                })
                .collect(),
            failed: false,
        };
        let (journal, checkpoint) = match store.read()? {
            Some(journal) => (journal, Checkpoint::Resume),
            None => (Journal::new(plan), Checkpoint::OpenNew),
        };
        if !journal.matches_plan(plan) {
            return Err(JournalError::WrongPlan);
        }
        store.commit(&journal, checkpoint)?;
        Ok(Self {
            plan,
            journal,
            store,
        })
    }

    #[must_use]
    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    /// Applies or resumes the plan through the backend.
    ///
    /// # Errors
    /// Returns a coordinator or checkpoint error. After a storage error, open
    /// the journal again to get the last checkpoint on disk.
    pub fn apply(&mut self, backend: &mut impl Backend) -> Result<(), DeployError> {
        self.store.ensure_usable()?;
        VirtualTransaction::new(self.plan, backend, &mut self.store).apply(&mut self.journal)
    }

    /// Rolls back the plan, and returns the objects that are still pending. The
    /// caller must reconcile those.
    ///
    /// # Errors
    /// Returns a coordinator or checkpoint error.
    pub fn rollback(&mut self, backend: &mut impl Backend) -> Result<Vec<Pending>, DeployError> {
        self.store.ensure_usable()?;
        VirtualTransaction::new(self.plan, backend, &mut self.store).rollback(&mut self.journal)
    }
}

impl Store {
    fn ensure_usable(&self) -> Result<(), DeployError> {
        if self.failed {
            Err(DeployError::Storage(
                "reopen the journal after a failed checkpoint".into(),
            ))
        } else {
            Ok(())
        }
    }

    fn read(&self) -> Result<Option<Journal>, JournalError> {
        let transaction = self.database.begin_write().map_err(database_error)?;
        let journal;
        {
            let mut records = transaction.open_table(RECORDS).map_err(database_error)?;
            let empty_store = match records.get(KEY_CHECK).map_err(database_error)? {
                Some(check) => {
                    let decoded = self.decrypt(KEY_CHECK, check.value())?;
                    if decoded.as_slice() != STORE_LABEL {
                        return Err(JournalError::Authentication);
                    }
                    false
                }
                None if records.is_empty().map_err(database_error)? => true,
                None => return Err(JournalError::Authentication),
            };
            if empty_store {
                let check = self.encrypt(KEY_CHECK, STORE_LABEL.to_vec())?;
                records
                    .insert(KEY_CHECK, check.as_slice())
                    .map_err(database_error)?;
            }
            journal = records
                .get(self.identity.as_str())
                .map_err(database_error)?
                .map(|record| {
                    let decoded = self.decrypt(&self.identity, record.value())?;
                    serde_json::from_slice(&decoded).map_err(|_| JournalError::InvalidCheckpoint)
                })
                .transpose()?;
        }
        transaction.commit().map_err(database_error)?;
        Ok(journal)
    }

    fn commit(&self, journal: &Journal, checkpoint: Checkpoint) -> Result<(), JournalError> {
        let encoded = if checkpoint == Checkpoint::Resume {
            None
        } else {
            let payload =
                serde_json::to_vec(journal).map_err(|_| JournalError::InvalidCheckpoint)?;
            Some(self.encrypt(&self.identity, payload)?)
        };
        let mut transaction = self.database.begin_write().map_err(database_error)?;
        transaction
            .set_durability(Durability::Immediate)
            .map_err(database_error)?;
        {
            let mut claims = transaction.open_table(CLAIMS).map_err(database_error)?;
            let terminal = matches!(journal.mode(), Mode::Complete | Mode::RolledBack);
            for (authority, key) in &self.authorities {
                let claimant = claims.get(key.as_str()).map_err(database_error)?;
                if claimant
                    .as_ref()
                    .is_some_and(|claim| claim.value() != self.identity)
                {
                    return Err(JournalError::AuthorityClaimed(authority.clone()));
                }
                if (checkpoint == Checkpoint::Resume && !terminal && claimant.is_none())
                    || (checkpoint == Checkpoint::OpenNew && claimant.is_some())
                {
                    return Err(JournalError::InvalidCheckpoint);
                }
                drop(claimant);
                if terminal {
                    claims.remove(key.as_str()).map_err(database_error)?;
                } else {
                    claims
                        .insert(key.as_str(), self.identity.as_str())
                        .map_err(database_error)?;
                }
            }
            if let Some(encoded) = encoded {
                let mut records = transaction.open_table(RECORDS).map_err(database_error)?;
                records
                    .insert(self.identity.as_str(), encoded.as_slice())
                    .map_err(database_error)?;
            }
        }
        transaction.commit().map_err(database_error)
    }

    fn encrypt(&self, label: &str, plaintext: Vec<u8>) -> Result<Zeroizing<Vec<u8>>, JournalError> {
        let mut plaintext = Zeroizing::new(plaintext);
        if plaintext.len() > MAX_CHECKPOINT {
            return Err(JournalError::TooLarge);
        }
        let mut nonce = [0; NONCE_BYTES];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| JournalError::Encryption)?;
        self.cipher
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(label.as_bytes()),
                &mut *plaintext,
            )
            .map_err(|_| JournalError::Encryption)?;
        let mut encoded = Zeroizing::new(nonce.to_vec());
        encoded.extend_from_slice(&plaintext);
        Ok(encoded)
    }

    fn decrypt(&self, label: &str, encoded: &[u8]) -> Result<Zeroizing<Vec<u8>>, JournalError> {
        if encoded.len() > MAX_CHECKPOINT + NONCE_BYTES + CHACHA20_POLY1305.tag_len() {
            return Err(JournalError::TooLarge);
        }
        let (nonce, ciphertext) = encoded
            .split_at_checked(NONCE_BYTES)
            .ok_or(JournalError::Authentication)?;
        let nonce =
            Nonce::try_assume_unique_for_key(nonce).map_err(|_| JournalError::Authentication)?;
        let mut decoded = Zeroizing::new(ciphertext.to_vec());
        let length = self
            .cipher
            .open_in_place(nonce, Aad::from(label.as_bytes()), &mut decoded)
            .map_err(|_| JournalError::Authentication)?
            .len();
        decoded.truncate(length);
        Ok(decoded)
    }
}

impl JournalStore for Store {
    fn checkpoint(&mut self, journal: &Journal) -> Result<(), BackendError> {
        self.ensure_usable()?;
        let result = self.commit(journal, Checkpoint::Update);
        self.failed = result.is_err();
        Ok(result?)
    }
}

fn digest(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part.len().to_string());
        hash.update([0]);
        hash.update(part.as_bytes());
    }
    URL_SAFE_NO_PAD.encode(hash.finalize())
}

fn database_error(error: impl Into<redb::Error>) -> JournalError {
    JournalError::Database(error.into())
}

fn open_database(directory: &Path) -> Result<Database, JournalError> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let directory = File::from(open(directory, flags, FileMode::empty()).map_err(io::Error::from)?);
    let meta = directory.metadata()?;
    let owner = geteuid().as_raw();
    if meta.mode() & 0o077 != 0 || meta.uid() != owner {
        return Err(JournalError::InsecureStorage);
    }
    let flags =
        OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let file = File::from(
        openat(
            &directory,
            "estate-journal.redb",
            flags,
            FileMode::RUSR | FileMode::WUSR,
        )
        .map_err(io::Error::from)?,
    );
    let meta = file.metadata()?;
    if !meta.is_file() || meta.mode() & 0o077 != 0 || meta.uid() != owner || meta.nlink() != 1 {
        return Err(JournalError::InsecureStorage);
    }
    let database = Database::builder()
        .create_with_backend(FileBackend::new(file))
        .map_err(database_error)?;
    directory.sync_all()?;
    Ok(database)
}

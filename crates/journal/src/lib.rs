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

/// An encrypted local store of one record, with claims on its authorities.
///
/// All processes must use the same private directory on a local file system.
/// After an interruption, the database keeps the claims of a record until it
/// reaches a terminal state.
///
/// The database does not protect the appliance, so the backend must still
/// qualify each write.
pub struct Store {
    database: Database,
    cipher: LessSafeKey,
    identity: String,
    authorities: BTreeMap<String, String>,
    failed: bool,
}

/// Leaves out the key and the record, which can contain secrets.
impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("authorities", &self.authorities.keys())
            .finish_non_exhaustive()
    }
}

/// Why a record is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checkpoint {
    /// A new record: no authority may have a claim yet.
    OpenNew,
    /// The record that was read again: the claims must still be there.
    Resume,
    /// A change of the record.
    Update,
}

#[derive(Clone, Copy)]
enum RecordCheck<'a> {
    Unconditional,
    Expected(Option<&'a [u8]>),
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

impl Store {
    /// Opens the store in a private directory for one record and the
    /// authorities that it claims.
    ///
    /// # Errors
    /// Returns an error if the storage is not private or cannot open.
    pub fn open<'a>(
        directory: &Path,
        key: &[u8; 32],
        identity: &[&str],
        authorities: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, JournalError> {
        let database = open_database(directory)?;
        let cipher = LessSafeKey::new(
            UnboundKey::new(&CHACHA20_POLY1305, key).map_err(|_| JournalError::Encryption)?,
        );
        Ok(Self {
            database,
            cipher,
            identity: digest(identity),
            authorities: authorities
                .into_iter()
                .map(|authority| (authority.to_owned(), digest(&["authority", authority])))
                .collect(),
            failed: false,
        })
    }

    /// True after a write failed. Open the store again to read the last record
    /// on disk.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Reads the record, and checks the key.
    ///
    /// # Errors
    /// Returns an error for a wrong key or a damaged store.
    pub fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, JournalError> {
        let transaction = self.database.begin_write().map_err(database_error)?;
        let journal;
        {
            let mut records = transaction.open_table(RECORDS).map_err(database_error)?;
            self.authenticate(&mut records)?;
            journal = records
                .get(self.identity.as_str())
                .map_err(database_error)?
                .map(|record| self.decrypt(&self.identity, record.value()))
                .transpose()?;
        }
        transaction.commit().map_err(database_error)?;
        Ok(journal)
    }

    /// Writes the record and the claims in one durable transaction. A
    /// terminal record releases the claims.
    ///
    /// # Errors
    /// Returns an error if a different record claims an authority, or the
    /// storage fails.
    pub fn commit(
        &mut self,
        payload: &[u8],
        terminal: bool,
        checkpoint: Checkpoint,
    ) -> Result<(), JournalError> {
        let result = self.write(payload, terminal, checkpoint, RecordCheck::Unconditional);
        if checkpoint == Checkpoint::Update {
            self.failed = result.is_err();
        }
        result.map(|_| ())
    }

    /// Check the exact prior plaintext and commit the new record with the
    /// configured authority claims in one transaction. A mismatch has no effect.
    ///
    /// # Errors
    ///
    /// Fails if the store cannot prove its committed state. After a storage
    /// error, reopen before using an observation or attempting another commit.
    pub fn commit_if(
        &mut self,
        expected: Option<&[u8]>,
        payload: &[u8],
        terminal: bool,
    ) -> Result<bool, JournalError> {
        if self.failed {
            return Err(JournalError::InvalidCheckpoint);
        }
        let checkpoint = if expected.is_some() {
            Checkpoint::Update
        } else {
            Checkpoint::OpenNew
        };
        let result = self.write(
            payload,
            terminal,
            checkpoint,
            RecordCheck::Expected(expected),
        );
        self.failed = result.is_err();
        result
    }

    fn authenticate(&self, records: &mut redb::Table<'_, &str, &[u8]>) -> Result<(), JournalError> {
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
        Ok(())
    }

    fn write(
        &self,
        payload: &[u8],
        terminal: bool,
        checkpoint: Checkpoint,
        record_check: RecordCheck<'_>,
    ) -> Result<bool, JournalError> {
        let encoded = if checkpoint == Checkpoint::Resume {
            None
        } else {
            Some(self.encrypt(&self.identity, payload.to_vec())?)
        };
        let mut transaction = self.database.begin_write().map_err(database_error)?;
        transaction
            .set_durability(Durability::Immediate)
            .map_err(database_error)?;
        {
            if let RecordCheck::Expected(expected) = record_check {
                let mut records = transaction.open_table(RECORDS).map_err(database_error)?;
                self.authenticate(&mut records)?;
                let current = records
                    .get(self.identity.as_str())
                    .map_err(database_error)?
                    .map(|record| self.decrypt(&self.identity, record.value()))
                    .transpose()?;
                if current.as_ref().map(|bytes| bytes.as_slice()) != expected {
                    return Ok(false);
                }
            }
            let mut claims = transaction.open_table(CLAIMS).map_err(database_error)?;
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
        transaction.commit().map_err(database_error)?;
        Ok(true)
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

/// The digest that names a record or a claim.
#[must_use]
pub fn digest(parts: &[&str]) -> String {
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

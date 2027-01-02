// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::path::Path;

use bigip_journal::Store;

use super::{ConditionalStore, StorageError};

/// Reference Unix history backed by the existing encrypted journal's exclusive
/// writer. All participants in the conflict domain must open the same path.
#[derive(Debug)]
pub struct LocalStore {
    store: Store,
}

impl LocalStore {
    /// Open the one estate history record in this journal. Pass the configured
    /// authorities when coexisting with legacy plan execution in this journal.
    ///
    /// # Errors
    ///
    /// Rejects invalid storage or an unavailable exclusive writer.
    pub fn open<'a>(
        directory: &Path,
        key: &[u8; 32],
        authorities: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, StorageError> {
        Ok(Self {
            store: Store::open(directory, key, &["estate-sdk-history/v1"], authorities)?,
        })
    }
}

impl ConditionalStore for LocalStore {
    fn read(&mut self) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.store.read()?.map(|record| record.to_vec()))
    }

    fn compare_and_commit(
        &mut self,
        prior: Option<&[u8]>,
        image: &[u8],
    ) -> Result<bool, StorageError> {
        Ok(self.store.commit_if(prior, image, false)?)
    }
}

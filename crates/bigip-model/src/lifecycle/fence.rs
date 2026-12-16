// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Fences that let only one writer use an object revision.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use super::{CheckedChange, Observation};

/// A small object that only one writer can create on the appliance.
///
/// Create it before the protected change, in the same transaction. Keep it
/// while a writer can use the same observation again.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CooperativeFence {
    name: String,
}

/// The position that an appliance gave to one command of a transaction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueueReceipt {
    /// The transaction that holds the command.
    pub transaction: u64,
    /// The position at which the command runs.
    pub evaluation_order: u64,
    /// The appliance's ID for the command.
    pub command_id: u64,
}

impl CooperativeFence {
    /// The name of the object that represents this fence on the appliance.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl QueueReceipt {
    /// Makes sure that the appliance runs this command, a fence, before the
    /// protected change.
    ///
    /// # Errors
    /// Returns an error if the receipts are from different transactions or the
    /// order is wrong.
    pub fn check_before(&self, change: &Self) -> Result<(), FenceError> {
        if self.transaction == change.transaction
            && self.command_id != change.command_id
            && self.evaluation_order < change.evaluation_order
        {
            Ok(())
        } else {
            Err(FenceError::UnverifiedOrder)
        }
    }
}

/// The reason that a fence is not possible or not safe.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FenceError {
    /// The observation has no revision.
    #[error("cooperative fencing needs a verified object revision")]
    UnversionedObservation,
    /// The object is absent, but the authority gave no revision for that fact.
    #[error("creation needs a verified absence epoch")]
    UnversionedAbsence,
    /// The identity cannot be encoded.
    #[error("cannot encode cooperative fence identity")]
    Encoding(#[from] serde_json::Error),
    /// The fence is not before the change in the same transaction.
    #[error("the queue did not place the fence before the mutation in one transaction")]
    UnverifiedOrder,
}

impl CheckedChange<'_> {
    /// Returns the fence for this object and revision.
    ///
    /// The owner and the new value do not change the name. Thus two writers
    /// that start from the same revision try to create the same fence, and only
    /// one succeeds.
    ///
    /// # Errors
    /// Returns an error if the observation has no revision.
    pub fn cooperative_fence(&self) -> Result<CooperativeFence, FenceError> {
        let (state, revision) = match self.expected {
            Observation::Present { revision, .. } => ("present", revision),
            Observation::VersionedAbsent { revision } => ("absent", revision),
            Observation::Absent => return Err(FenceError::UnversionedAbsence),
            Observation::Unknown => return Err(FenceError::UnversionedObservation),
        };
        if revision.trim().is_empty() {
            return Err(FenceError::UnversionedObservation);
        }
        let identity =
            serde_json::to_vec(&("tcl-lsp-cooperative-fence-v1", self.object, state, revision))?;
        let digest = URL_SAFE_NO_PAD.encode(Sha256::digest(identity));
        Ok(CooperativeFence {
            name: format!("tcl_lsp_fence_{digest}"),
        })
    }
}

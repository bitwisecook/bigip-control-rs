// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Revision-scoped identities for cooperative transaction fences.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use super::{CheckedChange, Observation};

/// One fence creation must precede the protected mutation in the same
/// appliance transaction. Retain the fence while the baseline is reusable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CooperativeFence {
    name: String,
}

/// Where an appliance queued one command of a transaction.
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

    /// Verify that the appliance queued this fence before the protected change.
    ///
    /// # Errors
    /// Returns an error if acknowledgements disagree about the transaction or order.
    pub fn check_queue_order(
        fence: impl Into<QueueReceipt>,
        mutation: impl Into<QueueReceipt>,
    ) -> Result<(), FenceError> {
        let (fence, mutation) = (fence.into(), mutation.into());
        if fence.transaction == mutation.transaction
            && fence.command_id != mutation.command_id
            && fence.evaluation_order < mutation.evaluation_order
        {
            Ok(())
        } else {
            Err(FenceError::UnverifiedOrder)
        }
    }
}

/// Why a fence could not be made or trusted.
#[derive(Debug, thiserror::Error, Eq, PartialEq)]
pub enum FenceError {
    /// The baseline has no revision.
    #[error("cooperative fencing needs a verified object revision")]
    UnversionedObservation,
    /// The object was absent, but the authority gave no revision for that.
    #[error("creation needs a verified absence epoch")]
    UnversionedAbsence,
    /// The identity could not be encoded.
    #[error("cannot encode cooperative fence identity")]
    Encoding,
    /// The fence was not queued ahead of the change in the same transaction.
    #[error("the queue did not place the fence before the mutation in one transaction")]
    UnverifiedOrder,
}

impl CheckedChange<'_> {
    /// Derive the same fence for competing writes against the same object and
    /// authoritative revision, regardless of the owner or intended value.
    ///
    /// # Errors
    /// Returns an error if the baseline lacks a verified revision or epoch.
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
            serde_json::to_vec(&("tcl-lsp-cooperative-fence-v1", self.object, state, revision))
                .map_err(|_| FenceError::Encoding)?;
        let digest = URL_SAFE_NO_PAD.encode(Sha256::digest(identity));
        Ok(CooperativeFence {
            name: format!("tcl_lsp_fence_{digest}"),
        })
    }
}

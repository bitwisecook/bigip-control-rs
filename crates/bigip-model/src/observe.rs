// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read objects without knowing which driver answers.
//!
//! Planning code takes an [`ObservationSource`]. Device sessions and archives
//! implement it, so a planner needs no network code.

use serde::Serialize;
use serde_json::Value;

use crate::lifecycle::{ObjectId, Observation};

/// Which appliance answered, and the software that it runs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DeviceIdentity {
    /// The appliance's name in its device group.
    pub member: String,
    /// The BIG-IP version, for example `21.0.0`.
    pub version: String,
    /// The build of that version.
    pub build: String,
}

/// A read that failed. It says nothing about whether the object exists.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct ReadFailure {
    /// What went wrong.
    pub message: String,
    /// How the driver classifies the failure, when it can.
    pub class: Option<String>,
    /// How far the request got, when the driver knows.
    pub delivery: Option<String>,
}

impl ReadFailure {
    /// A failure with no class and no detail about delivery.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            class: None,
            delivery: None,
        }
    }
}

/// Something that can read the managed fields of one object.
pub trait ObservationSource {
    /// Read the fields named in `projection` through the authority's writer.
    ///
    /// # Errors
    /// Returns the failure when the read cannot complete, or when the source is
    /// bound to another writer.
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadFailure>;
}

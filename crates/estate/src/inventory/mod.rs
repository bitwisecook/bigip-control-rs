// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Scoped, immutable inventory observations and conditional publication.

mod publication;
mod read;

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use crate::definitions::Digest;

pub use publication::{Batch, Head, Manifest, PartReceipt, ProducerGrant, Publication, Stage};
pub use read::{Coverage, Cursor, Lookup, Page, Query, ReadGrant, Visibility};

/// Running, saved, captured and probe observations have distinct meanings.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum View {
    Running,
    Saved,
    Capture,
    Runtime,
}

/// A named source and exact domain for inventory and access checks.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Domain {
    pub source: String,
    pub tenant: String,
    pub site: String,
    pub authority: String,
    pub view: View,
    pub kind: String,
}

/// Unique identity within a domain. A replacement appliance has a new
/// incarnation even if its display name and native objects are the same.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Key {
    pub member_incarnation: String,
    pub partition: String,
    pub native_id: String,
}

/// Time in seconds from the Unix epoch, provided by the caller.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Deserialize, Serialize)]
pub struct Time(pub u64);

/// Closed UTC uncertainty interval. Both ends must fit inside a credential,
/// approval or retention window before that window can authorize use.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct UtcInterval {
    earliest: Time,
    latest: Time,
}

impl UtcInterval {
    #[must_use]
    pub fn new(earliest: Time, latest: Time) -> Option<Self> {
        (earliest <= latest).then_some(Self { earliest, latest })
    }

    #[must_use]
    pub const fn bounds(self) -> (Time, Time) {
        (self.earliest, self.latest)
    }

    /// Check the entire observed interval against a half-open validity window.
    #[must_use]
    pub fn within(self, valid_from: Time, valid_until: Time) -> bool {
        valid_from <= self.earliest && self.latest < valid_until
    }
}

/// Identity and applicable evidence period of one acquisition.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Origin {
    pub source_incarnation: String,
    pub revision: String,
    pub decoder: String,
    pub decoder_version: String,
    pub opened: Time,
    pub closed: Time,
    pub expires: Time,
}

/// One scoped inventory row as supplied by the producer. Hidden material
/// remains behind the access checks of a read.
#[derive(Clone, Eq, PartialEq, Serialize)]
pub struct Row {
    pub domain: Domain,
    pub key: Key,
    pub revision: String,
    pub observed: Time,
    pub fields: BTreeMap<String, Value>,
    pub edges: BTreeSet<Edge>,
}

impl std::fmt::Debug for Row {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Row")
            .field("key", &self.key)
            .field("revision", &self.revision)
            .field("observed", &self.observed)
            .finish_non_exhaustive()
    }
}

/// A relationship within the current inventory domain. Both ends need read
/// authority before the relationship can be disclosed.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Edge {
    pub relation: String,
    pub destination: Key,
}

/// Immutable snapshot identity. Possession of a pin grants no read authority.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Pin {
    domain: Domain,
    generation: u64,
    manifest: Digest,
}

impl Pin {
    #[must_use]
    pub const fn domain(&self) -> &Domain {
        &self.domain
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

/// Embedded reference inventory. Its operations are synchronous and each
/// publication changes the index and its head together.
#[derive(Default)]
pub struct Inventory {
    producers: BTreeMap<Domain, ProducerGrant>,
    readers: BTreeMap<String, ReadGrant>,
    current: BTreeMap<Domain, u64>,
    stages: BTreeMap<Domain, publication::Pending>,
    published: BTreeMap<(Domain, u64), publication::Snapshot>,
    heads: BTreeMap<Domain, Pin>,
    complete: BTreeMap<Domain, Pin>,
}

impl std::fmt::Debug for Inventory {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Inventory").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum InventoryError {
    #[error("inventory scope or projection is not available to this grant")]
    Denied,
    #[error("inventory generation or expected head changed")]
    Stale,
    #[error("inventory cursor does not match the current authorised query")]
    Cursor,
    #[error("inventory manifest or staged content conflicts")]
    Conflict,
    #[error("inventory input violates the scoped record contract")]
    Invalid,
    #[error("inventory content does not have a canonical wire representation")]
    Encoding,
    #[error("no matching published inventory")]
    Missing,
    #[error("inventory observation window expired")]
    Expired,
}

impl From<serde_json::Error> for InventoryError {
    fn from(_: serde_json::Error) -> Self {
        Self::Encoding
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use serde::Serialize;

use super::{Domain, Inventory, InventoryError, Key, Origin, Pin, Row, Time};
use crate::definitions::{Digest, digest_payload};

const MAX_PART_ROWS: usize = 2048;
const MAX_BATCHES: usize = 256;

/// A source producer and the validity of its issue epoch for one domain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProducerGrant {
    pub principal: String,
    pub epoch: u64,
    pub expires: Time,
}

/// Publication identifiers are scoped to a producer, access epoch and
/// monotonically issued source generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stage {
    domain: Domain,
    generation: u64,
    producer: ProducerGrant,
}

/// A captured part, including coverage and the exact observed rows. The
/// receipt is computed from its content before staging.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Batch {
    rows: BTreeMap<Key, Row>,
    facets: BTreeSet<String>,
    complete: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PartReceipt {
    content: Digest,
    rows: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Publication {
    Complete,
    Partial,
}

/// The intended immutable parts and coverage supplied by the publisher.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Manifest {
    pub origin: Origin,
    pub parts: BTreeMap<String, PartReceipt>,
    pub coverage: Publication,
}

/// Choose between the latest published state and the last complete observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Head {
    Latest,
    Complete,
}

pub(super) struct Pending {
    stage: Stage,
    expected: Option<Pin>,
    parts: BTreeMap<String, (PartReceipt, Batch)>,
}

pub(super) struct Snapshot {
    pub(super) pin: Pin,
    stage: Stage,
    pub(super) manifest: Manifest,
    pub(super) rows: BTreeMap<Key, Row>,
    pub(super) facets: BTreeSet<String>,
}

impl Batch {
    /// Build a checked batch before staging.
    ///
    /// # Errors
    ///
    /// Rejects excessive batch size, duplicate row keys and invalid identities.
    pub fn new(
        rows: impl IntoIterator<Item = Row>,
        facets: BTreeSet<String>,
        coverage: Publication,
    ) -> Result<Self, InventoryError> {
        let mut indexed = BTreeMap::new();
        for row in rows {
            if indexed.len() >= MAX_PART_ROWS
                || row.key.member_incarnation.is_empty()
                || row.key.native_id.is_empty()
                || row.revision.is_empty()
                || (coverage == Publication::Complete
                    && !facets.iter().all(|facet| row.fields.contains_key(facet)))
            {
                return Err(InventoryError::Invalid);
            }
            if indexed.insert(row.key.clone(), row).is_some() {
                return Err(InventoryError::Conflict);
            }
        }
        Ok(Self {
            rows: indexed,
            facets,
            complete: coverage == Publication::Complete,
        })
    }

    /// Compute the receipt expected by a manifest.
    ///
    /// # Errors
    ///
    /// Returns an error if the batch contains values without a valid wire encoding.
    pub fn receipt(&self) -> Result<PartReceipt, InventoryError> {
        #[derive(Serialize)]
        struct Body<'a> {
            rows: Vec<&'a Row>,
            facets: &'a BTreeSet<String>,
            complete: bool,
        }

        let body = Body {
            rows: self.rows.values().collect(),
            facets: &self.facets,
            complete: self.complete,
        };
        Ok(PartReceipt {
            content: digest_payload("estate.inventory.part", &body)?,
            rows: self.rows.len(),
        })
    }
}

impl Inventory {
    /// Record the host's authenticated producer grant for a domain.
    ///
    /// # Errors
    ///
    /// A conflicting grant must advance its epoch.
    pub fn authorize_producer(
        &mut self,
        domain: Domain,
        grant: ProducerGrant,
    ) -> Result<(), InventoryError> {
        if grant.principal.is_empty() || grant.epoch == 0 || !valid_domain(&domain) {
            return Err(InventoryError::Invalid);
        }
        match self.producers.entry(domain) {
            Entry::Occupied(previous) if previous.get() == &grant => {}
            Entry::Occupied(previous) if previous.get().epoch >= grant.epoch => {
                return Err(InventoryError::Stale);
            }
            Entry::Occupied(mut previous) => {
                previous.insert(grant);
            }
            Entry::Vacant(slot) => {
                slot.insert(grant);
            }
        }
        Ok(())
    }

    /// Start a generation against the expected published head.
    ///
    /// # Errors
    ///
    /// Fails if the producer is unauthorised or the head moved.
    pub fn begin(
        &mut self,
        domain: &Domain,
        principal: &str,
        expected: Option<&Pin>,
        now: Time,
    ) -> Result<Stage, InventoryError> {
        let producer = self
            .producers
            .get(domain)
            .filter(|grant| grant.principal == principal && now < grant.expires)
            .ok_or(InventoryError::Denied)?;
        if self.heads.get(domain) != expected {
            return Err(InventoryError::Stale);
        }
        let number = self.current.entry(domain.clone()).or_default();
        *number = number.checked_add(1).ok_or(InventoryError::Invalid)?;
        let stage = Stage {
            domain: domain.clone(),
            generation: *number,
            producer: producer.clone(),
        };
        self.stages.insert(
            domain.clone(),
            Pending {
                stage: stage.clone(),
                expected: expected.cloned(),
                parts: BTreeMap::new(),
            },
        );
        Ok(stage)
    }

    /// Stage an immutable part. Repeated identical submissions coalesce.
    ///
    /// # Errors
    ///
    /// Fails on stale generations, invalid content and conflicting batches.
    pub fn stage(
        &mut self,
        stage: &Stage,
        name: &str,
        batch: Batch,
        now: Time,
    ) -> Result<PartReceipt, InventoryError> {
        self.check_producer(stage, now)?;
        let pending = self
            .stages
            .get_mut(&stage.domain)
            .filter(|pending| pending.stage == *stage)
            .ok_or(InventoryError::Stale)?;
        if name.is_empty() {
            return Err(InventoryError::Invalid);
        }
        let receipt = batch.receipt()?;
        let capacity = pending.parts.len() < MAX_BATCHES;
        match pending.parts.entry(name.into()) {
            Entry::Occupied(slot) if slot.get().0 == receipt && slot.get().1 == batch => {}
            Entry::Occupied(_) => return Err(InventoryError::Conflict),
            Entry::Vacant(slot) if capacity => {
                slot.insert((receipt.clone(), batch));
            }
            Entry::Vacant(_) => return Err(InventoryError::Invalid),
        }
        Ok(receipt)
    }

    /// Atomically expose verified parts and return their immutable read pin.
    /// A successful replay returns the same pin even after another publication.
    ///
    /// # Errors
    ///
    /// Fails on a stale fence, changed replay, missing part, conflicting key or
    /// corrupt evidence. Failed publication preserves previous heads.
    pub fn publish(
        &mut self,
        stage: &Stage,
        manifest: Manifest,
        now: Time,
    ) -> Result<Pin, InventoryError> {
        self.check_producer(stage, now)?;
        let key = (stage.domain.clone(), stage.generation);
        if let Some(snapshot) = self.published.get(&key) {
            return if snapshot.stage == *stage && snapshot.manifest == manifest {
                Ok(snapshot.pin.clone())
            } else {
                Err(InventoryError::Conflict)
            };
        }
        let pending = self
            .stages
            .get(&stage.domain)
            .filter(|pending| pending.stage == *stage)
            .ok_or(InventoryError::Stale)?;
        if self.heads.get(&stage.domain) != pending.expected.as_ref() {
            return Err(InventoryError::Stale);
        }
        let origin = &manifest.origin;
        if origin.source_incarnation.is_empty()
            || origin.revision.is_empty()
            || origin.decoder.is_empty()
            || origin.decoder_version.is_empty()
            || !(origin.opened <= origin.closed && origin.closed <= now && now < origin.expires)
        {
            return Err(InventoryError::Invalid);
        }
        if manifest.parts.is_empty() || pending.parts.len() != manifest.parts.len() {
            return Err(InventoryError::Conflict);
        }
        let mut rows = BTreeMap::new();
        let mut common_facets: Option<BTreeSet<String>> = None;
        for (name, expected) in &manifest.parts {
            let (receipt, batch) = pending.parts.get(name).ok_or(InventoryError::Conflict)?;
            if receipt != expected
                || (!batch.complete && manifest.coverage == Publication::Complete)
            {
                return Err(InventoryError::Conflict);
            }
            common_facets = Some(common_facets.map_or_else(
                || batch.facets.clone(),
                |facets| facets.intersection(&batch.facets).cloned().collect(),
            ));
            for (key, row) in &batch.rows {
                if row.domain != stage.domain
                    || !(origin.opened..=origin.closed).contains(&row.observed)
                    || rows.insert(key.clone(), row.clone()).is_some()
                {
                    return Err(InventoryError::Conflict);
                }
            }
        }
        let pin = Pin {
            domain: stage.domain.clone(),
            generation: stage.generation,
            manifest: digest_payload("estate.inventory.manifest", &manifest)?,
        };
        if manifest.coverage == Publication::Complete {
            self.complete.insert(stage.domain.clone(), pin.clone());
        }
        self.heads.insert(stage.domain.clone(), pin.clone());
        self.stages.remove(&stage.domain);
        self.published.insert(
            key,
            Snapshot {
                pin: pin.clone(),
                stage: stage.clone(),
                manifest,
                rows,
                facets: common_facets.unwrap_or_default(),
            },
        );
        Ok(pin)
    }

    /// Drop an uncommitted generation without affecting any visible snapshot.
    ///
    /// # Errors
    ///
    /// Rejects committed, stale and unauthorised generations.
    pub fn discard(&mut self, stage: &Stage, now: Time) -> Result<(), InventoryError> {
        self.check_producer(stage, now)?;
        if self
            .stages
            .get(&stage.domain)
            .is_none_or(|pending| pending.stage != *stage)
        {
            return Err(InventoryError::Stale);
        }
        self.stages.remove(&stage.domain);
        Ok(())
    }

    fn check_producer(&self, stage: &Stage, now: Time) -> Result<(), InventoryError> {
        if self.producers.get(&stage.domain) != Some(&stage.producer)
            || now >= stage.producer.expires
        {
            return Err(InventoryError::Denied);
        }
        Ok(())
    }
}

fn valid_domain(domain: &Domain) -> bool {
    [
        &domain.source,
        &domain.tenant,
        &domain.site,
        &domain.authority,
        &domain.kind,
    ]
    .into_iter()
    .all(|field| !field.is_empty())
}

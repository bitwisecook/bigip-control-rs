// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    fmt,
    ops::Bound::{Excluded, Unbounded},
};

use serde_json::Value;

use super::publication::{Head, Publication, Snapshot};
use super::{Domain, Inventory, InventoryError, Key, Origin, Pin, Row, Time};

const MAX_PAGE: usize = 128;
const SCANS_PER_RESULT: usize = 16;

/// Visibility of a grant inside its exact domain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Visibility {
    All,
    Keys(BTreeSet<Key>),
}

impl Visibility {
    fn has(&self, key: &Key) -> bool {
        match self {
            Self::All => true,
            Self::Keys(keys) => keys.contains(key),
        }
    }
}

/// Authenticated, expiring read scope supplied by the host. A change to any
/// part of the grant advances the epoch of that principal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadGrant {
    pub domain: Domain,
    pub fields: BTreeSet<String>,
    pub relations: BTreeSet<String>,
    pub visibility: Visibility,
    pub epoch: u64,
    pub expires: Time,
}

/// Page specification and exact-match selector over authorised fields.
/// Every page is ordered by the immutable row key.
#[derive(Clone, Eq, PartialEq)]
pub struct Query {
    pub matches: BTreeMap<String, Value>,
    pub fields: BTreeSet<String>,
    pub relations: BTreeSet<String>,
    pub limit: usize,
}

impl fmt::Debug for Query {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Query")
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

/// Presence and completeness are distinct. The only inventory fact a partial
/// result can prove is an observation within the rows and facets it supplies.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub enum Coverage {
    Complete,
    Partial,
}

/// Opaque in-process continuation tied to a single authorised query.
#[derive(Clone, Eq, PartialEq)]
pub struct Cursor {
    pin: Pin,
    principal: String,
    epoch: u64,
    query: Query,
    last: Key,
    expires: Time,
}

impl fmt::Debug for Cursor {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Cursor").finish_non_exhaustive()
    }
}

/// A scoped page. It exposes no wider total, cardinality hints or inaccessible
/// edge endpoints.
#[derive(Debug)]
pub struct Page {
    pub rows: Vec<Row>,
    pub coverage: Coverage,
    pub next: Option<Cursor>,
    pub origin: Origin,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Lookup {
    Found { row: Box<Row>, coverage: Coverage },
    Absent,
    Unknown,
}

impl Inventory {
    /// Set the host's current grant for an authenticated reader. Use an
    /// already expired grant at a newer epoch to revoke existing access.
    ///
    /// # Errors
    ///
    /// Rejects invalid principals and conflicting grants at an earlier or equal epoch.
    pub fn authorize_reader(
        &mut self,
        principal: &str,
        grant: ReadGrant,
    ) -> Result<(), InventoryError> {
        if principal.is_empty() || grant.epoch == 0 {
            return Err(InventoryError::Invalid);
        }
        match self.readers.entry(principal.into()) {
            Entry::Occupied(slot) if slot.get() == &grant => {}
            Entry::Occupied(slot) if slot.get().epoch >= grant.epoch => {
                return Err(InventoryError::Stale);
            }
            Entry::Occupied(mut slot) => {
                slot.insert(grant);
            }
            Entry::Vacant(slot) => {
                slot.insert(grant);
            }
        }
        Ok(())
    }

    /// Find a published pin under the reader's current grant.
    ///
    /// # Errors
    ///
    /// Rejects unauthorised scopes, missing and expired observations.
    pub fn head(
        &self,
        principal: &str,
        domain: &Domain,
        head: Head,
        now: Time,
    ) -> Result<&Pin, InventoryError> {
        self.grant(principal, domain, now)?;
        let heads = match head {
            Head::Latest => &self.heads,
            Head::Complete => &self.complete,
        };
        let pin = heads.get(domain).ok_or(InventoryError::Missing)?;
        self.snapshot(pin, now)?;
        Ok(pin)
    }

    /// Read one stable page. A changed grant or altered query invalidates its
    /// continuation before any rows are inspected.
    ///
    /// # Errors
    ///
    /// Rejects denied fields or visibility, invalid cursors, and stale snapshots.
    pub fn query(
        &self,
        principal: &str,
        pin: &Pin,
        query: &Query,
        cursor: Option<&Cursor>,
        now: Time,
    ) -> Result<Page, InventoryError> {
        let grant = self.grant(principal, &pin.domain, now)?;
        check_query(query, grant)?;
        if let Some(cursor) = cursor
            && (&cursor.pin != pin
                || cursor.principal != principal
                || cursor.epoch != grant.epoch
                || &cursor.query != query
                || now >= cursor.expires)
        {
            return Err(InventoryError::Cursor);
        }
        let snapshot = self.snapshot(pin, now)?;
        let mut rows = Vec::new();
        let coverage = coverage(snapshot, query);
        let mut last = None;
        let mut exposed = rows_after(snapshot, grant, cursor.map(|cursor| &cursor.last)).peekable();
        for row in exposed.by_ref().take(query.limit * SCANS_PER_RESULT) {
            last = Some(&row.key);
            if matches(row, query) {
                rows.push(project(row, snapshot, grant, query));
                if rows.len() == query.limit {
                    break;
                }
            }
        }
        let next = if exposed.peek().is_some() {
            last.map(|last| Cursor {
                pin: pin.clone(),
                principal: principal.into(),
                epoch: grant.epoch,
                query: query.clone(),
                last: last.clone(),
                expires: grant.expires.min(snapshot.manifest.origin.expires),
            })
        } else {
            None
        };
        let coverage = if grant.visibility == Visibility::All && cursor.is_none() && next.is_none()
        {
            coverage
        } else {
            Coverage::Partial
        };
        Ok(Page {
            rows,
            coverage,
            next,
            origin: snapshot.manifest.origin.clone(),
        })
    }

    /// Read one exact key, including either an authoritative absence or a
    /// scoped unknown. A hidden key is indistinguishable from an unproved key.
    ///
    /// # Errors
    ///
    /// Rejects missing or stale snapshots, and fields outside the current grant.
    pub fn get(
        &self,
        principal: &str,
        pin: &Pin,
        key: &Key,
        query: &Query,
        now: Time,
    ) -> Result<Lookup, InventoryError> {
        let grant = self.grant(principal, &pin.domain, now)?;
        check_query(query, grant)?;
        let snapshot = self.snapshot(pin, now)?;
        if !grant.visibility.has(key) {
            return Ok(Lookup::Unknown);
        }
        let coverage = coverage(snapshot, query);
        if let Some(row) = snapshot.rows.get(key).filter(|row| matches(row, query)) {
            return Ok(Lookup::Found {
                row: Box::new(project(row, snapshot, grant, query)),
                coverage,
            });
        }
        if coverage == Coverage::Complete {
            Ok(Lookup::Absent)
        } else {
            Ok(Lookup::Unknown)
        }
    }

    fn grant(
        &self,
        principal: &str,
        domain: &Domain,
        now: Time,
    ) -> Result<&ReadGrant, InventoryError> {
        self.readers
            .get(principal)
            .filter(|grant| &grant.domain == domain && now < grant.expires)
            .ok_or(InventoryError::Denied)
    }

    fn snapshot(&self, pin: &Pin, now: Time) -> Result<&Snapshot, InventoryError> {
        let snapshot = self
            .published
            .get(&(pin.domain.clone(), pin.generation))
            .filter(|snapshot| &snapshot.pin == pin)
            .ok_or(InventoryError::Missing)?;
        if now < snapshot.manifest.origin.closed || now >= snapshot.manifest.origin.expires {
            return Err(InventoryError::Expired);
        }
        Ok(snapshot)
    }
}

fn check_query(query: &Query, grant: &ReadGrant) -> Result<(), InventoryError> {
    if query.limit == 0 || query.limit > MAX_PAGE {
        return Err(InventoryError::Invalid);
    }
    if !query.fields.is_subset(&grant.fields)
        || !query.relations.is_subset(&grant.relations)
        || !query
            .matches
            .keys()
            .all(|field| grant.fields.contains(field))
    {
        return Err(InventoryError::Denied);
    }
    Ok(())
}

fn coverage(snapshot: &Snapshot, query: &Query) -> Coverage {
    if snapshot.manifest.coverage == Publication::Complete
        && query.fields.is_subset(&snapshot.facets)
        && query.matches.keys().all(|field| snapshot.facets.contains(field))
        // Complete evidence for objects does not establish a complete relation index.
        && query.relations.is_empty()
    {
        Coverage::Complete
    } else {
        Coverage::Partial
    }
}

fn rows_after<'a>(
    snapshot: &'a Snapshot,
    grant: &'a ReadGrant,
    last: Option<&Key>,
) -> Box<dyn Iterator<Item = &'a Row> + 'a> {
    let lower = last.map_or(Unbounded, Excluded);
    match &grant.visibility {
        Visibility::All => Box::new(snapshot.rows.range((lower, Unbounded)).map(|(_, row)| row)),
        Visibility::Keys(keys) => Box::new(
            keys.range((lower, Unbounded))
                .filter_map(|key| snapshot.rows.get(key)),
        ),
    }
}

fn matches(row: &Row, query: &Query) -> bool {
    query
        .matches
        .iter()
        .all(|(field, value)| row.fields.get(field) == Some(value))
}

fn project(row: &Row, snapshot: &Snapshot, grant: &ReadGrant, query: &Query) -> Row {
    Row {
        domain: row.domain.clone(),
        key: row.key.clone(),
        revision: row.revision.clone(),
        observed: row.observed,
        fields: row
            .fields
            .iter()
            .filter(|(name, _)| query.fields.contains(*name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        edges: row
            .edges
            .iter()
            .filter(|edge| {
                query.relations.contains(&edge.relation)
                    && grant.visibility.has(&edge.destination)
                    && snapshot.rows.contains_key(&edge.destination)
            })
            .cloned()
            .collect(),
    }
}

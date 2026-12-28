// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Paged configuration inventory from one immutable observation.
//!
//! First load a view through the Adaptor. A new load creates a new observation
//! and callers start its inventory again. Reading a page makes no device request.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::SystemTime;

use bigip_call::{Call, Class, Problem};
use bigip_object::{FieldState, Kind, ObjectRef, Observation, Presence, Provenance, ReadRefusal};
use bigip_planner::baseline::file_objects::{FileObject, KIND as FILE_KIND};

use crate::View;

/// One concrete kind, optionally restricted to a partition and selected fields.
#[derive(Clone, Debug)]
pub struct Query {
    /// The catalogue kind to enumerate.
    pub kind: Kind,
    /// The exact partition name, without slashes. None includes all observations.
    pub partition: Option<String>,
    /// None selects every observed field. An empty set selects only object identity,
    /// presence and provenance.
    pub fields: Option<BTreeSet<String>>,
}

/// Identity of one observation and query in this process.
///
/// Equality means both pages belong to the same scan. Object generations and
/// source identity remain in the row provenance.
#[derive(Clone, Debug)]
pub struct Revision(Arc<()>);

impl PartialEq for Revision {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Revision {}

/// The rest of a scan. Keep it with the original inventory.
#[derive(Clone, Debug)]
pub struct Continuation {
    revision: Revision,
    offset: usize,
}

/// One observation with the requested field projection.
#[derive(Clone, Copy)]
pub struct Row<'a> {
    observation: &'a Observation,
    fields: Option<&'a BTreeSet<String>>,
}

impl<'a> Row<'a> {
    /// The native identity, including any parent.
    #[must_use]
    pub fn key(self) -> &'a ObjectRef {
        &self.observation.key
    }

    /// Whether this object is present, absent or unresolved.
    #[must_use]
    pub fn presence(self) -> &'a Presence {
        &self.observation.presence
    }

    /// The source and generation of the object.
    #[must_use]
    pub fn provenance(self) -> &'a Provenance {
        &self.observation.provenance
    }

    /// Each selected and observed field with its actual source. A field without
    /// an observed state is omitted, so it cannot be confused with an unset field.
    pub fn fields(self) -> impl Iterator<Item = (&'a str, &'a FieldState, &'a Provenance)> {
        self.observation
            .fields
            .iter()
            .filter(move |(name, _)| {
                self.fields
                    .is_none_or(|fields| fields.contains(name.as_ref()))
            })
            .map(move |(name, state)| (name.as_ref(), state, self.observation.source_of(name)))
    }
}

impl fmt::Debug for Row<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Row")
            .field("key", &self.key())
            .finish_non_exhaustive()
    }
}

/// A bounded batch with its continuation. Source coverage and page exhaustion
/// are independent.
#[derive(Debug)]
pub struct Page<'a> {
    /// The scan that supplied this batch.
    pub revision: Revision,
    /// The observed objects in canonical key order.
    pub rows: Vec<Row<'a>>,
    /// None when the scan has no further rows.
    pub next: Option<Continuation>,
}

/// An indexed projection of one loaded view. The index borrows observations
/// and keeps their original field values, names and provenance.
#[derive(Clone)]
pub struct Inventory<'a> {
    view: &'a View,
    query: Query,
    revision: Revision,
    complete: bool,
    rows: Arc<[&'a Observation]>,
}

impl fmt::Debug for Inventory<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Inventory")
            .field("authority", &self.authority())
            .field("query", &self.query)
            .field("count", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl<'a> Inventory<'a> {
    /// Indexes matching observations of a loaded view, including named parts.
    ///
    /// # Errors
    /// Invalid scope, conflicting observations of the same key, or an ended call.
    pub fn new(call: &Call, view: &'a View, query: Query) -> Result<Self, Problem> {
        if query.kind.as_str().is_empty()
            || query.kind.as_str().contains('*')
            || query.partition.as_ref().is_some_and(|part| {
                part.is_empty() || part == "." || part == ".." || part.contains(['/', '\0'])
            })
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.inventory.scope",
                "inventory requires a concrete kind and an exact partition name if supplied",
            ));
        }
        call.check()?;
        let mut rows = BTreeMap::new();
        for observation in view.observations().values() {
            index(call, view.authority(), &query, observation, &mut rows)?;
        }
        let complete = view.is_complete(&query.kind)
            && view.refusal(&query.kind).is_none()
            && !rows
                .values()
                .any(|row| matches!(row.presence, Presence::Unknown(_)));
        Ok(Self {
            view,
            query,
            revision: Revision(Arc::new(())),
            complete,
            rows: rows.into_values().collect(),
        })
    }

    /// The configuration authority used to load this observation.
    #[must_use]
    pub fn authority(&self) -> &str {
        self.view.authority()
    }

    /// When the oldest answer in the view was read, if the source recorded it.
    #[must_use]
    pub fn read_at(&self) -> Option<SystemTime> {
        self.view.read_at()
    }

    /// Whether the original load proved coverage of this collection. A named
    /// read or a partial account can return all its pages and still lack coverage.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// The source refusal for the queried kind, if the original load carried it.
    #[must_use]
    pub fn refusal(&self) -> Option<&ReadRefusal> {
        self.view.refusal(&self.query.kind)
    }

    /// Reads up to `limit` rows. Pass no continuation for the first page.
    /// A cancelled read leaves the caller's prior continuation usable.
    ///
    /// # Errors
    /// A continuation from a different observation or query, or an ended call.
    pub fn page(
        &self,
        call: &Call,
        limit: NonZeroUsize,
        after: Option<&Continuation>,
    ) -> Result<Page<'_>, Problem> {
        call.check()?;
        let start = match after {
            None => 0,
            Some(cursor) if cursor.revision == self.revision => cursor.offset,
            Some(_) => {
                return Err(Problem::new(
                    Class::Stale,
                    "bigip.inventory.continuation",
                    "the continuation belongs to another inventory scan",
                ));
            }
        };
        let end = start.saturating_add(limit.get()).min(self.rows.len());
        let mut rows = Vec::with_capacity(end - start);
        for observation in &self.rows[start..end] {
            call.check()?;
            rows.push(Row {
                observation,
                fields: self.query.fields.as_ref(),
            });
        }
        Ok(Page {
            revision: self.revision.clone(),
            rows,
            next: (end < self.rows.len()).then(|| Continuation {
                revision: self.revision.clone(),
                offset: end,
            }),
        })
    }
}

fn index<'a>(
    call: &Call,
    authority: &str,
    query: &Query,
    observation: &'a Observation,
    rows: &mut BTreeMap<&'a ObjectRef, &'a Observation>,
) -> Result<(), Problem> {
    call.check()?;
    if observation.key.kind == query.kind
        && query
            .partition
            .as_ref()
            .is_none_or(|part| in_partition(&observation.key, part))
    {
        if &*observation.authority != authority {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.inventory.authority",
                "an inventory record belongs to a different configuration authority",
            )
            .target(observation.key.to_string()));
        }
        if let Some(previous) = rows.insert(&observation.key, observation)
            && previous != observation
        {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.inventory.duplicate",
                "the observation contains conflicting records for one inventory key",
            )
            .target(observation.key.to_string()));
        }
    }
    for part in observation.parts.values() {
        index(call, authority, query, part, rows)?;
    }
    Ok(())
}

fn in_partition(key: &ObjectRef, expected: &str) -> bool {
    if let Some(parent) = &key.parent {
        return in_partition(parent, expected);
    }
    let partition = bigip_object::name::partition;
    if key.kind.path() == FILE_KIND {
        return FileObject::from_key(key)
            .is_some_and(|file| partition(&file.name) == Some(expected));
    }
    key.name.as_deref().and_then(partition) == Some(expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bigip_object::{Coverage, Schema, Value};

    fn observation(authority: &str, key: ObjectRef) -> Observation {
        Observation::present(
            authority,
            key,
            Provenance {
                source: "rest".into(),
                revision: Some(12),
                complete: true,
            },
        )
    }

    fn view(authority: &str, coverage: Coverage, observations: Vec<Observation>) -> View {
        View::build(authority, &Schema::new([]), coverage, vec![])
            .unwrap()
            .observed(observations)
            .with_read_at(SystemTime::UNIX_EPOCH)
    }

    fn pools() -> Query {
        Query {
            kind: Kind::new("ltm/pool"),
            partition: Some("Shop".into()),
            fields: Some(["description".into()].into()),
        }
    }

    #[test]
    fn pages_keep_coverage_fields_and_cursor_after_cancellation() {
        let query = pools();
        let call = Call::new();
        let observations = ["/Shop/b", "/Other/a", "/Shop/a"]
            .into_iter()
            .map(|path| {
                let mut row = observation("edge", ObjectRef::new(query.kind.clone(), path));
                row.fields.insert(
                    "description".into(),
                    FieldState::explicit(Value::from("pool")),
                );
                row.fields
                    .insert("shares".into(), FieldState::explicit(Value::from("hidden")));
                row.sources.insert(
                    "description".into(),
                    Provenance {
                        source: "tmsh".into(),
                        ..row.provenance.clone()
                    },
                );
                row
            })
            .collect();
        let view = view(
            "edge",
            Coverage::Kinds([query.kind.clone()].into()),
            observations,
        );
        let scan = Inventory::new(&call, &view, query.clone()).unwrap();
        assert_eq!(scan.authority(), "edge");
        assert_eq!(scan.read_at(), Some(SystemTime::UNIX_EPOCH));
        assert!(scan.is_complete());
        let first = scan.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(first.rows[0].key().name.as_deref(), Some("/Shop/a"));
        let (name, state, source) = first.rows[0].fields().next().unwrap();
        assert_eq!(
            (name, &*source.source, source.revision),
            ("description", "tmsh", Some(12))
        );
        assert_eq!(*state, FieldState::explicit(Value::from("pool")));
        assert_eq!(first.rows[0].fields().count(), 1);
        assert!(!format!("{first:?}").contains("hidden"));

        let cancelled = Call::new();
        cancelled.cancel();
        assert_eq!(
            scan.page(&cancelled, NonZeroUsize::MIN, first.next.as_ref())
                .unwrap_err()
                .class,
            Class::Cancelled
        );
        let second = scan
            .clone()
            .page(&call, NonZeroUsize::MIN, first.next.as_ref())
            .map(|page| (page.revision, page.rows[0].key().clone(), page.next))
            .unwrap();
        assert_eq!(second.0, first.revision);
        assert_eq!(second.1.name.as_deref(), Some("/Shop/b"));
        assert!(second.2.is_none());

        let reread = Inventory::new(&call, &view, query).unwrap();
        let mismatch = reread
            .page(&call, NonZeroUsize::MIN, first.next.as_ref())
            .unwrap_err();
        assert_eq!(
            (mismatch.class, mismatch.code.as_str()),
            (Class::Stale, "bigip.inventory.continuation")
        );
    }

    #[test]
    fn unknown_coverage_and_conflicting_parts_stay_visible() {
        let call = Call::new();
        let owner = ObjectRef::new("ltm/pool", "/Shop/web");
        let member = owner.clone().part("ltm/pool/members", "/Other/node:80");
        let mut pool = observation("edge", owner);
        pool.parts
            .insert("node:80".into(), observation("edge", member.clone()));
        let query = Query {
            kind: member.kind.clone(),
            partition: Some("Shop".into()),
            fields: None,
        };
        let nested = view("edge", Coverage::Kinds(BTreeSet::new()), vec![pool.clone()]);
        let scan = Inventory::new(&call, &nested, query.clone()).unwrap();
        let page = scan.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(page.rows[0].key(), &member);
        assert!(page.next.is_none());
        assert!(!scan.is_complete());

        let mut conflicting = observation("edge", member);
        conflicting.provenance.revision = Some(13);
        let inconsistent = view(
            "edge",
            Coverage::Kinds(BTreeSet::new()),
            vec![pool, conflicting],
        );
        let problem = Inventory::new(&call, &inconsistent, query).unwrap_err();
        assert_eq!(problem.code, "bigip.inventory.duplicate");
    }

    #[test]
    fn file_kind_uses_its_physical_partition_and_rejects_foreign_authority() {
        let call = Call::new();
        let key = ObjectRef::new(FILE_KIND, "/ssl-cert/Shop/public.crt");
        let query = Query {
            kind: key.kind.clone(),
            partition: Some("Shop".into()),
            fields: Some(BTreeSet::new()),
        };
        let saved = view(
            "edge",
            Coverage::Kinds(BTreeSet::new()),
            vec![observation("edge", key.clone())],
        );
        let scan = Inventory::new(&call, &saved, query.clone()).unwrap();
        let page = scan.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(page.rows[0].key(), &key);
        assert_eq!(page.rows[0].fields().count(), 0);

        let mixed = view(
            "edge",
            Coverage::Kinds(BTreeSet::new()),
            vec![observation("different-device", key)],
        );
        let problem = Inventory::new(&call, &mixed, query).unwrap_err();
        assert_eq!(problem.code, "bigip.inventory.authority");
    }
}

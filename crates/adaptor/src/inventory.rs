// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Paged configuration inventory from one immutable observation.
//!
//! Pin a loaded Adaptor view or assemble bounded REST projections. A new
//! capture starts a new revision. Paging and link lookups make no device requests.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::SystemTime;

use bigip_call::{Call, Class, DeviceIdentity, Problem};
pub use bigip_object::Reason as LinkReason;
use bigip_object::{
    Coverage, FieldState, Kind, LinkError, Object, ObjectRef, Observation, Presence, Provenance,
    ReadRefusal,
};
use bigip_planner::baseline::file_objects::{FileObject, KIND as FILE_KIND};

use crate::{View, codec::rest::ProjectedInventory};

mod classification;
mod refresh;

pub use classification::{Classification, Evidence};

pub use refresh::{InventoryScope, ProjectedInventorySet};
mod search;

pub use search::{FieldMatch, RouteDomainMatch, SearchCriterion, SearchQuery};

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

/// Identity of one pinned observation in this process.
///
/// Equality means both pages came from the same snapshot. Object generations and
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
    scan: Arc<()>,
    offset: usize,
}

/// One loaded view pinned for related inventory queries and relationship lookups.
#[derive(Clone, Debug)]
pub struct Snapshot<'a> {
    view: &'a View,
    revision: Revision,
}

impl<'a> Snapshot<'a> {
    /// Pins an immutable view without copying any observed values.
    #[must_use]
    pub fn new(view: &'a View) -> Self {
        Self {
            view,
            revision: Revision(Arc::new(())),
        }
    }

    /// Identifies this observation across all projections and clones.
    #[must_use]
    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    /// The same observation for graph, link and exact object lookups.
    #[must_use]
    pub fn view(&self) -> &'a View {
        self.view
    }

    /// Follows one direct field using evidence from this observation.
    ///
    /// An omitted, opaque or unread field has an unresolved target, and an
    /// absent target in a partial view stays unresolved.
    ///
    /// # Errors
    /// The source or target could not be located or the field is unset.
    pub fn link(&self, key: &ObjectRef, field: &str) -> Result<Object<'a>, LinkError> {
        let unresolved = || LinkError {
            object: key.clone(),
            field: field.into(),
            target: None,
            kinds: Vec::new(),
            reason: LinkReason::NotLoaded,
        };
        let observed = self.view.observation(key).ok_or_else(unresolved)?;
        match observed.fields.get(field) {
            Some(FieldState::Known { .. } | FieldState::ExplicitNull | FieldState::Unset) => {
                self.view.get(key).ok_or_else(unresolved)?.link(field)
            }
            _ => Err(unresolved()),
        }
    }

    /// Indexes matching observations with the same revision, including named parts.
    ///
    /// # Errors
    /// Invalid scope, conflicting observations of the same key, or an ended call.
    pub fn scan(&self, call: &Call, query: Query) -> Result<Inventory<'a>, Problem> {
        Inventory::index(call, self.clone(), Scope::from(query), None)
    }

    /// Searches only the retained configuration on this revision.
    /// Search pages have the same ordering and continuation rules as a scan.
    /// Missing properties and unobserved scopes cannot prove an empty result.
    ///
    /// # Errors
    /// Invalid scope or criteria, conflicting observations, or an ended call.
    pub fn search(&self, call: &Call, query: SearchQuery) -> Result<Inventory<'a>, Problem> {
        call.check()?;
        let SearchQuery {
            kind,
            partition,
            criteria,
            fields,
        } = query;
        let predicate = search::Predicate::compile(&criteria)?;
        Inventory::index(
            call,
            self.clone(),
            Scope {
                kind,
                partition,
                fields,
            },
            Some(&predicate),
        )
    }
}

/// Retains an immutable view and one revision across independently owned scans.
#[derive(Clone, Debug)]
pub struct OwnedSnapshot {
    view: View,
    revision: Revision,
}

impl OwnedSnapshot {
    /// Pins the view and assigns it a new inventory revision.
    #[must_use]
    pub fn new(view: View) -> Self {
        Self {
            view,
            revision: Revision(Arc::new(())),
        }
    }

    /// The original view, including its provenance and coverage.
    #[must_use]
    pub fn view(&self) -> &View {
        &self.view
    }

    /// Borrows the view using the same stable revision for each query.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            view: &self.view,
            revision: self.revision.clone(),
        }
    }
}

/// An owned discovery view built from bounded REST captures of one member.
///
/// The revision identifies this in-process view. Collection requests may
/// complete at different times. Their rows retain their own generations and
/// the view grants no coverage for inferring absence.
#[derive(Clone, Debug)]
pub struct ProjectedSnapshot {
    owned: OwnedSnapshot,
    identity: DeviceIdentity,
}

impl ProjectedSnapshot {
    /// Assembles one or more scoped captures from the same authority and member/build.
    ///
    /// # Errors
    /// No captures, conflicting source identity, a repeated object key, or an ended call.
    pub fn new(
        call: &Call,
        captures: impl IntoIterator<Item = ProjectedInventory>,
    ) -> Result<Self, Problem> {
        call.check()?;
        let mut captures = captures.into_iter();
        let first = captures.next().ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.inventory.scope",
                "an inventory snapshot needs a capture",
            )
        })?;
        let authority = first.authority.clone();
        let identity = first.identity.clone();
        let mut read_at = first.read_at;
        let mut rows = Vec::new();
        let mut keys = BTreeSet::new();
        for capture in std::iter::once(first).chain(captures) {
            call.check()?;
            if capture.authority != authority {
                return Err(Problem::new(
                    Class::Integrity,
                    "bigip.inventory.authority",
                    "an inventory capture belongs to a different configuration authority",
                ));
            }
            if capture.identity != identity {
                return Err(Problem::new(
                    Class::Integrity,
                    "bigip.device.identity-changed",
                    "inventory captures came from different members or builds",
                ));
            }
            read_at = read_at.min(capture.read_at);
            for row in capture.observations {
                call.check()?;
                if *row.authority != authority {
                    return Err(Problem::new(
                        Class::Integrity,
                        "bigip.inventory.authority",
                        "an inventory record belongs to a different configuration authority",
                    )
                    .target(row.key.to_string()));
                }
                if !keys.insert(row.key.clone()) {
                    return Err(Problem::new(
                        Class::Integrity,
                        "bigip.inventory.duplicate",
                        "multiple captures include the same inventory key",
                    )
                    .target(row.key.to_string()));
                }
                rows.push(row);
            }
        }
        let view = crate::observed(&authority, rows)?.with_read_at(read_at);
        call.check()?;
        Ok(Self {
            owned: OwnedSnapshot::new(view),
            identity,
        })
    }

    /// The physical member, version and build shared by the captures.
    #[must_use]
    pub fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    /// The view and its stable revision for related inventory scans and links.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot<'_> {
        self.owned.snapshot()
    }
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

    /// Classifies this row using evidence in the pinned observation.
    ///
    /// The classification is available even when the field projection omits
    /// the marker. It reflects the same revision as the row.
    #[must_use]
    pub fn classification(self) -> Classification<'a> {
        Classification::of(self.observation)
    }

    /// Copies the selected fields, presence and provenance for an owning consumer.
    /// Child observations and blocks are available through separate queries.
    #[must_use]
    pub fn to_observation(self) -> Observation {
        let record = self.observation;
        let mut result = Observation::present(
            &record.authority,
            record.key.clone(),
            record.provenance.clone(),
        );
        result.presence.clone_from(&record.presence);
        for (name, state, _) in self.fields() {
            result.fields.insert(name.into(), state.clone());
            if let Some(source) = record.sources.get(name) {
                result.sources.insert(name.into(), source.clone());
            }
            if let Some(differences) = record.differences.get(name) {
                result.differences.insert(name.into(), differences.clone());
            }
        }
        result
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
    /// The snapshot that supplied this batch.
    pub revision: Revision,
    /// The observed objects in canonical key order.
    pub rows: Vec<Row<'a>>,
    /// None when the scan has no further rows.
    pub next: Option<Continuation>,
}

#[derive(Clone, Debug)]
struct Scope {
    kind: Option<Kind>,
    partition: Option<String>,
    fields: Option<BTreeSet<String>>,
}

impl From<Query> for Scope {
    fn from(
        Query {
            kind,
            partition,
            fields,
        }: Query,
    ) -> Self {
        Self {
            kind: Some(kind),
            partition,
            fields,
        }
    }
}

impl Scope {
    fn validate(&self) -> Result<(), Problem> {
        if self
            .kind
            .as_ref()
            .is_some_and(|kind| kind.as_str().is_empty() || kind.as_str().contains('*'))
            || self.partition.as_ref().is_some_and(|part| {
                part.is_empty() || part == "." || part == ".." || part.contains(['/', '\0'])
            })
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.inventory.scope",
                "inventory requires a concrete kind and an exact partition name if supplied",
            ));
        }
        Ok(())
    }

    fn includes(&self, key: &ObjectRef) -> bool {
        self.kind.as_ref().is_none_or(|kind| key.kind == *kind)
            && self
                .partition
                .as_ref()
                .is_none_or(|part| in_partition(key, part))
    }

    fn has_coverage(&self, view: &View) -> bool {
        if let Some(kind) = &self.kind {
            view.is_complete(kind) && view.refusal(kind).is_none()
        } else {
            matches!(view.coverage(), Coverage::Everything)
                && view.schema().supplied.is_empty()
                && view.refused().is_empty()
        }
    }
}

/// An indexed projection of one loaded view. The index borrows observations
/// and keeps their original field values, names and provenance.
#[derive(Clone)]
pub struct Inventory<'a> {
    view: Cow<'a, View>,
    revision: Revision,
    scope: Scope,
    scan: Arc<()>,
    complete: bool,
    rows: Arc<[ObservationPath]>,
}

impl fmt::Debug for Inventory<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Inventory")
            .field("authority", &self.authority())
            .field("scope", &self.scope)
            .field("count", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl<'a> Inventory<'a> {
    /// Starts a single scan over the view. For related queries, use [`Snapshot::scan`].
    ///
    /// # Errors
    /// Invalid scope, conflicting observations of the same key, or an ended call.
    pub fn new(call: &Call, view: &'a View, query: Query) -> Result<Self, Problem> {
        Snapshot::new(view).scan(call, query)
    }

    fn index(
        call: &Call,
        snapshot: Snapshot<'a>,
        scope: Scope,
        predicate: Option<&search::Predicate<'_>>,
    ) -> Result<Self, Problem> {
        scope.validate()?;
        call.check()?;
        let view = snapshot.view();
        let mut builder = IndexBuilder {
            call,
            authority: view.authority(),
            scope: &scope,
            rows: BTreeMap::new(),
        };
        for observation in view.observations().values() {
            builder.visit(&observation.key, observation, &mut Vec::new())?;
        }
        let mut complete = scope.has_coverage(view);
        let mut rows = Vec::new();
        for (row, path) in builder.rows.into_values() {
            call.check()?;
            let result = match (&row.presence, predicate) {
                (Presence::Unknown(_), _) => search::Match::Unresolved,
                (Presence::Absent, Some(_)) => search::Match::No,
                (Presence::Present, Some(predicate)) => predicate.evaluate(call, row)?,
                (_, None) => search::Match::Yes,
            };
            match result {
                search::Match::Yes => rows.push(path),
                search::Match::No => {}
                search::Match::Unresolved => {
                    complete = false;
                    if predicate.is_none() {
                        rows.push(path);
                    }
                }
            }
        }
        call.check()?;
        Ok(Self {
            view: Cow::Borrowed(view),
            revision: snapshot.revision,
            scope,
            scan: Arc::new(()),
            complete,
            rows: rows.into(),
        })
    }

    /// Keeps the immutable view alive independently of the snapshot handle.
    /// This keeps the original revision, scan and continuations. Observations
    /// are shared with the view rather than cloned.
    #[must_use]
    pub fn into_owned(self) -> Inventory<'static> {
        Inventory {
            view: Cow::Owned(self.view.into_owned()),
            revision: self.revision,
            scope: self.scope,
            scan: self.scan,
            complete: self.complete,
            rows: self.rows,
        }
    }

    /// The revision shared by scans from the same pinned snapshot.
    #[must_use]
    pub fn revision(&self) -> &Revision {
        &self.revision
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
        self.scope
            .kind
            .as_ref()
            .and_then(|kind| self.view.refusal(kind))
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
            Some(cursor) if Arc::ptr_eq(&cursor.scan, &self.scan) => cursor.offset,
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
        for path in &self.rows[start..end] {
            call.check()?;
            let observation = path.lookup(&self.view).ok_or_else(|| {
                Problem::new(
                    Class::Internal,
                    "bigip.interface.conflict",
                    "a row is missing from its pinned view",
                )
            })?;
            rows.push(Row {
                observation,
                fields: self.scope.fields.as_ref(),
            });
        }
        Ok(Page {
            revision: self.revision.clone(),
            rows,
            next: (end < self.rows.len()).then(|| Continuation {
                scan: Arc::clone(&self.scan),
                offset: end,
            }),
        })
    }
}

struct ObservationPath {
    root: ObjectRef,
    parts: Vec<Box<str>>,
}

impl ObservationPath {
    fn lookup<'a>(&self, view: &'a View) -> Option<&'a Observation> {
        self.parts
            .iter()
            .try_fold(view.observation(&self.root)?, |row, part| {
                row.parts.get(part)
            })
    }
}

struct IndexBuilder<'a, 'q> {
    call: &'q Call,
    authority: &'a str,
    scope: &'q Scope,
    rows: BTreeMap<&'a ObjectRef, (&'a Observation, ObservationPath)>,
}

impl<'a> IndexBuilder<'a, '_> {
    fn visit(
        &mut self,
        root: &ObjectRef,
        observation: &'a Observation,
        parts: &mut Vec<&'a str>,
    ) -> Result<(), Problem> {
        self.call.check()?;
        if self.scope.includes(&observation.key) {
            if observation.authority.as_ref() != self.authority {
                return Err(Problem::new(
                    Class::Integrity,
                    "bigip.inventory.authority",
                    "an inventory record belongs to a different configuration authority",
                )
                .target(observation.key.to_string()));
            }
            let path = ObservationPath {
                root: root.clone(),
                parts: parts.iter().map(|part| (*part).into()).collect(),
            };
            if let Some((previous, _)) = self.rows.insert(&observation.key, (observation, path))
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
        for (name, part) in &observation.parts {
            parts.push(name);
            self.visit(root, part, parts)?;
            parts.pop();
        }
        Ok(())
    }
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
    fn classification_uses_only_unconflicted_explicit_markers() {
        let kind = Kind::new("security/log/profile");
        let key = ObjectRef::new(kind.clone(), "/Common/logger");
        let mut record = observation("edge", key);
        let source = Provenance {
            source: "tmsh".into(),
            revision: Some(19),
            complete: false,
        };
        record.sources.insert("built-in".into(), source.clone());

        for state in [
            FieldState::default_value(false, "21.1"),
            FieldState::Opaque("enabled".into()),
            FieldState::explicit("unexpected"),
            FieldState::Unset,
            FieldState::ExplicitNull,
        ] {
            record.fields.insert("built-in".into(), state);
            assert_eq!(Classification::of(&record), Classification::Unknown);
        }
        record.fields.remove("built-in");
        assert_eq!(Classification::of(&record), Classification::Unknown);
        record
            .fields
            .insert("built-in".into(), FieldState::explicit("disabled"));
        let Classification::User(evidence) = Classification::of(&record) else {
            panic!("an explicit false marker identifies a user object");
        };
        assert_eq!(evidence.field(), "built-in");
        assert_eq!(evidence.provenance(), &source);

        record
            .fields
            .insert("built-in".into(), FieldState::explicit(true));
        let reference = view("edge", Coverage::Everything, vec![record.clone()]);
        let call = Call::new();
        let selection = Query {
            kind: kind.clone(),
            partition: Some("Common".into()),
            fields: Some(BTreeSet::new()),
        };
        let inventory = Inventory::new(&call, &reference, selection.clone()).unwrap();
        let page = inventory.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(page.rows[0].fields().count(), 0);
        assert!(matches!(
            page.rows[0].classification(),
            Classification::System(_)
        ));

        record.differences.insert(
            "built-in".into(),
            vec![(record.provenance.clone(), FieldState::explicit(false))],
        );
        let conflict = view("edge", Coverage::Everything, vec![record.clone()]);
        let inventory = Inventory::new(
            &call,
            &conflict,
            Query {
                fields: Some(["built-in".into()].into()),
                ..selection
            },
        )
        .unwrap();
        let page = inventory.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(page.rows[0].classification(), Classification::Unknown);
        assert_eq!(
            Classification::of(&page.rows[0].to_observation()),
            Classification::Unknown,
        );

        record.differences.clear();
        record.presence = Presence::Absent;
        assert_eq!(Classification::of(&record), Classification::Unknown);
        record.presence = Presence::Present;
        record.key = ObjectRef::new(Kind::new("ltm/pool"), "/Common/logger");
        assert_eq!(Classification::of(&record), Classification::Unknown);
    }

    #[test]
    fn search_matches_fuzzy_names_and_combines_typed_properties_on_one_revision() {
        let call = Call::new();
        let kind = Kind::new("ltm/pool");
        let records = [
            ("/Shop/checkout", 15),
            ("/Other/checkout", 15),
            ("/Shop/catalogue", 10),
        ]
        .into_iter()
        .map(|(path, limit)| {
            let mut row = observation("edge", ObjectRef::new(kind.clone(), path));
            row.fields
                .insert("limit".into(), FieldState::explicit(Value::Integer(limit)));
            row.fields
                .insert("description".into(), FieldState::explicit("blue group"));
            row
        })
        .collect();
        let view = view("edge", Coverage::Everything, records);
        let pinned = Snapshot::new(&view);
        let name = SearchCriterion::Name {
            text: "CECKOUT".into(),
            max_edits: 1,
        };
        let across_kinds = SearchQuery {
            kind: None,
            partition: None,
            criteria: vec![name.clone()],
            fields: Some(BTreeSet::new()),
        };
        let all = pinned.search(&call, across_kinds.clone()).unwrap();
        assert!(all.is_complete());
        let first = all.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(first.rows[0].key().name.as_deref(), Some("/Other/checkout"));
        assert!(first.rows[0].to_observation().fields.is_empty());
        let mine = pinned
            .search(
                &call,
                SearchQuery {
                    kind: Some(kind),
                    partition: Some("Shop".into()),
                    criteria: vec![
                        name,
                        SearchCriterion::Field {
                            field: "limit".into(),
                            test: FieldMatch::Equals(Value::Integer(15)),
                        },
                        SearchCriterion::Field {
                            field: "description".into(),
                            test: FieldMatch::TextContains("BLUE".into()),
                        },
                    ],
                    fields: Some(["description".into()].into()),
                },
            )
            .unwrap()
            .into_owned();
        assert!(mine.is_complete());
        assert_eq!(mine.revision(), all.revision());
        assert_eq!(
            mine.page(&call, NonZeroUsize::MIN, first.next.as_ref())
                .unwrap_err()
                .code,
            "bigip.inventory.continuation"
        );
        let hit = mine.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(hit.rows[0].key().name.as_deref(), Some("/Shop/checkout"));
        assert_eq!(hit.rows[0].to_observation().fields.len(), 1);
        assert!(hit.next.is_none());
        let other = all
            .page(&call, NonZeroUsize::MIN, first.next.as_ref())
            .unwrap();
        assert_eq!(other.rows[0].key().name.as_deref(), Some("/Shop/checkout"));

        let cancelled = Call::new();
        cancelled.cancel();
        assert_eq!(
            pinned.search(&cancelled, across_kinds).unwrap_err().class,
            Class::Cancelled
        );
    }

    #[test]
    fn search_keeps_duplicate_ips_and_does_not_guess_the_default_route_domain() {
        let call = Call::new();
        let kind = Kind::new("ltm/virtual");
        let mut records: Vec<_> = [
            ("/Shop/a", "192.0.2.1:443"),
            ("/Shop/b", "192.0.2.1%0:443"),
            ("/Other/a", "192.0.2.1%42:8443"),
        ]
        .into_iter()
        .map(|(path, endpoint)| {
            let mut row = observation("edge", ObjectRef::new(kind.clone(), path));
            let value = Value::Endpoint(endpoint.parse().unwrap());
            row.fields.insert(
                "destination".into(),
                FieldState::explicit(Value::List(vec![value])),
            );
            row
        })
        .collect();
        let mut unknown = observation("edge", ObjectRef::new(kind.clone(), "/Shop/unknown"));
        unknown.fields.insert(
            "destination".into(),
            FieldState::Unread(bigip_object::UnreadReason::Unsupported),
        );
        records.push(unknown);
        let view = view("edge", Coverage::Kinds([kind.clone()].into()), records);
        let pinned = Snapshot::new(&view);
        let find = |partition: Option<&str>, route_domain| {
            pinned
                .search(
                    &call,
                    SearchQuery {
                        kind: Some(kind.clone()),
                        partition: partition.map(str::to_owned),
                        criteria: vec![SearchCriterion::Address {
                            field: Some("destination".into()),
                            ip: "192.0.2.1".parse().unwrap(),
                            route_domain,
                        }],
                        fields: None,
                    },
                )
                .unwrap()
        };
        let any = find(None, RouteDomainMatch::Any);
        let page = any
            .page(&call, NonZeroUsize::new(10).unwrap(), None)
            .unwrap();
        assert_eq!(
            page.rows
                .iter()
                .map(|row| row.key().name.as_deref())
                .collect::<Vec<_>>(),
            [Some("/Other/a"), Some("/Shop/a"), Some("/Shop/b")]
        );
        assert!(page.next.is_none());
        assert!(!any.is_complete());
        let explicit = find(Some("Other"), RouteDomainMatch::Exact(42));
        assert!(explicit.is_complete());
        let page = explicit.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(page.rows[0].key().name.as_deref(), Some("/Other/a"));
        let explicit_zero = find(Some("Shop"), RouteDomainMatch::Exact(0));
        let page = explicit_zero.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(page.rows[0].key().name.as_deref(), Some("/Shop/b"));
        let unqualified = find(Some("Shop"), RouteDomainMatch::Unqualified);
        let page = unqualified.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(page.rows[0].key().name.as_deref(), Some("/Shop/a"));

        let empty = find(Some("Other"), RouteDomainMatch::Exact(0));
        assert!(empty.is_complete());
        assert!(
            empty
                .page(&call, NonZeroUsize::MIN, None)
                .unwrap()
                .rows
                .is_empty()
        );
        let partial = find(Some("Shop"), RouteDomainMatch::Exact(9));
        assert!(!partial.is_complete());
        assert!(
            partial
                .page(&call, NonZeroUsize::MIN, None)
                .unwrap()
                .rows
                .is_empty()
        );
    }

    #[test]
    fn global_search_does_not_claim_coverage_of_device_supplied_kinds() {
        let call = Call::new();
        let kind = Kind::new("ltm/pool");
        let mut schema = Schema::new([]);
        schema.supplied.push(Kind::new("ltm/profile/client-ssl"));
        let view = View::build("edge", &schema, Coverage::Everything, vec![])
            .unwrap()
            .observed(vec![observation(
                "edge",
                ObjectRef::new(kind.clone(), "/Shop/checkout"),
            )]);
        let snapshot = Snapshot::new(&view);
        let all = SearchQuery {
            kind: None,
            partition: None,
            criteria: vec![SearchCriterion::Name {
                text: "checkout".into(),
                max_edits: 0,
            }],
            fields: None,
        };
        assert!(!snapshot.search(&call, all.clone()).unwrap().is_complete());
        assert!(
            snapshot
                .search(
                    &call,
                    SearchQuery {
                        kind: Some(kind),
                        ..all
                    }
                )
                .unwrap()
                .is_complete()
        );
    }

    #[test]
    fn search_distinguishes_unset_null_and_missing_properties_without_inventing_coverage() {
        let call = Call::new();
        let kind = Kind::new("ltm/pool");
        let records = [
            ("null", Some(FieldState::ExplicitNull)),
            ("unset", Some(FieldState::Unset)),
            ("missing", None),
        ]
        .into_iter()
        .map(|(name, state)| {
            let mut row = observation(
                "edge",
                ObjectRef::new(kind.clone(), &format!("/Shop/{name}")),
            );
            if let Some(state) = state {
                row.fields.insert("description".into(), state);
            }
            row
        })
        .collect();
        let view = view("edge", Coverage::Kinds(BTreeSet::new()), records);
        let pinned = Snapshot::new(&view);
        for (test, path) in [
            (FieldMatch::Unset, "/Shop/unset"),
            (FieldMatch::Null, "/Shop/null"),
        ] {
            let search = pinned
                .search(
                    &call,
                    SearchQuery {
                        kind: Some(kind.clone()),
                        partition: None,
                        criteria: vec![SearchCriterion::Field {
                            field: "description".into(),
                            test,
                        }],
                        fields: None,
                    },
                )
                .unwrap();
            let page = search.page(&call, NonZeroUsize::MIN, None).unwrap();
            assert_eq!(page.rows[0].key().name.as_deref(), Some(path));
            assert!(page.next.is_none());
            assert!(!search.is_complete());
        }
        let query = SearchQuery {
            kind: None,
            partition: None,
            criteria: vec![],
            fields: None,
        };
        assert_eq!(
            pinned.search(&call, query).unwrap_err().code,
            "bigip.inventory.search"
        );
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
    fn owned_scan_retains_the_view_and_continuation_after_the_original_scope() {
        let call = Call::new();
        let kind = Kind::new("ltm/pool");
        let parent = ObjectRef::new(kind, "/Shop/owner");
        let part_kind = Kind::new("ltm/pool/members");
        let scan;
        let continuation;
        let revision;
        {
            let mut owner = observation("edge", parent.clone());
            for name in ["/Shop/a:80", "/Shop/b:80"] {
                let key = ObjectRef::part(parent.clone(), part_kind.clone(), name);
                let mut part = observation("edge", key);
                part.fields
                    .insert("ratio".into(), FieldState::explicit(Value::from(2)));
                owner.parts.insert(format!("member {name}").into(), part);
            }
            let view = view("edge", Coverage::Kinds(BTreeSet::new()), vec![owner]);
            let snapshot = Snapshot::new(&view);
            let indexed = snapshot
                .scan(
                    &call,
                    Query {
                        kind: part_kind,
                        partition: Some("Shop".into()),
                        fields: Some(BTreeSet::new()),
                    },
                )
                .unwrap();
            let page = indexed.page(&call, NonZeroUsize::MIN, None).unwrap();
            assert_eq!(page.rows[0].key().name.as_deref(), Some("/Shop/a:80"));
            assert!(page.rows[0].to_observation().fields.is_empty());
            continuation = page.next.unwrap();
            revision = page.revision;
            scan = indexed.into_owned();
        }
        let page = scan
            .page(&call, NonZeroUsize::MIN, Some(&continuation))
            .unwrap();
        assert_eq!(page.revision, revision);
        assert_eq!(page.rows[0].key().name.as_deref(), Some("/Shop/b:80"));
        assert!(page.next.is_none());
        assert!(!scan.is_complete());
    }

    #[test]
    fn related_queries_share_revision_but_reject_each_others_cursors() {
        let call = Call::new();
        let query = pools();
        let records = ["/Shop/a", "/Shop/b"]
            .into_iter()
            .map(|path| observation("edge", ObjectRef::new(query.kind.clone(), path)))
            .collect::<Vec<_>>();
        let first_view = view("edge", Coverage::Everything, records.clone());
        let pinned = Snapshot::new(&first_view);
        let configuration = pinned.scan(&call, query.clone()).unwrap();
        let identities = pinned
            .clone()
            .scan(
                &call,
                Query {
                    fields: Some(BTreeSet::new()),
                    ..query.clone()
                },
            )
            .unwrap();
        let config_page = configuration.page(&call, NonZeroUsize::MIN, None).unwrap();
        let identity_page = identities.page(&call, NonZeroUsize::MIN, None).unwrap();
        assert_eq!(&config_page.revision, pinned.revision());
        assert_eq!(config_page.revision, identity_page.revision);
        assert_eq!(config_page.rows[0].key(), identity_page.rows[0].key());
        assert!(
            pinned
                .view()
                .observation(config_page.rows[0].key())
                .is_some()
        );
        assert_eq!(
            identities
                .page(&call, NonZeroUsize::MIN, config_page.next.as_ref())
                .unwrap_err()
                .class,
            Class::Stale
        );

        let second_view = view("edge", Coverage::Everything, records);
        let refreshed = Snapshot::new(&second_view);
        assert_ne!(pinned.revision(), refreshed.revision());
        assert_eq!(
            refreshed
                .scan(&call, query)
                .unwrap()
                .page(&call, NonZeroUsize::MIN, config_page.next.as_ref())
                .unwrap_err()
                .class,
            Class::Stale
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

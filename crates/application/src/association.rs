// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read-only relationships between workload identities and native objects.
//!
//! Association sources can use naming rules, observed description fields or an
//! external registry. A relationship never creates an ownership claim or
//! permits a transaction.

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
};

use bigip_call::{Call, Class, Problem};
use bigip_object::ObjectId;
use serde::{Deserialize, Serialize};

/// A workload qualified by the provider that assigns its identity.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkloadId {
    pub provider: String,
    pub name: String,
}

impl WorkloadId {
    #[must_use]
    pub fn new(provider: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            name: name.into(),
        }
    }

    fn validate(&self) -> Result<(), Problem> {
        require_text(&self.provider, "workload provider")?;
        require_text(&self.name, "workload name")
    }
}

/// Select one end of the relationship. An object includes its authority and any parent key.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "by",
    content = "id",
    rename_all = "kebab-case",
    deny_unknown_fields
)]
pub enum Lookup {
    Workload(WorkloadId),
    Object(ObjectId),
}

impl Lookup {
    fn validate(&self) -> Result<(), Problem> {
        match self {
            Self::Workload(id) => id.validate(),
            Self::Object(id) => validate_object(id),
        }
    }

    fn includes(&self, association: &Association) -> bool {
        match self {
            Self::Workload(id) => id == &association.workload,
            Self::Object(id) => id == &association.object,
        }
    }
}

/// The source's interpretation of one relationship. An object can have several
/// definite associations. This is different from an ambiguous candidate.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Match {
    Matched,
    Ambiguous { reason: String },
}

/// One proposed or observed relationship, without any management rights.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Association {
    pub workload: WorkloadId,
    pub object: ObjectId,
    pub interpretation: Match,
}

impl Association {
    fn validate(&self) -> Result<(), Problem> {
        self.workload.validate()?;
        validate_object(&self.object)?;
        if let Match::Ambiguous { reason } = &self.interpretation {
            require_text(reason, "ambiguity reason")?;
        }
        Ok(())
    }
}

/// What the named source could establish for this lookup.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Coverage {
    /// Complete within the source's declared scope and revision.
    Complete,
    /// Some relationships in the source's scope could not be observed.
    Partial { reason: String },
}

/// The associations from one source at one revision. The source and revision
/// apply to every included association, including candidates. An empty complete
/// observation means there are no matches in this source's scope.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// An identifier for the rule set, field reader, registry or other source.
    pub source: String,
    /// An opaque version, digest or watermark assigned by that source.
    /// A partial observation with no matches may have no known revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    pub coverage: Coverage,
    pub associations: Vec<Association>,
}

/// A blocking, caller-supplied lookup provider.
pub trait Resolver: Send + Sync {
    /// Looks up an exact endpoint at each participating source.
    ///
    /// # Errors
    /// The provider could not complete its query. It may return partial
    /// observations with an explicit coverage reason instead.
    fn observe(&self, call: &Call, lookup: &Lookup) -> Result<Vec<Observation>, Problem>;
}

/// The answer of an asynchronous provider.
pub type ObserveFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<Observation>, Problem>> + Send + 'a>>;

/// A caller-supplied provider that awaits its own network or storage operations.
pub trait AsyncResolver: Send + Sync {
    /// Looks up the exact endpoint, using the supplied deadline and cancellation.
    fn observe<'a>(&'a self, call: &'a Call, lookup: &'a Lookup) -> ObserveFuture<'a>;
}

/// A verified reply to one lookup. No observations means no coverage.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Report {
    lookup: Lookup,
    observations: Vec<Observation>,
}

impl Report {
    #[must_use]
    pub const fn lookup(&self) -> &Lookup {
        &self.lookup
    }

    #[must_use]
    pub fn observations(&self) -> &[Observation] {
        &self.observations
    }

    /// Iterate over associations with their attribution and coverage.
    pub fn associations(&self) -> impl Iterator<Item = (&Observation, &Association)> {
        self.observations
            .iter()
            .flat_map(|source| source.associations.iter().map(move |entry| (source, entry)))
    }
}

/// Reads and verifies one lookup using a blocking provider.
///
/// # Errors
/// Invalid or out-of-scope evidence, cancellation, deadline or provider failure.
pub fn lookup(call: &Call, resolver: &dyn Resolver, lookup: Lookup) -> Result<Report, Problem> {
    call.check()?;
    lookup.validate()?;
    let result = resolver.observe(call, &lookup);
    call.check()?;
    checked_report(call, lookup, result?)
}

/// Reads and verifies one lookup using an asynchronous provider.
///
/// # Errors
/// Invalid or out-of-scope evidence, cancellation, deadline or provider failure.
pub async fn lookup_async(
    call: &Call,
    resolver: &dyn AsyncResolver,
    lookup: Lookup,
) -> Result<Report, Problem> {
    call.check()?;
    lookup.validate()?;
    let result = resolver.observe(call, &lookup).await;
    call.check()?;
    checked_report(call, lookup, result?)
}

fn checked_report(
    call: &Call,
    lookup: Lookup,
    observations: Vec<Observation>,
) -> Result<Report, Problem> {
    validate_observations(call, &observations, Some(&lookup))?;
    call.check()?;
    Ok(Report {
        lookup,
        observations,
    })
}

fn validate_observations(
    call: &Call,
    observations: &[Observation],
    lookup: Option<&Lookup>,
) -> Result<(), Problem> {
    let mut sources = BTreeSet::new();
    for observation in observations {
        call.check()?;
        require_text(&observation.source, "source")?;
        if let Some(revision) = &observation.revision {
            require_text(revision, "source revision")?;
        } else if observation.coverage == Coverage::Complete || !observation.associations.is_empty()
        {
            return Err(invalid(
                "known association evidence requires a source revision",
            ));
        }
        if !sources.insert(&observation.source) {
            return Err(invalid("duplicate source in association evidence"));
        }
        if let Coverage::Partial { reason } = &observation.coverage {
            require_text(reason, "partial coverage reason")?;
        }
        let mut pairs = BTreeSet::new();
        for entry in &observation.associations {
            call.check()?;
            entry.validate()?;
            if lookup.is_some_and(|target| !target.includes(entry)) {
                return Err(invalid("association does not match the requested endpoint"));
            }
            if !pairs.insert((&entry.workload, &entry.object)) {
                return Err(invalid("duplicate relationship in one association source"));
            }
        }
    }
    Ok(())
}

fn validate_object(id: &ObjectId) -> Result<(), Problem> {
    require_text(&id.authority, "object authority")?;
    let mut part = Some(&id.object);
    while let Some(object) = part {
        require_text(&object.kind.path(), "object kind")?;
        part = object.parent.as_deref();
    }
    Ok(())
}

fn require_text(value: &str, name: &str) -> Result<(), Problem> {
    if value.trim().is_empty() || value.contains('\0') {
        return Err(invalid(format!(
            "association evidence requires a valid {name}"
        )));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.observation.invalid", message)
}

/// An immutable in-memory index over caller-provided observations. Each edge
/// is stored once and both lookup directions use indices into that snapshot.
#[derive(Debug)]
pub struct Index {
    observations: Vec<Observation>,
    workloads: BTreeMap<WorkloadId, Vec<(usize, usize)>>,
    objects: BTreeMap<ObjectId, Vec<(usize, usize)>>,
}

impl Index {
    /// Builds both indices from the same source snapshots.
    ///
    /// # Errors
    /// Missing attribution, duplicate edges, invalid identity or cancellation.
    pub fn new(call: &Call, observations: Vec<Observation>) -> Result<Self, Problem> {
        validate_observations(call, &observations, None)?;
        let mut workloads = BTreeMap::<_, Vec<_>>::new();
        let mut objects = BTreeMap::<_, Vec<_>>::new();
        for (source, observation) in observations.iter().enumerate() {
            for (row, entry) in observation.associations.iter().enumerate() {
                call.check()?;
                workloads
                    .entry(entry.workload.clone())
                    .or_default()
                    .push((source, row));
                objects
                    .entry(entry.object.clone())
                    .or_default()
                    .push((source, row));
            }
        }
        call.check()?;
        Ok(Self {
            observations,
            workloads,
            objects,
        })
    }
}

impl Resolver for Index {
    fn observe(&self, call: &Call, lookup: &Lookup) -> Result<Vec<Observation>, Problem> {
        call.check()?;
        let matches = match lookup {
            Lookup::Workload(id) => self.workloads.get(id),
            Lookup::Object(id) => self.objects.get(id),
        };
        let mut reply: Vec<_> = self
            .observations
            .iter()
            .map(|source| Observation {
                source: source.source.clone(),
                revision: source.revision.clone(),
                coverage: source.coverage.clone(),
                associations: vec![],
            })
            .collect();
        for &(source, row) in matches.into_iter().flatten() {
            call.check()?;
            reply[source]
                .associations
                .push(self.observations[source].associations[row].clone());
        }
        Ok(reply)
    }
}

// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Exact build qualification and effective native field provenance.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use bigip_object::{FieldState, ObjectRef, Observation, Origin, Presence, Provenance};
use thiserror::Error;

use crate::inventory::View;

/// The exact vendor context of a reference bundle or target observation.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProductBuild {
    pub vendor: String,
    pub family: String,
    pub product: String,
    pub release: String,
    pub build: String,
    pub hotfix: Option<String>,
    pub edition: String,
    pub platform: String,
    pub modules: BTreeMap<String, String>,
    pub packages: BTreeMap<String, String>,
}

impl ProductBuild {
    fn is_exact(&self) -> bool {
        [
            &self.vendor,
            &self.family,
            &self.product,
            &self.release,
            &self.build,
            &self.edition,
            &self.platform,
        ]
        .into_iter()
        .all(|field| !field.is_empty())
    }
}

/// Meaning of the item in the published reference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Form {
    ShippedInstance,
    Template,
    FieldDefault,
    SystemGenerated,
    ExtensionSupplied,
    DocumentedExample,
}

/// Affirmative system or user marker observed at a target, independently of
/// whether its effective content matches the catalogue.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Classification {
    System(Provenance),
    User(Provenance),
    Unknown,
}

/// The native field and the exact place it won in the observed precedence.
#[derive(Clone, Eq, PartialEq)]
pub struct FieldLayer {
    pub key: ObjectRef,
    pub state: FieldState,
    pub source: Provenance,
}

impl fmt::Debug for FieldLayer {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("FieldLayer")
            .field("key", &self.key)
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gap {
    MissingObject,
    AbsentObject,
    UnreadField,
    ConflictingField,
    UnknownReference,
    UnqualifiedDefault,
    InheritanceCycle,
    InvalidParent,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectiveField {
    /// The observed material field when it can be proved.
    pub winner: Option<FieldLayer>,
    /// From the requested object through its proved parents, up to the winner.
    pub inheritance: Vec<FieldLayer>,
    /// The visible immediate parent for explicit overrides.
    pub shadowed: Option<FieldLayer>,
    pub gap: Option<Gap>,
}

/// A published reference entry with exact permitted use metadata.
#[derive(Clone, Eq, PartialEq)]
pub struct Entry {
    pub key: ObjectRef,
    pub form: Form,
    pub facts: BTreeMap<String, FieldState>,
}

impl fmt::Debug for Entry {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Entry")
            .field("key", &self.key)
            .field("form", &self.form)
            .finish_non_exhaustive()
    }
}

/// An immutable reference for one product build.
#[derive(Clone, Debug)]
pub struct Bundle {
    build: ProductBuild,
    revision: String,
    source: String,
    entries: BTreeMap<ObjectRef, Entry>,
}

/// Physical target and facet of a single capture.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaptureScope {
    pub build: ProductBuild,
    pub authority: String,
    pub member_incarnation: String,
    pub capture_revision: String,
    pub view: View,
    pub qualified_defaults: BTreeSet<(bigip_object::Kind, String, String)>,
}

/// One locally observed object. Parentage is supplied by the qualified kind
/// decoder. A general native reference does not create an inheritance edge.
#[derive(Clone)]
pub struct CapturedObject {
    pub observation: Observation,
    pub parent: Option<ObjectRef>,
    pub inherited_fields: BTreeSet<String>,
    pub classification: Classification,
}

impl fmt::Debug for CapturedObject {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("CapturedObject")
            .field("key", &self.observation.key)
            .field("parent", &self.parent)
            .field("classification", &self.classification)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Capture {
    scope: CaptureScope,
    objects: BTreeMap<ObjectRef, CapturedObject>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Agreement {
    Match,
    Mismatch,
    Unknown(Gap),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    pub result: Agreement,
    pub effective: EffectiveField,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Comparison {
    pub capture: CaptureScope,
    pub form: Form,
    pub classification: Classification,
    pub fields: BTreeMap<String, Finding>,
}

#[derive(Debug, Eq, Error, PartialEq)]
pub enum VendorError {
    #[error("incomplete or conflicting reference bundle")]
    InvalidBundle,
    #[error("incomplete, duplicated or wrong-scope capture")]
    InvalidCapture,
    #[error("the selected reference does not qualify this exact appliance build")]
    BuildMismatch,
    #[error("the selected bundle lacks an exact key")]
    MissingReference,
    #[error("no consumed fields were specified")]
    MissingFacets,
}

impl Bundle {
    /// Construct a reference bundle for an exact release, platform and build.
    ///
    /// # Errors
    ///
    /// Rejects incomplete metadata and duplicate native keys.
    pub fn new(
        build: ProductBuild,
        revision: String,
        source: String,
        entries: impl IntoIterator<Item = Entry>,
    ) -> Result<Self, VendorError> {
        if !build.is_exact() || revision.is_empty() || source.is_empty() {
            return Err(VendorError::InvalidBundle);
        }
        let mut indexed = BTreeMap::new();
        for entry in entries {
            if indexed.insert(entry.key.clone(), entry).is_some() {
                return Err(VendorError::InvalidBundle);
            }
        }
        Ok(Self {
            build,
            revision,
            source,
            entries: indexed,
        })
    }

    /// The immutable bundle revision.
    #[must_use]
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// The reference publisher's source identifier.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Read the exact reference entry in this pinned bundle.
    #[must_use]
    pub fn entry(&self, key: &ObjectRef) -> Option<&Entry> {
        self.entries.get(key)
    }

    /// Read the known references of one native kind in canonical order.
    pub fn known(&self, kind: &bigip_object::Kind) -> impl Iterator<Item = &Entry> {
        self.entries
            .values()
            .filter(move |entry| &entry.key.kind == kind)
    }

    /// Compare the consumed fields of one observed object to the immutable
    /// reference. Actual ownership remains outside this comparison.
    ///
    /// # Errors
    ///
    /// Fails for a missing reference or when the reference is from another
    /// exact build, package set or platform.
    pub fn compare(
        &self,
        expected: &ObjectRef,
        actual: &ObjectRef,
        fields: &BTreeSet<String>,
        capture: &Capture,
    ) -> Result<Comparison, VendorError> {
        if self.build != capture.scope.build {
            return Err(VendorError::BuildMismatch);
        }
        if fields.is_empty() {
            return Err(VendorError::MissingFacets);
        }
        let entry = self
            .entry(expected)
            .filter(|entry| entry.key.kind == actual.kind)
            .ok_or(VendorError::MissingReference)?;
        let classification = capture
            .objects
            .get(actual)
            .map_or(Classification::Unknown, |record| {
                record.classification.clone()
            });
        let fields = fields
            .iter()
            .map(|field| {
                let effective = capture.effective(actual, field);
                let result = match (
                    entry.facts.get(field).and_then(comparable),
                    effective.winner.as_ref(),
                    effective.gap,
                ) {
                    (_, _, Some(gap)) => Agreement::Unknown(gap),
                    (Some(expected), Some(winner), None) if expected.same_value(&winner.state) => {
                        Agreement::Match
                    }
                    (Some(_), Some(_), None) => Agreement::Mismatch,
                    _ => Agreement::Unknown(Gap::UnknownReference),
                };
                (field.clone(), Finding { result, effective })
            })
            .collect();
        Ok(Comparison {
            capture: capture.scope.clone(),
            form: entry.form,
            classification,
            fields,
        })
    }
}

impl Capture {
    /// Group observations attributed to a single member incarnation and cut.
    ///
    /// # Errors
    ///
    /// Rejects duplicated observations and rows outside the capture's authority.
    pub fn new(
        scope: CaptureScope,
        objects: impl IntoIterator<Item = CapturedObject>,
    ) -> Result<Self, VendorError> {
        if scope.member_incarnation.is_empty()
            || scope.authority.is_empty()
            || scope.capture_revision.is_empty()
            || !scope.build.is_exact()
        {
            return Err(VendorError::InvalidCapture);
        }
        let mut indexed = BTreeMap::new();
        for object in objects {
            if object.observation.authority.as_ref() != scope.authority
                || indexed
                    .insert(object.observation.key.clone(), object)
                    .is_some()
            {
                return Err(VendorError::InvalidCapture);
            }
        }
        Ok(Self {
            scope,
            objects: indexed,
        })
    }

    /// Explain an effective field using the same immutable capture all the way
    /// through the parent chain.
    #[must_use]
    pub fn effective(&self, key: &ObjectRef, field: &str) -> EffectiveField {
        let mut trace = EffectiveField {
            winner: None,
            inheritance: Vec::new(),
            shadowed: None,
            gap: None,
        };
        let mut current = key;
        let mut seen = BTreeSet::new();
        loop {
            if seen.len() == 32 || !seen.insert(current) {
                trace.gap = Some(Gap::InheritanceCycle);
                break;
            }
            let Some(record) = self.objects.get(current) else {
                trace.gap = Some(Gap::MissingObject);
                break;
            };
            let observation = &record.observation;
            if observation.presence != Presence::Present {
                trace.gap = Some(if observation.presence == Presence::Absent {
                    Gap::AbsentObject
                } else {
                    Gap::MissingObject
                });
                break;
            }
            if observation
                .differences
                .get(field)
                .is_some_and(|sources| !sources.is_empty())
            {
                trace.gap = Some(Gap::ConflictingField);
                break;
            }
            let state = observation.field(field);
            let layer = FieldLayer {
                key: current.clone(),
                source: observation.source_of(field).clone(),
                state: state.clone(),
            };
            trace.inheritance.push(layer.clone());
            match &state {
                FieldState::Known {
                    origin: Origin::Inherited { from },
                    ..
                } => {
                    let Some(parent) =
                        inheritance_parent(record, field).filter(|parent| *parent == from)
                    else {
                        trace.gap = Some(Gap::InvalidParent);
                        break;
                    };
                    current = parent;
                }
                FieldState::Unset if record.inherited_fields.contains(field) => {
                    let Some(parent) = inheritance_parent(record, field) else {
                        trace.gap = Some(Gap::InvalidParent);
                        break;
                    };
                    current = parent;
                }
                FieldState::Unset => {
                    trace.gap = Some(Gap::UnqualifiedDefault);
                    break;
                }
                FieldState::Known {
                    origin: Origin::Default { version },
                    ..
                } if !self.scope.qualified_defaults.contains(&(
                    current.kind.clone(),
                    field.to_owned(),
                    version.to_string(),
                )) =>
                {
                    trace.gap = Some(Gap::UnqualifiedDefault);
                    break;
                }
                FieldState::Unread(_) | FieldState::Opaque(_) => {
                    trace.gap = Some(Gap::UnreadField);
                    break;
                }
                FieldState::Known { .. } | FieldState::ExplicitNull => {
                    if trace.inheritance.iter().any(|ancestor| matches!(
                        &ancestor.state,
                        FieldState::Known { origin: Origin::Inherited { .. }, .. } if !ancestor.state.same_value(&state)
                    )) {
                        trace.gap = Some(Gap::ConflictingField);
                    } else {
                        trace.winner = Some(layer);
                        trace.shadowed = inheritance_parent(record, field)
                            .and_then(|parent| self.objects.get(parent))
                            .and_then(|parent| explicit_parent(parent, field));
                    }
                    break;
                }
            }
        }
        trace
    }
}

fn comparable(state: &FieldState) -> Option<&FieldState> {
    match state {
        FieldState::Known { .. } | FieldState::ExplicitNull | FieldState::Unset => Some(state),
        FieldState::Unread(_) | FieldState::Opaque(_) => None,
    }
}

fn inheritance_parent<'a>(record: &'a CapturedObject, field: &str) -> Option<&'a ObjectRef> {
    record.parent.as_ref().filter(|parent| {
        parent.kind == record.observation.key.kind && record.inherited_fields.contains(field)
    })
}

fn explicit_parent(record: &CapturedObject, field: &str) -> Option<FieldLayer> {
    let observation = &record.observation;
    if observation.presence != Presence::Present
        || observation
            .differences
            .get(field)
            .is_some_and(|sources| !sources.is_empty())
    {
        return None;
    }
    let FieldState::Known {
        origin: Origin::Explicit,
        ..
    } = observation.fields.get(field)?
    else {
        return None;
    };
    Some(FieldLayer {
        key: observation.key.clone(),
        source: observation.source_of(field).clone(),
        state: observation.field(field),
    })
}

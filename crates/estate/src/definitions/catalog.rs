// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, btree_map::Entry};

use serde_json::Value;

use super::{DefinitionError, Digest, Document, DocumentRole, Location, pointer};

/// One of the four kinds of portable definition.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DefinitionKind {
    Workload,
    Shared,
    Onboarding,
    Estate,
}

impl DefinitionKind {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "workload" => Some(Self::Workload),
            "shared" => Some(Self::Shared),
            "onboarding" => Some(Self::Onboarding),
            "estate" => Some(Self::Estate),
            _ => None,
        }
    }
}

/// A fully scoped immutable definition reference.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DefinitionPin {
    pub domain: String,
    pub partition: Option<String>,
    pub kind: DefinitionKind,
    pub id: String,
    pub revision: String,
}

/// Authenticated deployment scope. A definition's accountable owner is a
/// separate identity from the deployment principal.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DeploymentKey {
    pub domain: String,
    pub environment: String,
    pub tenant: String,
    pub owner_identity: String,
}

/// Exact assignment revision within one deployment scope.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AssignmentKey {
    pub deployment: DeploymentKey,
    pub id: String,
    pub revision: String,
}

/// Host-authenticated permission to use one exact definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefinitionGrant {
    pub owner: String,
    pub content: Digest,
}

/// The authority's authenticated input for resolving one accepted assignment.
/// Populate it from the caller's authority, independently from YAML content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssignmentGrant {
    pub assignment: AssignmentKey,
    pub content: Digest,
    pub definitions: BTreeMap<DefinitionPin, DefinitionGrant>,
}

/// The exact assignment and root definitions that the SDK is allowed to compile.
#[derive(Debug)]
pub struct ResolvedAssignment<'catalog> {
    pub assignment: &'catalog Document,
    pub definition: &'catalog Document,
    pub estate: &'catalog Document,
}

/// The selected use of an authenticated export.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportMode {
    Value,
    Borrow,
    Derive,
}

/// An exact export and its declaring source. Installing or attaching a borrowed
/// projection requires independent owner and consumer authority later.
#[derive(Debug)]
pub struct ResolvedImport<'catalog> {
    pub pin: DefinitionPin,
    pub definition: &'catalog Document,
    pub export: &'catalog Value,
    pub mode: ImportMode,
    pub source: Location,
}

/// An immutable-pin catalogue. Reading or populating this catalogue performs no
/// external effects and grants no permission to use a record.
#[derive(Debug, Default)]
pub struct Catalog {
    definitions: BTreeMap<DefinitionPin, Document>,
    assignments: BTreeMap<AssignmentKey, Document>,
}

impl Catalog {
    /// Index a definition in a namespace selected by the host.
    ///
    /// Identical content is idempotent and keeps its first source location.
    ///
    /// # Errors
    ///
    /// Rejects records of the wrong role, empty scopes and competing contents
    /// under the same immutable pin.
    pub fn insert_definition(
        &mut self,
        domain: &str,
        partition: Option<&str>,
        document: Document,
    ) -> Result<DefinitionPin, DefinitionError> {
        if document.role() != DocumentRole::Definition {
            return Err(document.input_error("", "expected a definition document"));
        }
        let pin = read_pin(&document, "", domain, partition)?;
        add(&mut self.definitions, pin.clone(), document)?;
        Ok(pin)
    }

    /// Index an assignment by its declared deployment scope and exact revision.
    ///
    /// # Errors
    ///
    /// Rejects records of the wrong role and competing contents under the same
    /// immutable assignment revision.
    pub fn insert_assignment(
        &mut self,
        document: Document,
    ) -> Result<AssignmentKey, DefinitionError> {
        if document.role() != DocumentRole::Assignment {
            return Err(document.input_error("", "expected an assignment document"));
        }
        let key = AssignmentKey {
            deployment: DeploymentKey {
                domain: text(&document, "/deployment/domain")?.into(),
                environment: text(&document, "/deployment/environment")?.into(),
                tenant: text(&document, "/deployment/tenant")?.into(),
                owner_identity: text(&document, "/deployment/ownerIdentity")?.into(),
            },
            id: text(&document, "/id")?.into(),
            revision: text(&document, "/revision")?.into(),
        };
        add(&mut self.assignments, key.clone(), document)?;
        Ok(key)
    }

    /// Resolve the root and estate in the assignment's authenticated scope.
    ///
    /// # Errors
    ///
    /// Returns an explicit blocker on a mismatched grant, a changed digest or
    /// owner, or a missing exact revision. It never searches another namespace
    /// or silently chooses another revision.
    pub fn resolve(
        &self,
        key: &AssignmentKey,
        grant: &AssignmentGrant,
    ) -> Result<ResolvedAssignment<'_>, DefinitionError> {
        let assignment = self.check_assignment(key, grant)?;
        let domain = &key.deployment.domain;
        let definition = self.lookup(assignment, "/definition", domain, grant)?;
        let estate = self.lookup(assignment, "/estate", domain, grant)?;
        Ok(ResolvedAssignment {
            assignment,
            definition,
            estate,
        })
    }

    fn check_assignment(
        &self,
        key: &AssignmentKey,
        grant: &AssignmentGrant,
    ) -> Result<&Document, DefinitionError> {
        if &grant.assignment != key {
            return Err(DefinitionError::OutsideGrant {
                at: catalog_location(),
            });
        }
        let assignment = self
            .assignments
            .get(key)
            .ok_or_else(|| DefinitionError::Unavailable {
                at: catalog_location(),
            })?;
        if assignment.digest() != grant.content {
            return Err(DefinitionError::OutsideGrant {
                at: assignment.failure_at(""),
            });
        }
        Ok(assignment)
    }

    /// Resolve one reachable import of an authenticated definition. The returned
    /// export grants no installation authority.
    ///
    /// # Errors
    ///
    /// Rejects ungranted definitions, absent exports and incompatible import forms.
    pub fn resolve_import(
        &self,
        parent: &DefinitionPin,
        alias: &str,
        grant: &AssignmentGrant,
    ) -> Result<ResolvedImport<'_>, DefinitionError> {
        self.check_assignment(&grant.assignment, grant)?;
        let document = self.granted_definition(parent, grant, catalog_location)?;
        let path = pointer("/imports", alias);
        let pin_path = format!("{path}/pin");
        let pin = read_pin(
            document,
            &pin_path,
            &parent.domain,
            parent.partition.as_deref(),
        )?;
        let definition = self.granted_definition(&pin, grant, || document.failure_at(&pin_path))?;
        let export_name = text(document, &format!("{path}/export"))?;
        let export_path = pointer("/exports", export_name);
        let export = definition.value().pointer(&export_path).ok_or_else(|| {
            DefinitionError::Unavailable {
                at: document.failure_at(&path),
            }
        })?;
        if export.get("consumers").is_some_and(|consumers| {
            !consumers.as_array().is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| entry.as_str() == Some(&grant.assignment.deployment.tenant))
            })
        }) {
            return Err(DefinitionError::OutsideGrant {
                at: document.failure_at(&path),
            });
        }
        let mode = match (
            text(document, &format!("{path}/as"))?,
            definition
                .value()
                .pointer("/spec/form")
                .and_then(Value::as_str),
        ) {
            ("value", Some("value")) => ImportMode::Value,
            ("borrow", Some("installed")) => ImportMode::Borrow,
            ("derive", Some("template")) => ImportMode::Derive,
            _ => {
                return Err(document
                    .input_error(&path, "import use is incompatible with the selected export"));
            }
        };
        if let Some(representation) = document.value().pointer(&format!("{path}/representation")) {
            let exact = definition.value().pointer("/spec/representation") == Some(representation);
            let one_of = definition
                .value()
                .pointer("/spec/representations")
                .and_then(Value::as_array)
                .is_some_and(|options| options.contains(representation));
            if !exact && !one_of {
                return Err(document.input_error(&path, "import representation is unavailable"));
            }
        }
        Ok(ResolvedImport {
            pin,
            definition,
            export,
            mode,
            source: document.failure_at(&path),
        })
    }

    fn lookup(
        &self,
        referring: &Document,
        path: &str,
        domain: &str,
        grant: &AssignmentGrant,
    ) -> Result<&Document, DefinitionError> {
        let pin = read_pin(referring, path, domain, None)?;
        self.granted_definition(&pin, grant, || referring.failure_at(path))
    }

    fn granted_definition(
        &self,
        pin: &DefinitionPin,
        grant: &AssignmentGrant,
        location: impl Fn() -> Location,
    ) -> Result<&Document, DefinitionError> {
        let permitted = grant
            .definitions
            .get(pin)
            .ok_or_else(|| DefinitionError::OutsideGrant { at: location() })?;
        let document = self
            .definitions
            .get(pin)
            .ok_or_else(|| DefinitionError::Unavailable { at: location() })?;
        if permitted.content != document.digest() || permitted.owner != text(document, "/owner")? {
            return Err(DefinitionError::OutsideGrant { at: location() });
        }
        Ok(document)
    }
}

fn add<K: Ord>(
    map: &mut BTreeMap<K, Document>,
    key: K,
    document: Document,
) -> Result<(), DefinitionError> {
    match map.entry(key) {
        Entry::Vacant(slot) => {
            slot.insert(document);
        }
        Entry::Occupied(slot) if slot.get().digest() != document.digest() => {
            return Err(DefinitionError::PinConflict {
                first: Box::new(slot.get().failure_at("/revision")),
                second: Box::new(document.failure_at("/revision")),
            });
        }
        Entry::Occupied(_) => {}
    }
    Ok(())
}

fn read_pin(
    source: &Document,
    path: &str,
    domain: &str,
    partition: Option<&str>,
) -> Result<DefinitionPin, DefinitionError> {
    let kind = format!("{path}/kind");
    let domain = source
        .value()
        .pointer(&format!("{path}/domain"))
        .and_then(Value::as_str)
        .unwrap_or(domain);
    let partition = source
        .value()
        .pointer(&format!("{path}/partition"))
        .and_then(Value::as_str)
        .or(partition);
    if domain.is_empty() || partition.is_some_and(str::is_empty) {
        return Err(source.input_error(path, "definition namespace is empty"));
    }
    Ok(DefinitionPin {
        domain: domain.into(),
        partition: partition.map(str::to_owned),
        kind: DefinitionKind::parse(text(source, &kind)?)
            .ok_or_else(|| source.input_error(&kind, "unrecognised definition kind"))?,
        id: text(source, &format!("{path}/id"))?.into(),
        revision: text(source, &format!("{path}/revision"))?.into(),
    })
}

fn text<'a>(document: &'a Document, path: &str) -> Result<&'a str, DefinitionError> {
    document
        .value()
        .pointer(path)
        .and_then(Value::as_str)
        .ok_or_else(|| document.input_error(path, "expected a string"))
}

fn catalog_location() -> Location {
    Location {
        file: "assignment catalogue".into(),
        document: 0,
        path: String::new(),
        position: super::Position::default(),
    }
}

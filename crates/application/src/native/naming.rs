// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The native names of the components that give none.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_object::{ObjectRef, Schema};
use serde::{Deserialize, Serialize};

use super::{
    Document, SitePlacement,
    compile::{PlacementInput, full_path, labels_of},
    dimensions::expand,
    invalid,
};

/// The names of one organisation.
///
/// [`render`](Self::render) proposes a name for a new object.
/// [`recognise`](Self::recognise) reads a name that is there already. It gives
/// evidence, and never ownership.
pub trait NamingPolicy {
    /// The version of the rules, such as `acme-3`. Each name keeps the version
    /// that gave it.
    fn version(&self) -> String;

    /// The name of a new object, or `None` if no rule applies.
    ///
    /// # Errors
    /// A fact that the rule needs is not there, or a problem of the policy.
    fn render(&self, request: &NameRequest) -> Result<Option<ProposedName>, Problem>;

    /// All the readings of a name. More than one is ambiguous, and a person
    /// decides.
    ///
    /// # Errors
    /// A problem of the policy.
    fn recognise(&self, object: &ObjectRef) -> Result<Vec<NameMatch>, Problem> {
        let _ = object;
        Ok(Vec::new())
    }
}

/// What a policy knows when it gives a name.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct NameRequest {
    /// The logical identifier: the component and its dimensions.
    pub id: String,
    /// The component in the document.
    pub component: String,
    /// The native kind, such as `ltm/virtual`.
    pub kind: String,
    pub application: String,
    pub owner: String,
    pub role: String,
    /// The authority that the placement selected.
    pub authority: String,
    /// The only folder that the placement permits, if it gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default)]
    pub dimensions: BTreeMap<String, String>,
    /// The inventory labels of the selected unit.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// The verified results that the name depends on, such as an address.
    #[serde(default)]
    pub facts: BTreeMap<String, String>,
}

/// A name that a policy proposes.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct ProposedName {
    /// The full path, such as `/Common/VS_WEB_443`.
    pub path: String,
    /// The identifier of the rule.
    pub rule: String,
    /// Why the rule gives this name, for a review.
    #[serde(default)]
    pub explanation: String,
}

/// One reading of a name that is there already.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct NameMatch {
    pub rule: String,
    pub labels: BTreeMap<String, String>,
}

/// Facts for the names, by component.
pub type NameFacts = BTreeMap<String, BTreeMap<String, String>>;

/// Where a name comes from.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NameSource {
    /// The document gives the name.
    Explicit,
    /// The object was there before the document.
    Adopted,
    /// A rule of a policy gave the name.
    Policy {
        version: String,
        rule: String,
        explanation: String,
    },
}

/// The name of one component on one authority.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct NameBinding {
    pub id: String,
    pub authority: String,
    pub kind: String,
    pub path: String,
    pub source: NameSource,
}

/// The names of a document. Keep them with the release, and give them to the
/// next one: a name that is bound does not change with the policy.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Names(Vec<NameBinding>);

impl Names {
    /// Binds a component to an object that is there already. The object keeps
    /// its name. This does not give ownership of the object.
    #[must_use]
    pub fn adopt(
        mut self,
        id: impl Into<String>,
        authority: impl Into<String>,
        object: &ObjectRef,
    ) -> Self {
        self.0.push(NameBinding {
            id: id.into(),
            authority: authority.into(),
            kind: object.kind.path(),
            path: object.name.as_deref().unwrap_or_default().to_owned(),
            source: NameSource::Adopted,
        });
        self
    }

    pub fn iter(&self) -> impl Iterator<Item = &NameBinding> {
        self.0.iter()
    }

    #[must_use]
    pub fn get(&self, id: &str, authority: &str) -> Option<&NameBinding> {
        self.iter()
            .find(|name| name.id == id && name.authority == authority)
    }
}

pub(super) fn names(
    document: &Document,
    schema: &Schema,
    placement: &SitePlacement,
    policy: &dyn NamingPolicy,
    facts: &NameFacts,
    bound: &Names,
) -> Result<Names, Problem> {
    let mut seen = BTreeSet::new();
    for name in bound.iter() {
        if !seen.insert((&name.id, &name.authority)) {
            return Err(conflict(format!(
                "component {} has two names on {}",
                name.id, name.authority
            )));
        }
    }
    if let Some(name) = facts
        .keys()
        .find(|name| !document.components.contains_key(*name))
    {
        return Err(invalid(format!(
            "there are facts for the unknown component {name}"
        )));
    }
    let labels = labels_of(document);
    let mut found: Vec<NameBinding> = Vec::new();
    for (&component, family) in &expand(document, Some(placement))? {
        for instance in family {
            let (id, explicit) = (&instance.id, instance.component.name.is_some());
            let Some(role) = &instance.component.role else {
                if explicit {
                    continue;
                }
                return Err(missing(format!(
                    "component {id} has no role, so it needs an explicit name"
                )));
            };
            let target =
                PlacementInput::Sites(placement).target(role, &instance.bindings, &labels, id)?;
            let kind = &instance.component.kind;
            let old = bound.get(id, target.authority);
            if let Some(old) = old
                && (old.kind != *kind || (explicit && old.path != instance.native_name))
            {
                return Err(conflict(format!(
                    "component {id} is bound to {} {} on {}: a new name is a rename",
                    old.kind, old.path, old.authority
                )));
            }
            let (path, source) = if let Some(old) = old {
                (old.path.clone(), old.source.clone())
            } else if explicit {
                (instance.native_name.clone(), NameSource::Explicit)
            } else {
                let request = NameRequest {
                    id: id.clone(),
                    component: component.to_owned(),
                    kind: kind.clone(),
                    application: document.application.clone(),
                    owner: document.owner.clone(),
                    role: role.clone(),
                    authority: target.authority.to_owned(),
                    folder: target.folder.map(str::to_owned),
                    dimensions: instance.bindings.clone(),
                    labels: target.labels.cloned().unwrap_or_default(),
                    facts: facts.get(component).cloned().unwrap_or_default(),
                };
                render(policy, &request)?
            };
            if !full_path(&path) {
                return Err(malformed(id, &path, "is not a full path"));
            }
            if schema.get(&kind.as_str().into()).is_none() {
                return Err(invalid(format!("component {id} needs a catalogue kind")));
            }
            if let Some(other) = found.iter().find(|other| {
                other.authority == target.authority && other.kind == *kind && other.path == path
            }) {
                return Err(conflict(format!(
                    "components {} and {id} both get {kind} {path} on {}",
                    other.id, other.authority
                )));
            }
            found.push(NameBinding {
                id: id.clone(),
                authority: target.authority.to_owned(),
                kind: kind.clone(),
                path,
                source,
            });
        }
    }
    Ok(Names(found))
}

fn render(
    policy: &dyn NamingPolicy,
    request: &NameRequest,
) -> Result<(String, NameSource), Problem> {
    let version = policy.version();
    let proposed = policy.render(request)?.ok_or_else(|| {
        missing(format!(
            "no naming rule of {version} applies to component {}",
            request.id
        ))
    })?;
    if let Some(folder) = &request.folder
        && !proposed
            .path
            .strip_prefix(folder.trim_end_matches('/'))
            .is_some_and(|rest| rest.starts_with('/'))
    {
        return Err(malformed(
            &request.id,
            &proposed.path,
            &format!("is outside the folder {folder}"),
        ));
    }
    let source = NameSource::Policy {
        version,
        rule: proposed.rule,
        explanation: proposed.explanation,
    };
    Ok((proposed.path, source))
}

fn missing(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.naming.missing", message)
}

fn malformed(id: &str, path: &str, fault: &str) -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.naming.invalid",
        format!("the name {path} of component {id} {fault}"),
    )
}

fn conflict(message: impl Into<String>) -> Problem {
    Problem::new(Class::Conflict, "bigip.naming.conflict", message)
}

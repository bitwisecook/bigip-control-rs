// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Composite kinds: a pack gives a kind that expands into other components.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use bigip_call::{Problem, secret::SecretToken};
use serde::Deserialize;
use serde_json::Value as Json;

use super::{
    Component, Document, Management, References,
    dimensions::{MAX_INSTANCES, identifier},
    invalid,
};

/// The number of composite kinds that can be inside each other.
const MAX_DEPTH: usize = 8;

/// The composite kind that produced a component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The component of the document that used the kind.
    pub component: String,
    /// The composite kinds from the outside in, such as `acme/internet-service`.
    pub kinds: Vec<String>,
    /// The version of the pack of the innermost kind.
    pub version: u32,
}

/// One version of a pack with composite kinds.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    #[serde(rename = "pack")]
    name: String,
    version: u32,
    kinds: BTreeMap<String, Composite>,
}

impl fmt::Debug for Pack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pack")
            .field("name", &self.name)
            .field("version", &self.version)
            .field("kinds", &self.kinds.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Composite {
    #[serde(default)]
    parameters: BTreeMap<String, Parameter>,
    components: BTreeMap<String, Component>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Parameter {
    #[serde(rename = "type")]
    form: Form,
    default: Option<Json>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Form {
    Integer,
    Boolean,
    String,
    /// A component of the document that uses the composite kind.
    Component,
    /// A secret token. The value of a secret is refused.
    Secret,
}

/// A component parameter is a name, or a reference that an outer composite
/// kind resolved.
fn component_name(value: &Json) -> Option<&str> {
    value.as_str().or_else(|| super::reference(value))
}

impl Form {
    fn accepts(self, value: &Json) -> bool {
        match self {
            Self::Integer => value.as_i64().is_some(),
            Self::Boolean => value.is_boolean(),
            Self::String => value.is_string(),
            Self::Component => component_name(value).is_some(),
            Self::Secret => serde_json::from_value::<SecretToken>(value.clone()).is_ok(),
        }
    }
}

impl Pack {
    /// Reads one pack in YAML or JSON.
    ///
    /// # Errors
    /// The input is malformed, or a name or a default is not valid.
    pub fn parse(text: &str) -> Result<Self, Problem> {
        let pack: Self = serde_yaml_ng::from_str(text).map_err(|error| {
            let location = error.location().map_or_else(String::new, |location| {
                format!(" at line {}, column {}", location.line(), location.column())
            });
            invalid(format!("invalid workload pack{location}"))
        })?;
        if !identifier(&pack.name) || pack.version == 0 || pack.kinds.is_empty() {
            return Err(invalid(
                "a workload pack needs a name, a version from 1 and kinds",
            ));
        }
        for (name, kind) in &pack.kinds {
            let shown = format!("{}/{name}", pack.name);
            if !identifier(name) || kind.components.is_empty() {
                return Err(invalid(format!(
                    "composite kind {shown} needs a valid name and components"
                )));
            }
            if let Some(name) = kind.components.keys().find(|name| !identifier(name)) {
                return Err(invalid(format!(
                    "composite kind {shown} has the invalid component name {name}"
                )));
            }
            for (name, parameter) in &kind.parameters {
                if !identifier(name)
                    || parameter
                        .default
                        .as_ref()
                        .is_some_and(|value| !parameter.form.accepts(value))
                {
                    return Err(invalid(format!(
                        "composite kind {shown} parameter {name} needs a valid name and a default of its type"
                    )));
                }
            }
        }
        Ok(pack)
    }
}

/// The packs that a program supplies to an expansion.
#[derive(Clone, Debug, Default)]
pub struct Packs(BTreeMap<(String, u32), Pack>);

impl Packs {
    /// Makes a set of packs. More than one version of a pack can be in it.
    ///
    /// # Errors
    /// Two packs have the same name and version.
    pub fn new(packs: impl IntoIterator<Item = Pack>) -> Result<Self, Problem> {
        let mut found = BTreeMap::new();
        for pack in packs {
            let key = (pack.name.clone(), pack.version);
            if found.insert(key, pack).is_some() {
                return Err(invalid("a workload pack is supplied twice"));
            }
        }
        Ok(Self(found))
    }
}

pub(super) fn expand(document: &Document, packs: &Packs) -> Result<Document, Problem> {
    for (name, version) in &document.packs {
        if !packs.0.contains_key(&(name.clone(), *version)) {
            return Err(invalid(format!(
                "pack {name} version {version} is not supplied"
            )));
        }
    }
    let mut expansion = Expansion {
        document,
        packs,
        components: BTreeMap::new(),
    };
    for (name, component) in &document.components {
        if component.when.is_some() {
            return Err(invalid(format!(
                "component {name} has a condition outside a composite kind"
            )));
        }
        expansion.add(name, component.clone(), &[])?;
    }
    let mut expanded = document.clone();
    expanded.packs.clear();
    expanded.components = expansion.components;
    Ok(expanded)
}

struct Expansion<'a> {
    document: &'a Document,
    packs: &'a Packs,
    components: BTreeMap<String, Component>,
}

impl<'a> Expansion<'a> {
    /// The composite kind of a component, with the version of its pack.
    fn composite(&self, kind: &str) -> Result<Option<(&'a Composite, u32)>, Problem> {
        let Some((pack, name)) = kind.split_once('/') else {
            return Ok(None);
        };
        let Some(version) = self.document.packs.get(pack) else {
            return Ok(None);
        };
        self.packs.0[&(pack.to_owned(), *version)]
            .kinds
            .get(name)
            .map(|composite| Some((composite, *version)))
            .ok_or_else(|| invalid(format!("pack {pack} version {version} has no kind {name}")))
    }

    fn add(&mut self, id: &str, component: Component, outer: &[String]) -> Result<(), Problem> {
        let Some((composite, version)) = self.composite(&component.kind)? else {
            if self.components.len() == MAX_INSTANCES {
                return Err(invalid(format!(
                    "a workload can expand to at most {MAX_INSTANCES} components"
                )));
            }
            if self.components.insert(id.to_owned(), component).is_some() {
                return Err(invalid(format!("the expansion has two components {id}")));
            }
            return Ok(());
        };
        if outer.contains(&component.kind) || outer.len() == MAX_DEPTH {
            return Err(invalid(format!(
                "component {id} expands {} inside itself or too deep",
                component.kind
            )));
        }
        if component.role.is_some()
            || component.name.is_some()
            || component.management != Management::Managed
            || !component.for_each.is_empty()
            || !component.uses.is_empty()
            || component.document.is_some()
            || !component.bridges.is_empty()
        {
            return Err(invalid(format!(
                "component {id} of the composite kind {} takes only parameters in its spec",
                component.kind
            )));
        }
        let scope = self.scope(id, &component, composite)?;
        let mut kinds = outer.to_vec();
        kinds.push(component.kind.clone());
        let root = component
            .origin
            .map_or_else(|| id.to_owned(), |origin| origin.component);
        for (name, template) in &composite.components {
            if scope.omitted.contains(name.as_str()) {
                continue;
            }
            let mut made = scope.fill(name, template)?;
            made.origin = Some(Origin {
                component: root.clone(),
                kinds: kinds.clone(),
                version,
            });
            self.add(&format!("{id}.{name}"), made, &kinds)?;
        }
        Ok(())
    }

    fn scope<'c>(
        &self,
        id: &'c str,
        component: &Component,
        composite: &'c Composite,
    ) -> Result<Scope<'c>, Problem> {
        if let Some(name) = component
            .spec
            .keys()
            .find(|name| !composite.parameters.contains_key(*name))
        {
            return Err(invalid(format!("component {id} has no parameter {name}")));
        }
        let mut values = BTreeMap::new();
        for (name, parameter) in &composite.parameters {
            if self.document.dimensions.contains_key(name) {
                return Err(invalid(format!(
                    "component {id} parameter {name} has the name of a dimension"
                )));
            }
            let value = component
                .spec
                .get(name)
                .or(parameter.default.as_ref())
                .ok_or_else(|| invalid(format!("component {id} needs the parameter {name}")))?;
            if !parameter.form.accepts(value) {
                return Err(invalid(format!(
                    "component {id} parameter {name} needs a {} value",
                    match parameter.form {
                        Form::Integer => "whole number",
                        Form::Boolean => "boolean",
                        Form::String => "text",
                        Form::Component => "component name",
                        Form::Secret => "secret token",
                    }
                )));
            }
            values.insert(name.as_str(), (parameter.form, value.clone()));
        }
        let mut omitted = BTreeSet::new();
        for (name, template) in &composite.components {
            let Some(condition) = &template.when else {
                continue;
            };
            match values.get(condition.as_str()) {
                Some((Form::Boolean, Json::Bool(true))) => {}
                Some((Form::Boolean, _)) => {
                    omitted.insert(name.as_str());
                }
                _ => {
                    return Err(invalid(format!(
                        "component {id}.{name} needs a boolean parameter as its condition"
                    )));
                }
            }
        }
        Ok(Scope {
            id,
            composite,
            values,
            omitted,
        })
    }
}

/// The parameters of one use of a composite kind.
struct Scope<'a> {
    id: &'a str,
    composite: &'a Composite,
    values: BTreeMap<&'a str, (Form, Json)>,
    omitted: BTreeSet<&'a str>,
}

impl Scope<'_> {
    fn fill(&self, name: &str, template: &Component) -> Result<Component, Problem> {
        let id = format!("{}.{name}", self.id);
        let mut made = template.clone();
        made.when = None;
        made.name = template.name.as_deref().map(|name| self.name(name));
        for value in made.spec.values_mut() {
            self.value(&id, value)?;
        }
        made.uses.clear();
        for (slot, references) in &template.uses {
            if matches!(references, References::Other(_)) {
                made.uses.insert(slot.clone(), references.clone());
                continue;
            }
            let kept: Vec<_> = references
                .names()
                .iter()
                .filter(|target| !self.omitted.contains(target.as_str()))
                .map(|target| self.reference(&id, target))
                .collect::<Result<_, _>>()?;
            // A slot whose every component is left out is not managed.
            if !kept.is_empty() {
                made.uses.insert(slot.clone(), References::Many(kept));
            }
        }
        for bridge in &mut made.bridges {
            bridge.to = self.reference(&id, &bridge.to)?;
            bridge.name = self.name(&bridge.name);
            bridge.entry = bridge.entry.as_deref().map(|entry| self.name(entry));
        }
        Ok(made)
    }

    /// Puts the text of each parameter in a native name. A placeholder that is
    /// not a parameter stays, because it can be a dimension.
    fn name(&self, template: &str) -> String {
        let mut name = String::new();
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            let (literal, tail) = rest.split_at(start);
            name.push_str(literal);
            let end = tail.find('}').map_or(tail.len(), |end| end + 1);
            let (placeholder, tail) = tail.split_at(end);
            match self.values.get(placeholder.trim_matches(['{', '}'])) {
                Some((_, Json::String(text))) => name.push_str(text),
                Some((_, Json::Number(number))) => name.push_str(&number.to_string()),
                _ => name.push_str(placeholder),
            }
            rest = tail;
        }
        name + rest
    }

    /// Resolves the parameters and the component references of a field.
    fn value(&self, id: &str, value: &mut Json) -> Result<(), Problem> {
        match value {
            Json::Object(fields) if fields.len() == 1 && fields.contains_key("parameter") => {
                let (_, found) = fields["parameter"]
                    .as_str()
                    .and_then(|name| self.values.get(name))
                    .ok_or_else(|| invalid(format!("component {id} uses an unknown parameter")))?;
                *value = found.clone();
            }
            Json::Object(fields) if fields.len() == 1 && fields.contains_key("ref") => {
                let target = fields["ref"]
                    .as_str()
                    .ok_or_else(|| invalid(format!("component {id} has an invalid reference")))?;
                if self.omitted.contains(target) {
                    return Err(invalid(format!(
                        "component {id} needs {target}, which its condition leaves out"
                    )));
                }
                *value = serde_json::json!({"ref": self.reference(id, target)?});
            }
            Json::Object(fields) => {
                for value in fields.values_mut() {
                    self.value(id, value)?;
                }
            }
            Json::Array(items) => {
                for item in items {
                    self.value(id, item)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The identifier of a referenced component: one of the composite kind, or
    /// the one that a component parameter names.
    fn reference(&self, id: &str, target: &str) -> Result<String, Problem> {
        if self.composite.components.contains_key(target) {
            return Ok(format!("{}.{target}", self.id));
        }
        match self.values.get(target) {
            Some((Form::Component, outer)) if component_name(outer).is_some() => {
                Ok(component_name(outer).unwrap_or_default().to_owned())
            }
            _ => Err(invalid(format!(
                "component {id} refers to unknown component {target}"
            ))),
        }
    }
}

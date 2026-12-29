// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Inputs that a document names and a program supplies: content artefacts, and
//! values that are known only after another resource applies.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;
use bigip_object::KindSchema;
use serde_json::Value as Json;

use super::{Content, Document, expression, invalid};

/// The field of an observation that holds the code of an object.
pub(super) const CODE: &str = "code";
/// The format of an artefact with the source of an iRule.
const IRULE: &str = "irule";

pub(super) fn with_artefacts(
    document: &Document,
    verified: impl Fn(&str) -> Result<String, Problem>,
) -> Result<Document, Problem> {
    let mut resolved = document.clone();
    for (name, component) in &mut resolved.components {
        let Some(content) = &mut component.document else {
            continue;
        };
        if !content.artifact.strip_prefix("sha256:").is_some_and(|hex| {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        }) {
            return Err(invalid(format!(
                "component {name} needs an artefact such as sha256:<64 lower case hexadecimal digits>"
            )));
        }
        content.text = Some(verified(&content.artifact)?);
    }
    Ok(resolved)
}

pub(super) fn is_rule(kind: &KindSchema) -> bool {
    kind.code.is_some() && matches!(kind.kind.path().as_str(), "ltm/rule" | "gtm/rule")
}

/// The source of an iRule that a document has in its text, or `None` for
/// another field.
pub(super) fn inline_code<'a>(
    instance: &super::dimensions::Instance<'_>,
    kind: &KindSchema,
    field: &str,
    value: &'a Json,
) -> Result<Option<&'a str>, Problem> {
    if field != CODE || !is_rule(kind) {
        return Ok(None);
    }
    let component = &instance.id;
    if instance.component.document.is_some() {
        return Err(invalid(format!(
            "component {component} has its code in both spec and document"
        )));
    }
    match value.as_str() {
        Some(text) if !text.trim().is_empty() => Ok(Some(text)),
        _ => Err(invalid(format!(
            "component {component} needs the text of an iRule in {CODE}"
        ))),
    }
}

/// The code that an artefact gives an object of this kind.
pub(super) fn code_of<'a>(
    component: &str,
    kind: &KindSchema,
    content: &'a Content,
) -> Result<&'a str, Problem> {
    if content.format != IRULE || !is_rule(kind) {
        return Err(invalid(format!(
            "component {component} requires a content codec for {} in the format {}",
            kind.kind.path(),
            content.format
        )));
    }
    content.text.as_deref().ok_or_else(|| {
        invalid(format!(
            "component {component} needs the content of {}",
            content.artifact
        ))
    })
}

fn visit<'a>(value: &'a Json, found: &mut BTreeSet<&'a str>) {
    if let Some(name) = expression(value, "deferred") {
        found.insert(name);
        return;
    }
    match value {
        Json::Object(fields) => fields.values().for_each(|value| visit(value, found)),
        Json::Array(items) => items.iter().for_each(|value| visit(value, found)),
        _ => {}
    }
}

fn replace(value: &mut Json, values: &BTreeMap<String, Json>) {
    if let Some(name) = expression(value, "deferred") {
        if let Some(supplied) = values.get(name) {
            *value = supplied.clone();
        }
        return;
    }
    match value {
        Json::Object(fields) => fields.values_mut().for_each(|value| replace(value, values)),
        Json::Array(items) => items.iter_mut().for_each(|value| replace(value, values)),
        _ => {}
    }
}

pub(super) fn deferred(document: &Document) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for component in document.components.values() {
        for value in component.spec.values() {
            visit(value, &mut found);
        }
    }
    found.into_iter().map(str::to_owned).collect()
}

pub(super) fn supply(
    document: &Document,
    values: &BTreeMap<String, Json>,
) -> Result<Document, Problem> {
    let known = deferred(document);
    for (name, value) in values {
        if !known.contains(name) {
            return Err(invalid(format!(
                "the workload has no deferred input {name}"
            )));
        }
        if !matches!(value, Json::String(_) | Json::Number(_) | Json::Bool(_)) {
            return Err(invalid(format!(
                "deferred input {name} needs text, a number or a boolean"
            )));
        }
    }
    let mut supplied = document.clone();
    for component in supplied.components.values_mut() {
        for value in component.spec.values_mut() {
            replace(value, values);
        }
    }
    Ok(supplied)
}

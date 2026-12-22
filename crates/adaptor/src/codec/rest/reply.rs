// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads REST replies into native records, by the fields of the schema.

use bigip_object::{Field, Form, Input, Kind, KindSchema, Schema, unescape};
use serde_json::{Map, Value};

/// These keys describe the reply, and not the object.
const ENVELOPE: [&str; 7] = [
    "kind",
    "selfLink",
    "generation",
    "name",
    "partition",
    "subPath",
    "fullPath",
];

/// REST returns `monitor none` of a node as this name. There is no monitor with
/// this name.
const NO_MONITOR: &str = "/Common/none";

/// REST returns this address for a node or member that has a host name.
const NO_ADDRESS: &str = "any6";

/// A reply that does not describe an object.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ReplyError {
    /// The reply for this kind is not a JSON object.
    #[error("{0} is not a JSON object")]
    NotAnObject(Kind),
    /// The reply for this kind has no `fullPath` and no `name`.
    #[error("{0} has no name")]
    NoName(Kind),
}

/// Reads one object of a kind.
///
/// Request the reply with `expandSubcollections=true`, because the members of a
/// pool are in a subcollection. Without it, the pool has no members.
///
/// # Errors
/// Returns the fault if the value is not an object with a name.
pub fn read_object(kind: &Kind, item: &Value, schema: &Schema) -> Result<Input, ReplyError> {
    let fields = item
        .as_object()
        .ok_or_else(|| ReplyError::NotAnObject(kind.clone()))?;
    let name = ["fullPath", "name"].iter().find_map(|key| fields.get(*key));
    let name = name
        .and_then(Value::as_str)
        .ok_or_else(|| ReplyError::NoName(kind.clone()))?;
    let mut input = if kind.path() == bigip_planner::baseline::PROVISION && !name.starts_with('/') {
        Input::new(kind.clone(), &format!("/{name}"))
    } else {
        Input::new(kind.clone(), name)
    };
    if let Some(owner) = fields.get("appService").and_then(Value::as_str) {
        input
            .words
            .insert(bigip_planner::iapps::OWNER.into(), owner.into());
    }
    let empty = KindSchema::new(kind.as_str());
    let known = schema.get(kind).unwrap_or(&empty);
    let mut used = vec![];
    if let Some(key) = &known.code {
        used.push(key.to_string());
        let code = fields
            .get(&**key)
            .and_then(Value::as_str)
            .unwrap_or_default();
        // Only iRules have an analyser. The view searches other code.
        let module = kind.as_str().split(' ').next().unwrap_or("ltm");
        input.code_names = matches!(module, "ltm" | "gtm")
            .then(|| bigip_conf_tree::objects::code_names(module, code));
        input.code = Some(code.into());
    }
    for field in &known.fields {
        used.extend([field.rest.to_string(), format!("{}Reference", field.rest)]);
        if let Some((_, opposite)) = &field.opposite {
            used.push(opposite.to_string());
        }
        read_field(&mut input, field, fields, schema)?;
    }
    // A field that the catalogue does not describe keeps its text under its
    // native name, and the view searches it for names.
    for (key, value) in fields {
        if !ENVELOPE.contains(&key.as_str()) && !used.contains(key) {
            let mut texts = vec![];
            keep_text(value, &mut texts);
            if !texts.is_empty() {
                input.lists.insert(key.as_str().into(), texts);
            }
        }
    }
    Ok(input)
}

fn read_field(
    input: &mut Input,
    field: &Field,
    fields: &Map<String, Value>,
    schema: &Schema,
) -> Result<(), ReplyError> {
    let name = &*field.name;
    let value = fields.get(&*field.rest);
    let is_true = |key: &str| fields.get(key).and_then(Value::as_bool) == Some(true);
    match &field.form {
        Form::Parts(kind) => {
            let parts = fields.get(&format!("{}Reference", field.rest));
            if parts.is_some() {
                *input.collections.entry(name.into()).or_default() += 1;
            }
            let parts = parts.and_then(|parts| parts.get("items"));
            for part in parts.and_then(Value::as_array).into_iter().flatten() {
                input.parts.push(read_object(kind, part, schema)?);
            }
        }
        Form::Links(_) => {
            let names = value.and_then(Value::as_array).into_iter().flatten();
            let names = names.filter_map(link_name).map(Into::into);
            input.lists.insert(name.into(), names.collect());
        }
        Form::Flag if field.opposite.as_ref().is_some_and(|(_, o)| is_true(o)) => {
            input.words.insert(name.into(), "false".into());
        }
        _ => {
            let text = match value {
                // REST gives a number or a flag as a JSON number or flag. A
                // string that reads as one does not fit, so it keeps its JSON
                // form and stays opaque.
                Some(value @ Value::String(text))
                    if matches!(field.form, Form::Integer | Form::Flag)
                        && !matches!(field.form.read(text), bigip_object::Value::Text(_)) =>
                {
                    value.to_string()
                }
                Some(Value::String(text)) => unescape(text),
                Some(value @ (Value::Bool(_) | Value::Number(_))) => value.to_string(),
                _ => return Ok(()),
            };
            let text = match &field.form {
                Form::Address if text == NO_ADDRESS => return Ok(()),
                Form::Monitors(_) if text.trim() == NO_MONITOR => "none".into(),
                _ => text,
            };
            input.words.insert(name.into(), text.into());
        }
    }
    Ok(())
}

/// The full name in one item of a list of links. REST gives a name, or an
/// object with the name and the partition, as for the rules of a cipher group.
pub(super) fn link_name(item: &Value) -> Option<String> {
    if let Some(name) = item.as_str() {
        return Some(name.to_owned());
    }
    if let Some(path) = item.get("fullPath").and_then(Value::as_str) {
        return Some(path.to_owned());
    }
    let name = item.get("name").and_then(Value::as_str)?;
    match item.get("partition").and_then(Value::as_str) {
        Some(partition) if !name.starts_with('/') => Some(format!("/{partition}/{name}")),
        _ => Some(name.to_owned()),
    }
}

/// Skips the addresses of other replies, because they are not configuration.
fn keep_text(value: &Value, texts: &mut Vec<Box<str>>) {
    match value {
        Value::String(text) => texts.push(text.as_str().into()),
        Value::Number(number) => texts.push(number.to_string().into()),
        Value::Bool(flag) => texts.push(flag.to_string().into()),
        Value::Array(items) => items.iter().for_each(|item| keep_text(item, texts)),
        Value::Object(fields) => {
            for (key, value) in fields {
                if !matches!(key.as_str(), "kind" | "link" | "selfLink") {
                    keep_text(value, texts);
                }
            }
        }
        Value::Null => {}
    }
}

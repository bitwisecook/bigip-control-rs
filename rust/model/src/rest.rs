// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads REST replies into the records that a view is built from.

use bigip_object::{Field, Form, Input, Kind, KindSchema, Schema, unescape};
use serde_json::{Map, Value};

/// Keys that describe the reply, and not the object.
const ENVELOPE: [&str; 7] = [
    "kind",
    "selfLink",
    "generation",
    "name",
    "partition",
    "subPath",
    "fullPath",
];

/// Read one object of a kind. The reply must have been requested with
/// `expandSubcollections=true`, because a pool's members are in one.
///
/// # Errors
/// Says what is wrong if the value is not an object with a name.
pub fn read_object(kind: &Kind, item: &Value, schema: &Schema) -> Result<Input, String> {
    let fields = item
        .as_object()
        .ok_or_else(|| format!("{kind} is not a JSON object"))?;
    let name = ["fullPath", "name"].iter().find_map(|key| fields.get(*key));
    let name = name
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{kind} has no name"))?;
    let mut input = Input::new(kind.clone(), name);
    let empty = KindSchema::new(kind.as_str());
    let known = schema.get(kind).unwrap_or(&empty);
    let mut used = vec![];
    if let Some(key) = &known.code {
        used.push(key.to_string());
        let code = fields.get(&**key).and_then(Value::as_str);
        input.code = Some(code.unwrap_or_default().into());
    }
    for field in &known.fields {
        used.extend([field.rest.to_string(), format!("{}Reference", field.rest)]);
        if let Some((_, opposite)) = &field.opposite {
            used.push(opposite.to_string());
        }
        read_field(&mut input, field, fields, schema)?;
    }
    for (key, value) in fields {
        if !ENVELOPE.contains(&key.as_str()) && !used.contains(key) {
            keep_text(value, &mut input.unread);
        }
    }
    Ok(input)
}

fn read_field(
    input: &mut Input,
    field: &Field,
    fields: &Map<String, Value>,
    schema: &Schema,
) -> Result<(), String> {
    let name = &*field.name;
    let value = fields.get(&*field.rest);
    let is_true = |key: &str| fields.get(key).and_then(Value::as_bool) == Some(true);
    match &field.form {
        Form::Parts(kind) => {
            let parts = fields.get(&format!("{}Reference", field.rest));
            let parts = parts.and_then(|parts| parts.get("items"));
            for part in parts.and_then(Value::as_array).into_iter().flatten() {
                input.parts.push(read_object(kind, part, schema)?);
            }
        }
        Form::Links(_) => {
            let names = value.and_then(Value::as_array).into_iter().flatten();
            let names = names.filter_map(Value::as_str).map(Into::into);
            input.lists.insert(name.into(), names.collect());
        }
        Form::Flag if field.opposite.as_ref().is_some_and(|(_, o)| is_true(o)) => {
            input.words.insert(name.into(), "false".into());
        }
        _ => {
            let text = match value {
                Some(Value::String(text)) => unescape(text),
                Some(value @ (Value::Bool(_) | Value::Number(_))) => value.to_string(),
                _ => return Ok(()),
            };
            input.words.insert(name.into(), text.into());
        }
    }
    Ok(())
}

/// Every string in a value, except the addresses of other replies.
fn keep_text(value: &Value, texts: &mut Vec<Box<str>>) {
    match value {
        Value::String(text) => texts.push(text.as_str().into()),
        Value::Array(items) => items.iter().for_each(|item| keep_text(item, texts)),
        Value::Object(fields) => {
            for (key, value) in fields {
                if !matches!(key.as_str(), "kind" | "link" | "selfLink") {
                    keep_text(value, texts);
                }
            }
        }
        _ => {}
    }
}

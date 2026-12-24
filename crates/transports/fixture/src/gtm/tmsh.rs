// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! DNS servers and pools in tmsh: a change of the fields or of the entries, and the
//! listing. Each line is the write that REST has for it.

use std::fmt::Write as _;
use std::iter::Peekable;

use bigip_conf_tree::objects::quote;
use serde_json::{Map, Value, json};

use super::{Objects, apply};
use crate::traffic::{rest_name, tmsh_name};

const LISTS: [&str; 2] = ["members", "virtual-servers"];
const BARE: [&str; 2] = ["disabled", "enabled"];

/// The kind, the name and the other words after a verb.
fn target<'w>(words: &'w [&'w str]) -> Option<(&'static str, &'w str, &'w [&'w str])> {
    match words {
        ["gtm", "server", name, rest @ ..] => Some(("gtm/server", name, rest)),
        ["gtm", "pool", "a", name, rest @ ..] => Some(("gtm/pool/a", name, rest)),
        _ => None,
    }
}

/// One `modify` of a transaction, or `None` for another line.
pub(crate) fn line(
    objects: &mut Objects,
    generation: u64,
    words: &[&str],
) -> Option<Result<(), String>> {
    let ["modify", rest @ ..] = words else {
        return None;
    };
    let (kind, name, rest) = target(rest)?;
    let route = format!("/mgmt/tm/{kind}/{}", name.replace('/', "~"));
    let requests: Vec<(&str, String, Value)> = match rest {
        [list, verb, "{", rest @ ..] if LISTS.contains(list) => {
            let route = format!("{route}/{list}");
            let all = entries(&mut rest.iter().copied().peekable());
            all.into_iter()
                .map(|entry| {
                    let name = entry["name"].as_str().unwrap_or_default();
                    let own = format!("{route}/{}", name.replace('/', "~"));
                    match *verb {
                        "add" => ("POST", route.clone(), entry),
                        "modify" => ("PATCH", own, entry),
                        _ => ("DELETE", own, json!({})),
                    }
                })
                .collect()
        }
        rest => {
            let rest = rest.strip_prefix(&["{"]).unwrap_or(rest);
            let body = settings(&mut rest.iter().copied().peekable());
            vec![("PATCH", route, Value::Object(body))]
        }
    };
    for (method, route, body) in requests {
        match apply(objects, method, &route, &body, generation) {
            Some(Ok(_)) => {}
            Some(Err((_, refusal))) => return Some(Err(refusal)),
            None => return Some(Err(format!("Syntax Error: no {method} {route}"))),
        }
    }
    Some(Ok(()))
}

fn entries<'w>(words: &mut Peekable<impl Iterator<Item = &'w str>>) -> Vec<Value> {
    let mut all = Vec::new();
    while let Some(name) = words.next().filter(|word| *word != "}") {
        let mut entry = Map::new();
        if words.next_if_eq(&"{").is_some() {
            entry = settings(words);
        }
        entry.insert("name".into(), json!(name));
        all.push(Value::Object(entry));
    }
    all
}

fn settings<'w>(words: &mut Peekable<impl Iterator<Item = &'w str>>) -> Map<String, Value> {
    let mut all = Map::new();
    while let Some(name) = words.next().filter(|word| *word != "}") {
        let value = if BARE.contains(&name) {
            json!(true)
        } else {
            let value = words.next().unwrap_or_default();
            value
                .parse::<i64>()
                .map_or_else(|_| json!(value), |number| json!(number))
        };
        all.insert(rest_name(name), value);
    }
    all
}

/// The answer to `list` for one object, or `None` for another command.
pub(crate) fn list(objects: &Objects, command: &str) -> Option<Result<String, String>> {
    let (_, command) = command.split_once("list ")?;
    let words: Vec<&str> = command.split_whitespace().collect();
    let (kind, name, _) = target(&words)?;
    let Some(object) = objects.get(kind).and_then(|all| all.get(name)) else {
        return Some(Err(format!("01020036:3: {name} was not found")));
    };
    let mut text = format!("{} {name} {{\n", kind.replace('/', " "));
    write(&mut text, object, "    ");
    text.push_str("}\n");
    Some(Ok(text))
}

fn write(text: &mut String, object: &Value, indent: &str) {
    for (field, value) in object.as_object().into_iter().flatten() {
        if matches!(
            field.as_str(),
            "kind" | "name" | "partition" | "fullPath" | "generation" | "selfLink"
        ) {
            continue;
        }
        let word = tmsh_name(field.strip_suffix("Reference").unwrap_or(field));
        let _ = match value {
            Value::Object(list) => {
                let items = list.get("items").and_then(Value::as_array);
                let _ = writeln!(text, "{indent}{word} {{");
                for item in items.into_iter().flatten() {
                    let name = item["name"].as_str().unwrap_or_default();
                    let _ = writeln!(text, "{indent}    {name} {{");
                    write(text, item, &format!("{indent}        "));
                    let _ = writeln!(text, "{indent}    }}");
                }
                writeln!(text, "{indent}}}")
            }
            Value::Bool(true) => writeln!(text, "{indent}{word}"),
            Value::Bool(false) | Value::Null | Value::Array(_) => Ok(()),
            Value::String(value) => writeln!(text, "{indent}{word} {}", quote(value)),
            Value::Number(value) => writeln!(text, "{indent}{word} {value}"),
        };
    }
}

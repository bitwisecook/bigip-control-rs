// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The DNS module: wide IPs and pools of type A, in the REST form that
//! 21.1.0.4 gives. A wide IP holds its pools inline, each with its order.
//! iRules use the same store, because each one is a plain object with its code.

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// The kinds that the fixture keeps, by their REST path.
pub const KINDS: [&str; 5] = [
    "gtm/wideip/a",
    "gtm/pool/a",
    "gtm/server",
    "gtm/rule",
    "ltm/rule",
];

/// The objects of each kind, by full path, in the REST form.
pub type Objects = BTreeMap<String, BTreeMap<String, Value>>;

/// The REST form of a new object of `kind` at `full_path`.
#[must_use]
pub fn object(kind: &str, full_path: &str, generation: u64, fields: &Value) -> Value {
    let rest = full_path.trim_start_matches('/');
    let (partition, name) = rest.split_once('/').unwrap_or(("Common", rest));
    let mut object = json!({
        "kind": format!("tm:{}:{}state", kind.replace('/', ":"), kind.rsplit('/').next().unwrap_or(kind)),
        "name": name,
        "partition": partition,
        "fullPath": full_path,
        "generation": generation,
        "enabled": true,
    });
    if let (Some(object), Some(fields)) = (object.as_object_mut(), fields.as_object()) {
        for (field, value) in fields {
            if !matches!(field.as_str(), "name" | "partition" | "fullPath") {
                object.insert(field.clone(), value.clone());
            }
        }
    }
    object
}

/// The kind and the full path of a REST route under `/mgmt/tm/`, or the
/// kind alone for a collection.
#[must_use]
pub fn route(route: &str) -> Option<(&'static str, Option<String>)> {
    let rest = route.strip_prefix("/mgmt/tm/")?;
    KINDS.iter().find_map(|kind| {
        let tail = rest.strip_prefix(kind)?;
        match tail.strip_prefix('/') {
            Some(name) if !name.is_empty() => Some((*kind, Some(super::path_name(name)))),
            _ if tail.is_empty() => Some((*kind, None)),
            _ => None,
        }
    })
}

/// A write to a GTM object.
///
/// # Errors
/// The status and the text of a refusal.
pub fn apply(
    objects: &mut Objects,
    method: &str,
    route: &str,
    body: &Value,
    generation: u64,
) -> Option<Result<Value, (u16, String)>> {
    let (kind, name) = self::route(route)?;
    let of_kind = objects.entry(kind.into()).or_default();
    Some(match (method, name) {
        ("POST", None) => {
            let full_path = body["fullPath"].as_str().map_or_else(
                || {
                    format!(
                        "/{}/{}",
                        body["partition"].as_str().unwrap_or("Common"),
                        body["name"].as_str().unwrap_or_default()
                    )
                },
                str::to_owned,
            );
            if of_kind.contains_key(&full_path) {
                return Some(Err((409, format!("{full_path} already exists"))));
            }
            let created = object(kind, &full_path, generation, body);
            of_kind.insert(full_path, created.clone());
            Ok(created)
        }
        ("PATCH" | "PUT", Some(name)) => match of_kind.get_mut(&name) {
            Some(current) => {
                if let (Some(current), Some(fields)) = (current.as_object_mut(), body.as_object()) {
                    for (field, value) in fields {
                        current.insert(field.clone(), value.clone());
                    }
                    // The device shows one of the pair, with the value true.
                    for (field, other) in [("enabled", "disabled"), ("disabled", "enabled")] {
                        if fields.get(field) == Some(&json!(true)) {
                            current.remove(other);
                        }
                    }
                    for field in ["enabled", "disabled"] {
                        if current.get(field) == Some(&json!(false)) {
                            current.remove(field);
                        }
                    }
                    current.insert("generation".into(), json!(generation));
                }
                Ok(current.clone())
            }
            None => Err((404, format!("{name} was not found"))),
        },
        ("DELETE", Some(name)) => match of_kind.remove(&name) {
            Some(_) => Ok(json!({})),
            None => Err((404, format!("{name} was not found"))),
        },
        _ => Err((405, format!("{method} is not allowed on {route}"))),
    })
}

/// A read of a GTM object or collection.
#[must_use]
pub fn get(objects: &Objects, route: &str) -> Option<Result<Value, (u16, String)>> {
    let (kind, name) = self::route(route)?;
    let of_kind = objects.get(kind);
    Some(match name {
        None => Ok(json!({
            "kind": format!("tm:{}:{}collectionstate", kind.replace('/', ":"), kind.rsplit('/').next().unwrap_or(kind)),
            "items": of_kind.map_or_else(Vec::new, |o| o.values().cloned().collect::<Vec<_>>()),
        })),
        Some(name) => of_kind
            .and_then(|o| o.get(&name))
            .cloned()
            .ok_or_else(|| (404, format!("{name} was not found"))),
    })
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Protected inputs of a declaration. A declaration holds a versioned token,
//! and the driver puts the value in the sent copy. The device never reports
//! which version it has, so a readback cannot confirm one.

use bigip_call::{Class, Problem, secret};
use serde_json::Value as Json;
use sha2::Digest as _;

use super::ObservedApplication;
use crate::port::{Step, Unit};

/// Whether the request of a unit holds a protected input.
pub(crate) fn is_protected(unit: &Unit) -> bool {
    unit.route == super::ROUTE
        && unit
            .steps
            .iter()
            .any(|step| matches!(step, Step::Rest { body, .. } if !pointers(body).is_empty()))
}

/// The JSON pointer of each token in a checked declaration.
pub(super) fn pointers(document: &Json) -> Vec<String> {
    secret::tokens(document)
        .unwrap_or_default()
        .into_iter()
        .map(|(pointer, _)| pointer)
        .collect()
}

/// Accepts a document whose protected inputs are all versioned tokens.
///
/// # Errors
/// `unsupported` for a value or an incorrect token, and `invalid` for a token
/// without a version. The problem never has the value.
pub fn check(document: &Json) -> Result<(), Problem> {
    let tokens = secret::tokens(document).map_err(|_| {
        Problem::new(
            Class::Unsupported,
            "bigip.units.secret",
            "a protected input of a Declarative API application needs a secret token",
        )
    })?;
    match tokens.iter().find(|(_, token)| token.version().is_none()) {
        Some((pointer, _)) => Err(Problem::new(
            Class::Invalid,
            "bigip.secret.version",
            format!("the protected input {pointer} needs a token with a version"),
        )),
        None => Ok(()),
    }
}

/// Takes each value that the device encrypted out of a reply, and gives its
/// pointer with a short digest of the encrypted text. Clear text stays, so
/// [`check()`] refuses it.
pub(super) fn seal(reply: &mut Json) -> Vec<String> {
    fn walk(value: &mut Json, path: &str, sealed: &mut Vec<String>) {
        match value {
            Json::Object(fields) => {
                fields.retain(|name, value| {
                    let path = format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"));
                    if secret::is_secret_field(name)
                        && let Some(text) = value.as_str().filter(|text| text.starts_with("$M$"))
                    {
                        let digest = hex::encode(sha2::Sha256::digest(text.as_bytes()));
                        sealed.push(format!("{path} {} {}", crate::ENCRYPTED, &digest[..12]));
                        return false;
                    }
                    walk(value, &path, sealed);
                    true
                });
            }
            Json::Array(items) => {
                for (index, item) in items.iter_mut().enumerate() {
                    walk(item, &format!("{path}/{index}"), sealed);
                }
            }
            _ => {}
        }
    }
    let mut sealed = Vec::new();
    walk(reply, "", &mut sealed);
    sealed
}

/// The secret fields of an application with protected inputs that the device
/// shows as clear text.
pub(super) fn clear(protected: &[String], observed: &ObservedApplication) -> Vec<String> {
    fn walk(value: &Json, path: &str, found: &mut Vec<String>) {
        match value {
            Json::Object(fields) => {
                for (name, value) in fields {
                    let path = format!("{path}.{name}");
                    match value {
                        Json::String(text) if secret::is_secret_field(name) => {
                            if !matches!(text.as_str(), "" | "none") && !text.starts_with("$M$") {
                                found.push(path);
                            }
                        }
                        _ => walk(value, &path, found),
                    }
                }
            }
            Json::Array(items) => {
                for item in items {
                    walk(item, path, found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    if !protected.is_empty() {
        for resource in &observed.resources {
            for (name, value) in &resource.properties {
                walk(
                    &serde_json::json!({ name: value }),
                    &resource.path,
                    &mut found,
                );
            }
        }
    }
    found
}

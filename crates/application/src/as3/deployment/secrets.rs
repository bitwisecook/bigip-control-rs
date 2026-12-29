// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The secrets of a declaration. A document has a token in the place of each
//! one, and the driver puts the value in the copy that it sends.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bigip_call::secret::{self, SecretToken};
use serde_json::{Map, Value, json};

use super::DeploymentError;
use crate::document::Schema;

/// What AS3 calls a secret without encryption.
const PLAIN: &str = "eyJhbGciOiJkaXIiLCJlbmMiOiJub25lIn0";
const TOKEN: [&str; 3] = ["secret", "source", "version"];
/// What can stand beside a token. `ignoreChanges` stops AS3 from writing the
/// secret again in each deployment.
const OPTIONS: [&str; 2] = ["allowReuse", "ignoreChanges"];
/// The names under which a block has a value and not a reference to one.
const VALUES: [&str; 3] = ["base64", "ciphertext", "text"];

/// The form of a secret in the request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Form {
    /// A block with the value in `ciphertext`.
    Ciphertext,
    /// The text itself, for the private key of a certificate.
    Text,
    /// A block with the value in `base64`, for a PKCS 12 file.
    Base64,
}

/// One secret of a document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Protected {
    /// The JSON pointer from the declaration.
    pub path: String,
    pub token: SecretToken,
    pub form: Form,
}

/// The tokens of a declaration.
///
/// # Errors
/// A place has a value, or a token that is not correct or has no version.
pub(super) fn check(adc: &Value) -> Result<Vec<Protected>, DeploymentError> {
    let mut found = Vec::new();
    let mut rest = adc.clone();
    // A reference by URL can have a secret of its own, so the inner one is first.
    let mut urls = Vec::new();
    for path in Schema::as3().secrets(adc).into_iter().rev() {
        let Some(place) = rest.pointer_mut(&path) else {
            continue;
        };
        match place {
            Value::Null => {}
            Value::Object(block) if block.contains_key("secret") => {
                let token = token(block, &path)?;
                *place = Value::Null;
                let form = form(adc, &path);
                found.push(Protected { path, token, form });
            }
            // A reference, such as `bigip`, `url` or `reuseFrom`.
            Value::Object(block) if !VALUES.iter().any(|name| block.contains_key(*name)) => {
                urls.extend(block.remove("url").map(|url| (format!("{path}/url"), url)));
                *place = Value::Null;
            }
            _ => return Err(DeploymentError::Value(path)),
        }
    }
    urls.push((String::new(), rest));
    for (at, value) in &urls {
        unknown(value, at)?;
        let within = |path: String| format!("{at}{path}");
        match secret::find(value) {
            Ok(secret::Secrets { tokens, value }) => {
                if let Some((path, _)) = tokens.into_iter().next() {
                    return Err(DeploymentError::Token(within(path)));
                }
                if let Some(path) = value {
                    return Err(DeploymentError::Value(within(path)));
                }
            }
            Err(
                secret::TokenError::Value(path)
                | secret::TokenError::Token(path)
                | secret::TokenError::Field(path),
            ) => return Err(DeploymentError::Token(within(path))),
            Err(_) => return Err(DeploymentError::Token(at.clone())),
        }
    }
    found.reverse();
    Ok(found)
}

fn token(block: &Map<String, Value>, path: &str) -> Result<SecretToken, DeploymentError> {
    let incorrect = || DeploymentError::Token(path.to_owned());
    let (own, more): (Map<_, _>, Map<_, _>) = block
        .clone()
        .into_iter()
        .partition(|(name, _)| TOKEN.contains(&name.as_str()));
    if more.keys().any(|name| !OPTIONS.contains(&name.as_str())) {
        return Err(incorrect());
    }
    // The error of `serde` can have the value, so it is not used.
    let token: SecretToken = serde_json::from_value(own.into()).map_err(|_| incorrect())?;
    if token.version().is_none() {
        return Err(DeploymentError::Version(path.to_owned()));
    }
    Ok(token)
}

fn form(adc: &Value, path: &str) -> Form {
    let (owner, name) = path.rsplit_once('/').unwrap_or_default();
    let class = adc.pointer(owner).map(|owner| &owner["class"]);
    match name {
        "privateKey" if class.is_some_and(|class| class == "Certificate") => Form::Text,
        "pkcs12" => Form::Base64,
        _ => Form::Ciphertext,
    }
}

/// Finds a value in a place that the types do not mark, such as a constant.
fn unknown(value: &Value, path: &str) -> Result<(), DeploymentError> {
    let entries: Vec<(String, &Value)> = match value {
        Value::Object(block) if block.get("ciphertext").is_some_and(Value::is_string) => {
            return Err(DeploymentError::Value(path.to_owned()));
        }
        Value::Object(block) => block.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(items) => {
            let items = items.iter().enumerate();
            items.map(|(at, v)| (at.to_string(), v)).collect()
        }
        _ => return Ok(()),
    };
    entries.into_iter().try_for_each(|(name, value)| {
        let name = crate::document::typed::escaped(&name);
        unknown(value, &format!("{path}/{name}"))
    })
}

/// Puts a secret in a request that has its token. False if the request does not
/// have the place, or if the value cannot have the form.
///
/// Do this only in the copy that the driver sends.
#[must_use]
pub fn fill(request: &mut Value, protected: &Protected, value: &[u8]) -> bool {
    let place = request.pointer_mut(&format!("/declaration{}", protected.path));
    let Some(place) = place else {
        return false;
    };
    let Some(block) = place.as_object_mut() else {
        return false;
    };
    match protected.form {
        Form::Text => match std::str::from_utf8(value) {
            Ok(text) => *place = text.into(),
            Err(_) => return false,
        },
        Form::Base64 => *place = json!({"base64": STANDARD.encode(value)}),
        Form::Ciphertext => {
            block.retain(|name, _| !TOKEN.contains(&name.as_str()));
            block.insert("ciphertext".into(), STANDARD.encode(value).into());
            block.insert("protected".into(), PLAIN.into());
        }
    }
    true
}

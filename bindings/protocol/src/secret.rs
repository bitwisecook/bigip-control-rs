// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Messages about secret references and resolver routing.

use std::collections::BTreeMap;

use bigip_control::{
    estate::{Manifest, Plan},
    secret::{SecretMap, SecretToken},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Failure, refused_input};

const NOT_A_TOKEN: &str =
    "this is not a secret token. A token has a name, or a source and a location";

pub(crate) fn map_message(input: Value) -> Result<Value, Failure> {
    let map = SecretMap::try_from(input).map_err(refused_input)?;
    Ok(serde_json::to_value(map)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookupInput {
    map: SecretMap,
    application: String,
    tokens: Vec<Value>,
}

/// One refusal does not stop the other lookups, so the caller gets all of them.
pub(crate) fn lookup_message(input: Value) -> Result<Value, Failure> {
    let input: LookupInput = serde_json::from_value(input)?;
    Ok(input
        .tokens
        .into_iter()
        .map(|token| lookup(&input.map, &input.application, token))
        .collect())
}

fn lookup(map: &SecretMap, application: &str, token: Value) -> Value {
    let refusal =
        |reason: &str, message: String| json!({"refusal": {"reason": reason, "message": message}});
    // The error from serde can repeat the input, and that can be a value.
    let Ok(token) = serde_json::from_value::<SecretToken>(token) else {
        return refusal("invalid_token", NOT_A_TOKEN.into());
    };
    match map.lookup(application, &token) {
        Ok(lookup) => json!({"lookup": lookup}),
        Err(error) => refusal(error.reason(), error.to_string()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EstateInput {
    manifest: Manifest,
}

/// Returns the tokens that the agent of each authority must supply.
///
/// # Errors
/// Returns an error if the manifest is not valid.
pub fn estate(manifest: Manifest) -> Result<BTreeMap<String, Vec<SecretToken>>, Failure> {
    let plan = Plan::build(manifest).map_err(refused_input)?;
    Ok(plan
        .secrets()
        .into_iter()
        .map(|(authority, tokens)| (authority.to_owned(), tokens.into_iter().collect()))
        .collect())
}

pub(crate) fn estate_message(input: Value) -> Result<Value, Failure> {
    let EstateInput { manifest } = serde_json::from_value(input)?;
    Ok(serde_json::to_value(estate(manifest)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Code, invoke_value};

    const MAP: &str = r#"
        [sources.vault-prod]
        kind = "vault"
        allow = [{ application = "shop", locations = ["kv/shop/*"] }]
        [secrets.checkout-probe]
        source = "vault-prod"
        secret = "kv/shop/probe#password"
    "#;

    #[test]
    fn a_lookup_gives_one_answer_for_each_token() {
        let map = invoke_value("secret_map", json!(MAP)).unwrap();
        let answers = invoke_value(
            "secret_lookup",
            json!({"map": map, "application": "shop", "tokens": [
                {"secret": "checkout-probe"},
                {"secret": "kv/bank/api", "source": "vault-prod"},
                "hunter2",
                {"secret": "hunter2 x"},
                {"hunter2": "hunter2"},
            ]}),
        )
        .unwrap();
        assert_eq!(answers[0]["lookup"]["location"], "kv/shop/probe#password");
        assert_eq!(answers[0]["lookup"]["version"], Value::Null);
        assert_eq!(answers[1]["refusal"]["reason"], "not_allowed");
        for index in 2..5 {
            assert_eq!(answers[index]["refusal"]["reason"], "invalid_token");
        }
        assert!(!answers.to_string().contains("hunter2"));
    }

    #[test]
    fn a_map_that_is_not_correct_does_not_repeat_its_text() {
        for input in [
            json!("token = hunter2"),
            json!(["hunter2"]),
            json!({"a": "hunter2"}),
        ] {
            let failure = invoke_value("secret_map", input).unwrap_err();
            assert_eq!(failure.code, Code::InvalidRequest);
            assert!(!failure.message.contains("hunter2"), "{failure}");
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![cfg_attr(
    not(target_family = "wasm"),
    expect(
        deprecated,
        reason = "the deprecated typed writes stay for one minor version, for their callers"
    )
)]
//! Messages about secrets.
//!
//! Each language has its own resolvers, so it gets a value in its own process.
//! Only the input of `secret_write` contains the value. No result and no error
//! contains one.

use std::collections::BTreeMap;
#[cfg(not(target_family = "wasm"))]
use std::sync::Mutex;

#[cfg(not(target_family = "wasm"))]
use bigip_control::{
    Report,
    appliance::Appliance,
    managed::ReadConnection,
    secret::{
        ResolverError, SecretField, SecretLookup, SecretResolver, SecretState, SecretValue,
        SecretWriteError,
    },
    transport::Transport,
};
use bigip_control::{
    estate::{Manifest, Plan},
    secret::{SecretMap, SecretToken},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[cfg(feature = "ssh")]
use bigip_control::managed::tmsh::Writer;

#[cfg(not(target_family = "wasm"))]
use crate::{Code, adaptor::source::Source};
use crate::{Failure, refused_input};

const NOT_A_TOKEN: &str =
    "this is not a secret token. A token has a name, or a source and a location";

#[cfg(not(target_family = "wasm"))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteInput {
    target: Value,
    token: Value,
    value: String,
}

/// Writes one secret over a connection of its own, because a read session
/// cannot write.
///
/// The driver gets a resolver that has only this value, so it makes the same
/// checks as in Rust.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn write_message(input: Value, source: impl Source) -> Result<Value, Failure> {
    // An error from serde can repeat a field, so these errors have no cause.
    let input: WriteInput = serde_json::from_value(input)
        .map_err(|_| Failure::invalid("the input of secret_write is not correct"))?;
    let token = serde_json::from_value(input.token).map_err(|_| Failure::invalid(NOT_A_TOKEN))?;
    let target = serde_json::from_value(input.target)?;
    let state = source.write(&target, &token, input.value.into())?;
    Ok(json!({"state": state}))
}

/// Writes the value of a token that the caller resolved.
///
/// # Errors
/// Returns a failure if the driver cannot write, or the device refuses the
/// value or does not encrypt it.
#[cfg(not(target_family = "wasm"))]
pub fn write(
    connection: ReadConnection,
    target: &SecretField,
    token: &SecretToken,
    value: SecretValue,
) -> Result<SecretState, Failure> {
    match connection {
        ReadConnection::Rest(connection) if !connection.tmsh => {
            write_over(connection.connect_for_writes()?, target, token, value)
        }
        ReadConnection::Rest(_) => Err(Failure::invalid(
            "tmsh over REST cannot write a secret, because the process list of the device would show it",
        )),
        ReadConnection::Archive(_) => Err(Failure::invalid("an archive cannot be changed")),
        #[cfg(feature = "ssh")]
        ReadConnection::Ssh(connection) => Writer::new(connection)
            .with_secrets(once(value))
            .write_secret(target, token)
            .map_err(|error| write_failure(&error)),
        // Another package can enable SSH for the driver and not for this one.
        #[cfg(not(feature = "ssh"))]
        #[expect(
            unreachable_patterns,
            reason = "the driver has SSH only with its feature"
        )]
        _ => Err(Failure::invalid("this build cannot write over SSH")),
    }
}

/// Writes the value of a token over a transport of the caller.
///
/// # Errors
/// Returns a failure if the device refuses the value or does not encrypt it.
#[cfg(not(target_family = "wasm"))]
pub fn write_over<T: Transport>(
    device: Appliance<T>,
    target: &SecretField,
    token: &SecretToken,
    value: SecretValue,
) -> Result<SecretState, Failure> {
    device
        .with_secrets(once(value))
        .write_secret(target, token)
        .map_err(|error| write_failure(&error))
}

/// Returns a resolver that gives this value one time.
#[cfg(not(target_family = "wasm"))]
fn once(value: SecretValue) -> impl SecretResolver {
    let value = Mutex::new(Some(value));
    move |_: &SecretLookup| -> Result<Option<SecretValue>, ResolverError> {
        Ok(value.lock().ok().and_then(|mut value| value.take()))
    }
}

#[cfg(not(target_family = "wasm"))]
fn write_failure(error: &SecretWriteError) -> Failure {
    let message = Report::new(error).to_string();
    let reason = error.reason();
    let problem =
        bigip_control::secret::problem(reason, message.clone()).delivered(error.delivery().into());
    // errors.md "Errors of a secret": an uncertain write is in doubt.
    let core = if matches!(reason, "uncertain" | "unconfirmed") {
        bigip_control::Error::InDoubt(Box::new(bigip_control::InDoubt {
            run: bigip_control::RunRef(String::new()),
            attempt: String::new(),
            last_attempt: problem,
        }))
    } else {
        problem.into()
    };
    Failure::new(Code::for_class(error.class()), message)
        .with_error(&core)
        .with_detail(json!({
            "secret": {"reason": reason, "delivery": error.delivery().as_str()},
        }))
}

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
    fn a_write_that_is_refused_does_not_repeat_the_value() {
        let rest = json!({
            "kind": "rest", "host": "test.invalid", "username": "writer", "password": "hunter2",
        });
        let mut tmsh = rest.clone();
        tmsh["tmsh"] = json!(true);
        let input = |driver: &Value, field: &str, token: Value| {
            json!({
                "driver": driver, "token": token, "value": "hunter2",
                "target": {"component": "ltm monitor http", "object": "/Common/p", "field": field},
            })
        };
        let token = json!({"secret": "probe"});
        let archive = json!({"kind": "archive", "path": "absent.scf", "format": "scf"});
        for input in [
            input(&tmsh, "password", token.clone()),
            input(&archive, "password", token.clone()),
            input(&rest, "description", token.clone()),
            input(&rest, "password", json!({"hunter2": "hunter2"})),
            input(&json!({"hunter2": 1}), "password", token),
            json!({"hunter2": "hunter2"}),
        ] {
            let failure = invoke_value("secret_write", input).unwrap_err();
            assert_eq!(failure.code, Code::InvalidRequest, "{failure}");
            assert!(!failure.message.contains("hunter2"), "{failure}");
        }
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

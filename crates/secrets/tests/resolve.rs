// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use bigip_model::{
    Report,
    secret::{SecretLookup, SecretToken},
};
use bigip_orchestrator::estate::fixture::Rehearsal;
use bigip_secrets::{
    ArgumentError, ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver,
    EnvSecretResolver, KeyValueSecretResolver, SecretAgent, SecretError, SecretResolver,
    SecretValue, resolve,
};
use serde_json::{Value, json};

const VALUE: &str = "sentinel-hunter2";

const MAP: &str = r#"
    [sources.vault-prod]
    kind = "vault"
    address = "https://vault.shop.example:8200"
    allow = [{ application = "checkout", locations = ["kv/shop/*"] }]

    [sources.other]
    kind = "other"
    allow = [{ application = "checkout", locations = ["*"] }]

    [secrets.checkout-probe]
    source = "vault-prod"
    secret = "kv/shop/probe#password"
    version = "3"
"#;

fn at(source: &str, location: &str) -> SecretToken {
    SecretToken::at(source, location).unwrap()
}

#[test]
fn the_resolver_gets_the_location_and_the_settings() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let agent = SecretAgent::new(MAP.parse().unwrap()).with_resolver(
        "vault",
        move |lookup: &SecretLookup| {
            counter.fetch_add(1, Ordering::Relaxed);
            assert_eq!(lookup.source, "vault-prod");
            assert_eq!(
                lookup.settings["address"],
                "https://vault.shop.example:8200"
            );
            assert_eq!(lookup.application, "checkout");
            assert_eq!(lookup.version.as_deref(), Some("3"));
            Ok(Some(format!("{VALUE} {}", lookup.location).into()))
        },
    );
    let token = SecretToken::new("checkout-probe").unwrap();
    agent.check("checkout", &token).unwrap();
    let value = agent.get("checkout", &token).unwrap();
    assert_eq!(
        value.reveal_text().unwrap(),
        format!("{VALUE} kv/shop/probe#password")
    );
    assert!(!format!("{value:?} {agent:?}").contains(VALUE));
    assert_eq!(calls.load(Ordering::Relaxed), 2);

    let refused = agent.get("bank", &token).unwrap_err();
    assert_eq!(refused.reason(), "not_allowed");
    assert_eq!(
        calls.load(Ordering::Relaxed),
        2,
        "a refusal must not call the resolver"
    );
}

#[test]
fn an_error_has_no_value_and_no_text_of_the_resolver() {
    let agent =
        SecretAgent::new(MAP.parse().unwrap()).with_resolver("vault", |lookup: &SecretLookup| {
            match lookup.location.as_str() {
                "kv/shop/empty" => Ok(Some(String::new().into())),
                "kv/shop/encrypted" => Ok(Some(format!("$M$ab${VALUE}").into())),
                "kv/shop/bytes" => Ok(Some(vec![0xff].into())),
                "kv/shop/absent" => Ok(None),
                _ => Err(format!("cannot parse {VALUE}").into()),
            }
        });
    for (token, reason) in [
        (at("vault-prod", "kv/shop/empty"), "invalid_value"),
        (at("vault-prod", "kv/shop/encrypted"), "invalid_value"),
        (at("vault-prod", "kv/shop/bytes"), "invalid_value"),
        (at("vault-prod", "kv/shop/absent"), "not_found"),
        (at("vault-prod", "kv/shop/down"), "resolver_failed"),
        (at("other", "probe"), "no_resolver"),
    ] {
        let error = agent.check("checkout", &token).unwrap_err();
        assert_eq!(error.reason(), reason);
        assert!(!Report::new(&error).to_string().contains(VALUE));
        assert!(!format!("{error:?}").contains(VALUE), "{error:?}");
        if let SecretError::Failed { cause, .. } = error {
            assert!(
                cause.to_string().contains(VALUE),
                "the caller can read the cause"
            );
        }
    }
}

#[test]
fn a_value_takes_the_memory_of_its_text() {
    let text = String::from(VALUE);
    let start = text.as_ptr();
    let value = SecretValue::from(text);
    assert_eq!(value.reveal().as_ptr(), start);
    assert!(SecretValue::from(vec![0xff]).reveal_text().is_err());
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/secrets")
        .join(name)
}

fn expected() -> Value {
    serde_json::from_slice(&fs::read(fixture("expected.json")).unwrap()).unwrap()
}

/// Returns the value of a resolver without the checks of a driver.
fn found(resolver: &dyn SecretResolver, location: &str) -> Value {
    let token = SecretToken::at("any", location).unwrap();
    let value = resolver.resolve(&SecretLookup::from(&token)).unwrap();
    value.map_or(Value::Null, |value| value.reveal_text().unwrap().into())
}

fn assert_finds(resolver: &dyn SecretResolver, expected: &Value) {
    for (location, value) in expected.as_object().unwrap() {
        assert_eq!(found(resolver, location), *value, "{location}");
    }
}

#[test]
fn a_file_gives_each_name_its_value() {
    let expected = expected();
    let dotenv = DotEnvSecretResolver::new(fixture("example.env"));
    assert_finds(&dotenv, &expected["example.env"]);
    let prefixed = dotenv.with_prefix("KV_");
    assert_eq!(found(&prefixed, "shop-api-key"), "sentinel-path");
    let pairs = KeyValueSecretResolver::new(fixture("example.properties"));
    assert_finds(&pairs, &expected["example.properties"]);
}

#[test]
fn an_error_in_a_file_has_the_line_and_not_its_text() {
    for (name, place) in expected()["failures"].as_object().unwrap() {
        let resolver: Box<dyn SecretResolver> =
            if fixture(name).extension().is_some_and(|kind| kind == "env") {
                Box::new(DotEnvSecretResolver::new(fixture(name)))
            } else {
                Box::new(KeyValueSecretResolver::new(fixture(name)))
            };
        let token = SecretToken::new("good").unwrap();
        let error = resolver.resolve(&SecretLookup::from(&token)).unwrap_err();
        let text = error.to_string();
        assert!(text.starts_with(place.as_str().unwrap()), "{text}");
        assert!(!text.contains("sentinel"), "{text}");
    }
    let absent = KeyValueSecretResolver::new(fixture("absent"));
    let error = resolve(&absent, &SecretToken::new("good").unwrap()).unwrap_err();
    assert_eq!(error.reason(), "resolver_failed");
}

#[test]
fn arguments_give_the_last_value_for_a_name() {
    let expected = &expected()["arguments"];
    let list = |value: &Value| -> Vec<String> { serde_json::from_value(value.clone()).unwrap() };
    let resolver = ArgumentSecretResolver::new(list(&expected["given"])).unwrap();
    assert_finds(&resolver, &expected["expected"]);
    assert!(!format!("{resolver:?}").contains("sentinel"));
    for refused in expected["refused"].as_array().unwrap() {
        assert_eq!(
            ArgumentSecretResolver::new(list(refused)).unwrap_err(),
            ArgumentError
        );
    }
}

#[test]
fn the_environment_uses_capital_letters() {
    // Cargo sets this variable for each test.
    let name = SecretToken::new("cargo-pkg.name").unwrap();
    let value = resolve(&EnvSecretResolver::new(), &name).unwrap();
    assert_eq!(value.reveal(), b"bigip-secrets");
    let name = SecretToken::new("pkg-name").unwrap();
    assert!(resolve(&EnvSecretResolver::with_prefix("CARGO_"), &name).is_ok());
    let error = resolve(&EnvSecretResolver::new(), &name).unwrap_err();
    assert_eq!(error.reason(), "not_found");
    let versioned = name.with_version("2").unwrap();
    let error = resolve(&EnvSecretResolver::with_prefix("CARGO_"), &versioned).unwrap_err();
    assert_eq!(error.reason(), "resolver_failed");
}

#[test]
fn a_chain_stops_at_the_first_value_or_failure() {
    let pairs = || KeyValueSecretResolver::new(fixture("example.properties"));
    let last = |_: &SecretLookup| Ok(Some(SecretValue::from("last".to_owned())));
    let chain = ChainSecretResolver::new().then(pairs()).then(last);
    assert_eq!(found(&chain, "equals"), "sentinel=one=two");
    assert_eq!(found(&chain, "absent"), "last");
    let broken = KeyValueSecretResolver::new(fixture("no-name.properties"));
    let chain = ChainSecretResolver::new().then(broken).then(last);
    let error = resolve(&chain, &SecretToken::new("absent").unwrap()).unwrap_err();
    assert_eq!(error.reason(), "resolver_failed");
}

#[test]
fn a_driver_uses_an_agent_as_its_resolver() {
    let agent =
        SecretAgent::new(MAP.parse().unwrap()).with_resolver("vault", |lookup: &SecretLookup| {
            Ok(Some(
                format!("{} {:?}", lookup.location, lookup.version).into(),
            ))
        });
    let token = SecretToken::new("checkout-probe").unwrap();
    let value = resolve(&agent.for_application("checkout"), &token).unwrap();
    assert_eq!(value.reveal(), br#"kv/shop/probe#password Some("3")"#);
    let newer = at("vault-prod", "kv/shop/other").with_version("4").unwrap();
    let value = resolve(&agent.for_application("checkout"), &newer).unwrap();
    assert_eq!(value.reveal(), br#"kv/shop/other Some("4")"#);
    let error = resolve(&agent.for_application("bank"), &token).unwrap_err();
    assert_eq!(
        error.reason(),
        "not_allowed",
        "the reason of the agent stays"
    );
}

#[test]
fn a_chain_continues_only_if_the_source_has_no_secret() {
    let empty =
        SecretAgent::new(MAP.parse().unwrap()).with_resolver("vault", |_: &SecretLookup| Ok(None));
    let chain = |application| {
        ChainSecretResolver::new()
            .then(empty.for_application(application))
            .then(|_: &SecretLookup| Ok(Some(SecretValue::from("last".to_owned()))))
    };
    let token = SecretToken::new("checkout-probe").unwrap();
    let value = resolve(&chain("checkout"), &token).unwrap();
    assert_eq!(value.reveal(), b"last");
    let error = resolve(&chain("bank"), &token).unwrap_err();
    assert_eq!(error.reason(), "not_allowed");
    let error = empty.get("checkout", &token).unwrap_err();
    assert_eq!(error.reason(), "not_found");
}

fn rehearsal(token: &Value, agents: &Value) -> Rehearsal {
    let mut document: Value = serde_json::from_str(include_str!(
        "../../../fixtures/estate/checkout-rehearsal.json"
    ))
    .unwrap();
    let objects = document["manifest"]["objects"].as_array_mut().unwrap();
    let object = objects
        .iter_mut()
        .find(|object| object["id"]["kind"] == "ltm/virtual")
        .unwrap();
    object["desired"]["password"] = token.clone();
    document["agents"] = agents.clone();
    serde_json::from_value(document).unwrap()
}

#[test]
fn a_rehearsal_asks_the_map_of_each_agent() {
    let map = MAP.parse::<bigip_model::secret::SecretMap>().unwrap();
    let known = json!({"secret": "checkout-probe"});
    let unknown = json!({"secret": "other"});
    let agents = json!({"east": map});
    let blockers = |token: &Value, agents: &Value| -> Vec<String> {
        let blockers = rehearsal(token, agents).check().unwrap();
        blockers
            .iter()
            .map(|error| Report::new(error).to_string())
            .collect()
    };
    assert_eq!(blockers(&known, &agents), [""; 0]);
    assert_eq!(blockers(&unknown, &Value::Null), [""; 0]);
    let refused = blockers(&unknown, &agents);
    assert!(
        refused[0].ends_with("the secret map has no secret other"),
        "{refused:?}"
    );
    let missing = blockers(&known, &json!({}));
    assert!(
        missing[0].ends_with("east has no secret map for checkout-probe"),
        "{missing:?}"
    );

    let result = rehearsal(&unknown, &agents).run().unwrap();
    assert!(
        result.writes.is_empty(),
        "a refusal must come before the first write"
    );
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Report;
use bigip_call::secret::{SecretMap, SecretToken};
use bigip_orchestrator::estate::lifecycle::Observation;
use bigip_orchestrator::estate::{
    DeployError, Journal, Manifest, Mode, Plan, Router, VirtualTransaction, fixture::Rehearsal,
};
use serde_json::{Value, json};

use super::{
    Store,
    support::{Fixture, manifest},
};

const VALUE: &str = "sentinel-hunter2";

fn with_password(value: Value) -> Manifest {
    let mut manifest = manifest();
    let pool = &mut manifest.objects[2];
    assert_eq!(pool.id.authority, "west");
    pool.desired["password"] = value;
    manifest
}

fn probe() -> SecretToken {
    let token = SecretToken::at("vault-prod", "kv/shop/probe#password").unwrap();
    token.with_version("12").unwrap()
}

fn causes(errors: &[DeployError]) -> Vec<String> {
    errors
        .iter()
        .map(|error| Report::new(error).to_string())
        .collect()
}

#[test]
fn a_plan_refuses_the_value_of_a_secret_and_does_not_repeat_it() {
    let error = Plan::build(with_password(json!(VALUE))).unwrap_err();
    let text = format!("{error} {error:?}");
    assert!(text.contains("west-pool") && text.contains("/password"));
    assert!(!text.contains(VALUE), "{text}");
}

#[test]
fn a_plan_lists_the_secrets_that_each_agent_must_supply() {
    let mut manifest = with_password(json!(probe()));
    let east = SecretToken::new("east-probe").unwrap();
    manifest.objects[5].desired["password"] = json!(east);
    let plan = Plan::build(manifest).unwrap();
    assert_eq!(
        plan.secrets(),
        BTreeMap::from([
            ("east", BTreeSet::from([east])),
            ("west", BTreeSet::from([probe()])),
        ])
    );
}

#[test]
fn an_agent_without_the_secret_stops_the_plan_before_the_first_write() {
    let plan = Plan::build(with_password(json!(probe()))).unwrap();
    let mut backend = Fixture::default();
    let mut store = Store::default();
    let mut transaction = VirtualTransaction::new(&plan, &mut backend, &mut store);
    let causes = causes(&transaction.check().unwrap_err());
    assert_eq!(causes.len(), 1);
    assert!(causes[0].contains("kv/shop/probe#password in vault-prod version 12"));
    assert!(transaction.apply(&mut Journal::new(&plan)).is_err());
    assert_eq!(backend.writes.len(), 0);
}

#[test]
fn the_router_asks_only_the_agent_of_the_object() {
    let plan = Plan::build(with_password(json!(probe()))).unwrap();
    let mut journal = Journal::new(&plan);
    let mut agents = BTreeMap::from(["dns", "east", "west"].map(|id| (id, Fixture::default())));
    agents.get_mut("west").unwrap().secrets.insert(probe());
    let mut store = Store::default();
    {
        let mut router = Router::default();
        for (id, agent) in &mut agents {
            let authority = manifest().authorities[*id].clone();
            router.bind((*id).into(), authority, agent).unwrap();
        }
        VirtualTransaction::new(&plan, &mut router, &mut store)
            .apply(&mut journal)
            .unwrap();
    }
    assert_eq!(journal.mode(), Mode::Complete);
    let pool = manifest().objects.remove(2).id;
    let written = &agents["west"].values[&pool];
    assert!(
        matches!(written, Observation::Present { value, .. } if value["password"] == json!(probe()))
    );
}

#[test]
fn an_observation_with_a_value_does_not_go_into_the_journal() {
    let plan = Plan::build(with_password(json!(probe()))).unwrap();
    let pool = with_password(json!(null)).objects.remove(2).id;
    let mut backend = Fixture::default();
    backend.secrets.insert(probe());
    let present = Observation::Present {
        revision: "4".into(),
        owner: Some("checkout".into()),
        value: json!({"password": format!("$M$Ab${VALUE}")}),
        restorable: true,
    };
    backend.values.insert(pool, present);
    let mut store = Store::default();
    let mut journal = Journal::new(&plan);
    let mut transaction = VirtualTransaction::new(&plan, &mut backend, &mut store);
    let errors = transaction.check().unwrap_err();
    let failed = transaction.apply(&mut journal).unwrap_err();
    let text = format!("{:?} {errors:?} {failed:?} {journal:?}", causes(&errors));
    assert!(text.contains("the observation is refused: /password"));
    assert!(!text.contains(VALUE), "{text}");
    let saved = String::from_utf8(store.saved.unwrap()).unwrap();
    assert!(!saved.contains(VALUE), "{saved}");
    assert_eq!(backend.writes.len(), 0);
}

fn rehearsal(token: &Value, agents: &Value) -> Rehearsal {
    let mut document: Value = serde_json::from_str(include_str!(
        "../../../../fixtures/estate/checkout-rehearsal.json"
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
    let map = r#"
        [sources.vault-prod]
        kind = "vault"
        allow = [{ application = "checkout", locations = ["kv/shop/*"] }]

        [secrets.checkout-probe]
        source = "vault-prod"
        secret = "kv/shop/probe#password"
        version = "3"
    "#
    .parse::<SecretMap>()
    .unwrap();
    let known = json!({"secret": "checkout-probe"});
    let unknown = json!({"secret": "other"});
    let agents = json!({"east": map});
    let blockers = |token: &Value, agents: &Value| -> Vec<String> {
        rehearsal(token, agents)
            .check()
            .unwrap()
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

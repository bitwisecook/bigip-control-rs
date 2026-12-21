// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use bigip_object::ObjectId;
use bigip_orchestrator::estate::lifecycle::Observation;
use bigip_orchestrator::estate::{
    Action, Authority, AuthorityKind, Call, Change, Configures, Demand, Device, Error, Estate,
    Group, Manifest, Placement, PlacementError, Plan, Role, Rule, Snapshot, Space, SyncMode,
};
use serde_json::{Value, json};

use crate::support::{absent, manifest};

/// Two sites for one customer, and one pair for DNS.
fn provider(rule: Option<Rule>) -> (Snapshot, Placement) {
    let mut estate = Estate::new("provider");
    estate
        .add(Space::new("management"))
        .add(Space::new("acme").route_domain(1_u32))
        .add(Space::new("globex").route_domain(2_u32));
    for name in ["east", "west", "dns"] {
        let members = ["a", "b"].map(|member| format!("{name}-{member}"));
        for member in &members {
            estate.add(
                Device::new(member.as_str())
                    .space("management")
                    .labels([("job", name)]),
            );
        }
        let configures = if name == "dns" {
            Configures::Gtm
        } else {
            Configures::Ltm
        };
        estate.add(
            Group::new(name)
                .members(members)
                .sync(SyncMode::Automatic)
                .configures(configures),
        );
    }
    estate.add(
        Role::new("lb")
            .devices(["east", "west"])
            .folder("/acme")
            .space("acme"),
    );
    if let Some(rule) = rule {
        estate.add(rule);
    }
    let snapshot = estate.snapshot([]).unwrap();
    let placement = snapshot
        .place(&Demand::new("checkout", ["dns", "lb"]))
        .unwrap();
    (snapshot, placement)
}

/// The release of the other tests, in the folder of the customer.
fn customer() -> Manifest {
    let text = serde_json::to_string(&manifest()).unwrap();
    let mut manifest: Manifest = serde_json::from_str(&text).unwrap();
    let is_ltm = |id: &ObjectId| id.authority != "dns";
    let rename = |id: &mut ObjectId| {
        if is_ltm(id) {
            *id = ObjectId::new(
                id.authority.clone(),
                id.kind().as_str(),
                &id.name().replace("/Common/", "/acme/"),
            );
        }
    };
    for object in &mut manifest.objects {
        rename(&mut object.id);
        let mut requires: Vec<_> = std::mem::take(&mut object.requires).into_iter().collect();
        requires.iter_mut().for_each(rename);
        object.requires = requires.into_iter().collect();
        object.desired = if object.id.is("ltm/virtual") {
            json!({"destination": "/acme/10.1.0.10%1:443", "profiles": ["/Common/http"]})
        } else if object.id.is("ltm/pool") {
            json!({"members": ["10.1.0.20:8443"], "monitor": "min 1 of { /Common/http }"})
        } else {
            object.desired.clone()
        };
    }
    for site in &mut manifest.sites {
        rename(&mut site.listener);
        rename(&mut site.dns_member);
    }
    manifest.authorities = BTreeMap::new();
    manifest
}

fn with_pool(name: &str, desired: &Value) -> Manifest {
    let mut manifest = customer();
    for object in &mut manifest.objects {
        if object.id.name() == name {
            object.desired = desired.clone();
        }
    }
    manifest
}

fn messages(result: Result<Plan, PlacementError>) -> Vec<String> {
    match result {
        Err(PlacementError::Estate(Error::Rules(found))) => found
            .into_iter()
            .map(|violation| violation.message)
            .collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_plan_uses_the_devices_of_its_placement() {
    let (snapshot, placement) = provider(None);
    let mut manifest = customer();
    // A manifest cannot send the change to other devices.
    let other = Authority {
        kind: AuthorityKind::Ltm,
        writer: "other".to_owned(),
        members: BTreeSet::from(["other".to_owned()]),
    };
    manifest.authorities.insert("east".to_owned(), other);
    let plan = Plan::for_placement(manifest, &snapshot, &placement, &BTreeMap::new()).unwrap();
    let written = serde_json::to_value(&plan).unwrap();
    assert_eq!(
        written["manifest"]["authorities"]["east"]["writer"],
        "east-a"
    );
    assert_eq!(written["manifest"]["authorities"]["dns"]["kind"], "dns");

    let mut manifest = customer();
    manifest.application = "other".to_owned();
    let error = Plan::for_placement(manifest, &snapshot, &placement, &BTreeMap::new());
    assert_eq!(
        error.unwrap_err().to_string(),
        "invalid estate plan: the placement of checkout is not for other"
    );
}

#[test]
fn a_plan_that_leaves_the_space_of_the_customer_is_not_possible() {
    let (snapshot, placement) = provider(None);
    let plan = |desired| {
        let manifest = with_pool("/acme/east-pool", &desired);
        Plan::for_placement(manifest, &snapshot, &placement, &BTreeMap::new())
    };
    let found = messages(plan(json!({
        "members": ["/Common/10.2.0.9%2:8443", {"name": "/acme/web", "address": "10.1.0.9%0"}],
        "monitor": "/globex/http and /Common/tcp",
        "description": "see /globex/wiki",
        "certificate": {"source": "aws", "secret": "/globex/tls"},
    })));
    assert_eq!(
        found,
        [
            "/acme/east-pool uses /globex/http, and only /acme and /Common are possible",
            "/acme/east-pool has the member 10.2.0.9%2:8443, which is in globex and not in acme",
            "/acme/east-pool has the member 10.1.0.9%0, which is in management and not in acme",
        ]
    );
    let error = plan(json!({"members": ["/acme/api.example.net:443"]}))
        .unwrap_err()
        .to_string();
    assert!(error.contains("is a host name"), "{error}");
}

#[test]
fn a_rule_knows_if_an_object_is_new() {
    let rule = Rule::new("freeze").change(Call::to(|change: Change| {
        let Change {
            action,
            unit,
            kind,
            path,
            ..
        } = change;
        (action == Action::Create).then(|| format!("{unit}: {kind} {path}"))
    }));
    let (snapshot, placement) = provider(Some(rule));
    let manifest = customer();
    let pools = manifest
        .objects
        .iter()
        .filter(|object| object.id.is("ltm/pool"));
    let mut observed: BTreeMap<ObjectId, Observation> = pools
        .map(|object| (object.id.clone(), Observation::Unknown))
        .collect();
    Plan::for_placement(manifest.clone(), &snapshot, &placement, &observed).unwrap();
    for (id, observation) in &mut observed {
        if id.authority == "west" {
            *observation = absent("r0");
        }
    }
    let found = messages(Plan::for_placement(
        manifest, &snapshot, &placement, &observed,
    ));
    assert_eq!(found, ["west: ltm pool /acme/west-pool"]);
}

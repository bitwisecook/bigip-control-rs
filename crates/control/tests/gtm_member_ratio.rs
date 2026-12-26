// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! LAB-27: change the ratio of an existing DNS pool member, not the ratio of a
//! new member. The private overlay is synthetic and gives no lab qualification.

use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, FieldState, ObjectRef, Value};
use bigip_transport_fixture::{Device as Fixture, gtm};
use serde_json::{Value as Json, json};

const POOL: &str = "/P/answers";
const SERVER: &str = "/Common/edge";
const BLUE: &str = "/Common/edge:/P/blue";
const GREEN: &str = "/Common/edge:/P/green";

fn pool() -> ObjectRef {
    ObjectRef::new("gtm/pool/a", POOL)
}

fn member() -> ObjectRef {
    pool().part("gtm/pool/a/members", BLUE)
}

fn fixture() -> (Fixture, Device) {
    let fixture = Fixture::with_pool("/P/shared", &[]);
    {
        let mut state = fixture.state();
        for (kind, name, fields) in [
            (
                "gtm/pool/a",
                POOL,
                json!({"ttl": 60, "membersReference": {
                "isSubcollection": true, "items": [
                    {"name": BLUE, "fullPath": BLUE, "memberOrder": 0, "ratio": 2},
                    {"name": GREEN, "fullPath": GREEN, "memberOrder": 1, "ratio": 7}
                ]}}),
            ),
            (
                "gtm/server",
                SERVER,
                json!({"virtualServersReference": {
                "isSubcollection": true, "items": [
                    {"name": "/P/blue", "fullPath": "/P/blue", "destination": "192.0.2.1:443"},
                    {"name": "/P/green", "fullPath": "/P/green", "destination": "192.0.2.2:443"}
                ]}}),
            ),
        ] {
            state
                .gtm
                .entry(kind.into())
                .or_default()
                .insert(name.into(), gtm::object(kind, name, 100, &fields));
        }
    }
    let driver = TmshDriver::new(Connection::tmsh(fixture.clone()));
    let device = Adaptor::open([("dns", driver)], Providers::in_memory())
        .unwrap()
        .device("dns")
        .unwrap();
    (fixture, device)
}

fn readback(device: &Device, ratio: i64) {
    let server = ObjectRef::new("gtm/server", SERVER);
    let view = device
        .load(&Call::new(), &[pool(), server.clone()])
        .unwrap();
    let observed = view.observation(&pool()).unwrap();
    assert!(observed.provenance.complete);
    assert_eq!(observed.field("ttl"), FieldState::explicit(60_i64));
    assert_eq!(observed.parts.len(), 2);
    for (name, order, ratio) in [(BLUE, 0, ratio), (GREEN, 1, 7)] {
        let part = observed
            .parts
            .values()
            .find(|p| p.key.name.as_deref() == Some(name))
            .unwrap();
        assert_eq!(part.key, pool().part("gtm/pool/a/members", name));
        assert_eq!(part.field("ratio"), FieldState::explicit(ratio));
        assert_eq!(part.field("member-order"), FieldState::explicit(order));
    }
    let observed = view.observation(&server).unwrap();
    assert!(observed.provenance.complete);
    assert_eq!(observed.parts.len(), 2);
    for (name, destination) in [("/P/blue", "192.0.2.1:443"), ("/P/green", "192.0.2.2:443")] {
        let part = observed
            .parts
            .values()
            .find(|p| p.key.name.as_deref() == Some(name))
            .unwrap();
        assert_eq!(
            part.key,
            server.clone().part("gtm/server/virtual-servers", name)
        );
        assert_eq!(
            part.field("destination"),
            FieldState::explicit(Value::Endpoint(destination.parse().unwrap()))
        );
    }
}

// Compare all stored objects. The fixture changes the pool generation on a write.
fn stored(fixture: &Fixture) -> Json {
    let mut objects = serde_json::to_value(&fixture.state().gtm).unwrap();
    objects["gtm/pool/a"][POOL]
        .as_object_mut()
        .unwrap()
        .remove("generation");
    objects
}

fn ratio_at(objects: &mut Json) -> &mut Json {
    &mut objects["gtm/pool/a"][POOL]["membersReference"]["items"][0]["ratio"]
}

// Include every request that is not an observational tmsh command. This detects
// attempted writes even if the fixture does not apply or commit them.
fn sends(fixture: &Fixture) -> Vec<String> {
    fixture
        .state()
        .log
        .iter()
        .filter(|(method, command)| {
            method != "TMSH"
                || !(command.starts_with("cd / ; list ") || command.starts_with("show "))
        })
        .map(|(_, command)| command.clone())
        .collect()
}

fn one_send(fixture: &Fixture, ratio: i64, previous: usize) {
    // tmsh rehearses a transaction without submitting it, then sends it once
    // with submit. Check both exact inputs and count only one native commit.
    let writes = sends(fixture);
    assert_eq!(writes.len(), 2 * (previous + 1), "{writes:?}");
    let edit = format!("modify gtm pool a {POOL} members modify {{ {BLUE} {{ ratio {ratio} }} }}");
    let rehearsal = &writes[2 * previous];
    let lines: Vec<_> = rehearsal.lines().collect();
    assert_eq!(lines.len(), 4, "{rehearsal}");
    assert_eq!(lines[0], "cd /P");
    assert_eq!(lines[1], "create cli transaction");
    // The run fence is part of the same transaction. Its run and attempt
    // identifiers vary. No other command may change configuration.
    let fence = lines[2]
        .strip_prefix("create ltm data-group internal /P/bigip_fence_")
        .unwrap();
    let (_, record) = fence.split_once(" type string records add { ").unwrap();
    let (attempt, run) = record.split_once(" { data ").unwrap();
    let run = run.strip_suffix(" } }").unwrap();
    assert!(attempt.starts_with(&format!("{run}.")));
    assert_eq!(lines[3], edit);
    assert_eq!(
        writes[2 * previous + 1],
        format!("{rehearsal}submit cli transaction\n")
    );
    assert_eq!(
        fixture.state().commits,
        u32::try_from(previous + 1).unwrap()
    );
}

#[test]
fn public_catalogue_refuses_existing_gtm_member_ratio() {
    // The test of the public record runs only with the public catalogue.
    if option_env!("BIGIP_PRIVATE_CATALOGUE").is_some() {
        return;
    }
    let (fixture, device) = fixture();
    let call = Call::new();
    let baseline = stored(&fixture);
    readback(&device, 2);
    let mut tx = device.transaction(None);
    tx.set(&member(), &["ratio"], 3.into());
    tx.load(&call).unwrap();
    let refusal = tx.commit(&call).unwrap_err();
    assert_eq!(refusal.problem().code, "bigip.qualify.capability");
    assert_eq!(sends(&fixture), Vec::<String>::new());
    assert_eq!(fixture.state().commits, 0);
    assert_eq!(stored(&fixture), baseline);
    readback(&device, 2);
}

#[test]
#[ignore = "needs BIGIP_PRIVATE_CATALOGUE=fixtures/overlays/gtm-ratio (synthetic only)"]
fn existing_gtm_member_ratio_and_inverse_have_one_send_each() {
    let (fixture, device) = fixture();
    let call = Call::new();
    let baseline = stored(&fixture);
    readback(&device, 2);
    let mut tx = device.transaction(None);
    tx.set(&member(), &["ratio"], 3.into());
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert_eq!(preview.blockers, []);
    assert_eq!(preview.units.len(), 1);
    assert_eq!(preview.units[0].route, "route:tmsh-transaction:1");
    assert_eq!(preview.irreversible, []);
    let changed = tx.commit(&call).unwrap();
    assert!(changed.is_committed());
    one_send(&fixture, 3, 0);
    let mut expected = baseline.clone();
    *ratio_at(&mut expected) = 3.into();
    assert_eq!(stored(&fixture), expected);
    readback(&device, 3);

    assert!(changed.revert(&call).unwrap().is_committed());
    one_send(&fixture, 2, 1);
    assert_eq!(stored(&fixture), baseline);
    readback(&device, 2);
}

#[test]
#[ignore = "needs BIGIP_PRIVATE_CATALOGUE=fixtures/overlays/gtm-ratio (synthetic only)"]
fn stale_existing_gtm_member_ratio_sends_nothing() {
    let (fixture, device) = fixture();
    let call = Call::new();
    let baseline = stored(&fixture);
    readback(&device, 2);
    // Another writer changes the existing member after the preview. The SDK
    // must not send a transaction that overwrites that change.
    let mut stale = device.transaction(None);
    stale.set(&member(), &["ratio"], 3.into());
    stale.load(&call).unwrap();
    assert_eq!(stale.preview().units.len(), 1);
    {
        let mut device_state = fixture.state();
        let pool = device_state
            .gtm
            .get_mut("gtm/pool/a")
            .unwrap()
            .get_mut(POOL)
            .unwrap();
        pool["membersReference"]["items"][0]["ratio"] = 4.into();
        pool["generation"] = 102.into();
    }
    let before = sends(&fixture);
    assert_eq!(before.len(), 0, "unexpected native sends: {before:?}");
    let refusal = stale.commit(&call).unwrap_err();
    assert_eq!(refusal.problem().code, "bigip.preview.changed");
    assert_eq!(sends(&fixture), before);
    assert_eq!(fixture.state().commits, 0);
    let mut expected = baseline;
    *ratio_at(&mut expected) = 4.into();
    assert_eq!(stored(&fixture), expected);
    readback(&device, 4);
}

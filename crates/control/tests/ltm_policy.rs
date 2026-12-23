// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rules of an LTM policy over REST and over tmsh: each change goes into a
//! draft and is published, and a revert gives the rules back.

use bigip_control::blocking::{self, Driver, Drivers, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, Read};
use bigip_object::Value;
use bigip_transport_fixture::Device;
use serde_json::Value as Json;

const POLICY: &str = "/P/shop";
const HOST: &str = "http-host host values { shop.example.com }";
const FORWARD: &str = "forward select pool /P/a";

fn devices() -> Result<Vec<(Device, blocking::Device)>, Error> {
    let rest =
        |device: &Device| Driver::from(RestDriver::new(Connection::exchange(device.clone())));
    let tmsh = |device: &Device| Driver::from(TmshDriver::new(Connection::tmsh(device.clone())));
    let drivers: [&dyn Fn(&Device) -> Driver; 2] = [&rest, &tmsh];
    drivers
        .into_iter()
        .map(|driver| {
            let fixture = Device::with_pool("/P/a", &[("/P/web1:8443", 1)]).verified();
            let adaptor = blocking::Adaptor::open(
                [("east-a", Drivers::from([driver(&fixture)]))],
                Providers::in_memory(),
            )?;
            Ok((fixture, adaptor.device("east-a")?))
        })
        .collect()
}

fn policy() -> ObjectRef {
    ObjectRef::new("ltm/policy", POLICY)
}

fn rule(name: &str) -> ObjectRef {
    policy().part("ltm/policy/rules", name)
}

fn add<const N: usize>(
    tx: &mut blocking::Transaction,
    key: &ObjectRef,
    fields: [(&str, Value); N],
) {
    tx.add(key, fields.map(|(name, value)| (name.to_owned(), value)));
}

fn text(lines: &[&str]) -> Value {
    lines.join("\n").as_str().into()
}

/// The rules of the published policy, without the generations.
fn stored(fixture: &Device) -> Option<Json> {
    let state = fixture.state();
    assert!(!state.ltm_policies.contains_key("/P/Drafts/shop"));
    Some(state.ltm_policies.get(POLICY)?["rulesReference"]["items"].clone())
}

/// A record for the policy does not permit a change of its rules.
#[test]
fn a_rule_needs_a_record_of_its_own() -> Result<(), Error> {
    for (_, device) in devices()? {
        let mut tx = device.transaction(None);
        add(
            &mut tx,
            &policy(),
            [("strategy", "/Common/first-match".into())],
        );
        add(&mut tx, &rule("shop"), [("actions", text(&[FORWARD]))]);
        tx.load(&Call::new())?;
        let [problem] = &tx.preview().blockers[..] else {
            panic!("{:?}", tx.preview().blockers);
        };
        assert_eq!(problem.code, "bigip.qualify.capability");
        assert!(problem.message.contains("add-part of ltm/policy/rules"));
    }
    Ok(())
}

#[test]
#[ignore = "needs BIGIP_PRIVATE_CATALOGUE with add-part, remove-part, set-member-field and clear-member-field of ltm/policy/rules on route:rest-part:1 and route:tmsh-transaction:1"]
fn the_rules_of_a_policy_change_and_come_back() -> Result<(), Error> {
    let call = Call::new();
    for (fixture, device) in devices()? {
        let commit = |edit: &dyn Fn(&mut blocking::Transaction)| {
            let mut tx = device.transaction(None);
            edit(&mut tx);
            let outcome = tx.commit(&call).unwrap();
            assert!(outcome.is_committed(), "{outcome:?}");
            outcome
        };
        let made = commit(&|tx| {
            add(tx, &policy(), [("strategy", "/Common/first-match".into())]);
            add(
                tx,
                &rule("shop"),
                [
                    ("ordinal", Value::Integer(1)),
                    ("conditions", text(&[HOST])),
                    (
                        "actions",
                        text(&[FORWARD, "http-header insert name X-Shop value \"a b\""]),
                    ),
                ],
            );
            add(
                tx,
                &rule("other"),
                [
                    ("ordinal", Value::Integer(2)),
                    (
                        "actions",
                        text(&["http-reply redirect location https://www.example.com/"]),
                    ),
                ],
            );
        });
        let before = stored(&fixture).unwrap();
        assert_eq!(before.as_array().unwrap().len(), 2);
        assert_eq!(before[0]["actionsReference"]["items"][1]["value"], "a b");

        // The same text in another order has nothing to do.
        let mut same = device.transaction(None);
        let again = "values { shop.example.com } http-host host request index 0";
        same.set(&rule("shop"), &["conditions"], again.into());
        same.load(&call)?;
        assert_eq!(same.preview().blockers, []);
        assert_eq!(same.preview().to_json()["units"], serde_json::json!([]));

        let changed = commit(&|tx| {
            tx.set(&rule("shop"), &["actions"], text(&["asm disable"]));
            tx.clear(&rule("shop"), &["conditions"]);
            tx.delete(&rule("other"));
            add(tx, &rule("last"), [("actions", text(&["asm disable"]))]);
        });
        let after = stored(&fixture).unwrap();
        assert_eq!(after[0]["conditionsReference"], Json::Null);
        assert_eq!(
            after[0]["actionsReference"]["items"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            (&after[1]["name"], &after[1]["ordinal"]),
            (&"last".into(), &2.into())
        );

        let view = device.load(&call, Read::keys([policy()]))?;
        let parts = &view.observation(&policy()).unwrap().parts;
        assert_eq!(parts.len(), 2);

        assert!(changed.revert(&call)?.is_committed());
        assert_eq!(stored(&fixture).unwrap(), before);
        assert!(made.revert(&call)?.is_committed());
        assert_eq!(stored(&fixture), None);
    }
    Ok(())
}

/// The device takes two rules with one ordinal, and does not say which is first.
#[test]
fn two_rules_with_one_ordinal_are_refused() -> Result<(), Error> {
    for (fixture, device) in devices()? {
        fixture.add_ltm_policy(POLICY, &[("waf", "0", "/P/protection")]);
        let mut tx = device.transaction(None);
        add(
            &mut tx,
            &rule("shop"),
            [
                ("ordinal", Value::Integer(0)),
                ("actions", text(&[FORWARD])),
            ],
        );
        tx.load(&Call::new())?;
        let blockers = tx.preview().blockers;
        assert!(
            blockers
                .iter()
                .any(|b| b.message.contains("both have ordinal 0")),
            "{blockers:?}"
        );
    }
    Ok(())
}

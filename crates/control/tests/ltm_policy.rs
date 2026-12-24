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
use bigip_transport_fixture::{Device, Point};
use serde_json::Value as Json;

const POLICY: &str = "/P/shop";
const HOST: &str = "http-host host values { shop.example.com }";
const FORWARD: &str = "forward select pool /P/a";

fn open(tmsh: bool) -> Result<(Device, blocking::Adaptor), Error> {
    let fixture = Device::with_pool("/P/a", &[("/P/web1:8443", 1)]).verified();
    let driver = if tmsh {
        Driver::from(TmshDriver::new(Connection::tmsh(fixture.clone())))
    } else {
        Driver::from(RestDriver::new(Connection::exchange(fixture.clone())))
    };
    let adaptor = blocking::Adaptor::open(
        [("east-a", Drivers::from([driver]))],
        Providers::in_memory(),
    )?;
    Ok((fixture, adaptor))
}

fn devices() -> Result<Vec<(Device, blocking::Device)>, Error> {
    [false, true]
        .into_iter()
        .map(|tmsh| {
            let (fixture, adaptor) = open(tmsh)?;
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
        assert_eq!(tx.preview().units.len(), 2, "the draft, then the publish");
        if device_makes_rules() {
            continue;
        }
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

/// Without a record that permits to make a rule, no revert could give the rules
/// back, so the preview says it. The delete itself has a record over REST.
#[test]
fn a_delete_of_a_policy_with_rules_says_that_it_cannot_be_undone() -> Result<(), Error> {
    if device_makes_rules() {
        return Ok(());
    }
    for (fixture, device) in devices()? {
        fixture.add_ltm_policy(POLICY, &[("waf", "0", "/P/protection")]);
        // No condition of the rule needs the word that the fixture gives.
        fixture.state().ltm_policies.get_mut(POLICY).unwrap()["requires"] = Json::Null;
        let mut tx = device.transaction(None);
        tx.delete(&rule("waf"));
        tx.delete(&policy());
        tx.load(&Call::new())?;
        let preview = tx.preview();
        // Over tmsh the delete of the entry needs a record too.
        let mut blockers = preview.blockers.iter();
        assert!(blockers.all(|one| one.message.contains("remove-part of ltm/policy/rules")));
        let [problem] = &preview.irreversible[..] else {
            panic!("{:?}", preview.irreversible);
        };
        assert!(
            problem.message.contains("no capability record"),
            "{problem}"
        );
    }
    Ok(())
}

fn device_makes_rules() -> bool {
    bigip_adaptor::appliance::capabilities()
        .iter()
        .any(|record| record.kind == "ltm/policy/rules" && record.operation == "add-part")
}

/// The write of the draft and its publish are two steps, so a run can stop between
/// them. A refused publish removes the draft. A lost reply leaves it, and the
/// recovery finishes the run.
#[test]
#[ignore = "needs BIGIP_PRIVATE_CATALOGUE with add-part and remove-part of ltm/policy/rules on route:rest-part:1 and route:tmsh-transaction:1"]
fn a_stop_before_the_publish_leaves_no_draft() -> Result<(), Error> {
    let call = Call::new();
    for tmsh in [false, true] {
        for (exists, lost) in [(false, false), (false, true), (true, false), (true, true)] {
            let (fixture, adaptor) = open(tmsh)?;
            let device = adaptor.device("east-a")?;
            if exists {
                fixture.add_ltm_policy(POLICY, &[("waf", "0", "/P/protection")]);
            }
            let before = stored(&fixture);
            let mut tx = device.transaction(Some("stop"));
            if !exists {
                add(
                    &mut tx,
                    &policy(),
                    [("strategy", "/Common/first-match".into())],
                );
            }
            add(
                &mut tx,
                &rule("shop"),
                [
                    ("ordinal", Value::Integer(5)),
                    ("actions", text(&["asm disable"])),
                ],
            );
            tx.load(&call)?;
            assert_eq!(tx.preview().units.len(), 2);
            let point = if lost {
                Point::AfterSend
            } else {
                Point::Reply(400, "01070712:3: refused")
            };
            if tmsh {
                fixture.fault_at("TMSH", "publish ltm policy", point);
            } else {
                fixture.fault_at("POST", "publish", point);
            }
            let error = tx.commit(&call).unwrap_err();
            fixture.clear_faults();
            let drafted = || {
                let state = fixture.state();
                state.ltm_policies.contains_key("/P/Drafts/shop")
            };
            if matches!(error, Error::InDoubt(_)) {
                assert!(lost);
                adaptor.recover(&call)?;
            }
            assert!(
                !drafted(),
                "tmsh {tmsh} exists {exists} lost {lost}: {error:?}"
            );
            let after = stored(&fixture);
            let rules = after
                .as_ref()
                .map_or(0, |all| all.as_array().unwrap().len());
            if after != before {
                assert_eq!(rules, usize::from(exists) + 1);
            }
        }
    }
    Ok(())
}

/// A draft that no run of this session made stays, and the next run says so.
#[test]
#[ignore = "needs BIGIP_PRIVATE_CATALOGUE with add-part of ltm/policy/rules on route:rest-part:1 and route:tmsh-transaction:1"]
fn a_draft_of_another_writer_stops_a_new_policy() -> Result<(), Error> {
    let call = Call::new();
    for tmsh in [false, true] {
        let (fixture, adaptor) = open(tmsh)?;
        fixture.add_ltm_policy("/P/Drafts/shop", &[("waf", "0", "/P/protection")]);
        let mut tx = adaptor.device("east-a")?.transaction(None);
        add(
            &mut tx,
            &policy(),
            [("strategy", "/Common/first-match".into())],
        );
        add(&mut tx, &rule("shop"), [("actions", text(&[FORWARD]))]);
        let error = tx.commit(&call).unwrap_err();
        assert!(error.to_string().contains("already exists"), "{error}");
        let state = fixture.state();
        assert_eq!(
            state.ltm_policies.len(),
            1,
            "the draft of the other writer stays"
        );
    }
    Ok(())
}

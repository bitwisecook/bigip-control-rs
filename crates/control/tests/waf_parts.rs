// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Every part of a WAF policy and every field that the catalogue lets a
//! program write: made, changed, cleared, deleted and put back, through HTTPS
//! and through the device shell. After each step the entities and the policy
//! document say the same.

use std::collections::BTreeMap;

use base64::Engine as _;
use bigip_adaptor::codec::asm::document_view;
use bigip_control::blocking::{self, Driver, Drivers, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, Problem, Read, Value};
use bigip_object::{Field, FieldState, Form, Kind, Presence, UnreadReason};
use bigip_transport::{HttpExchange as _, HttpRequest, ShellCarrier, ShellReply, ShellRequest};
use bigip_transport_fixture::{Device, Point};
use serde_json::json;

const POLICY: &str = "/P/wp";
const ID: &str = "wpid";

/// The device shell: answers the lines of asm over shell from the device.
struct Shell(Device);

impl ShellCarrier for Shell {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        assert!(request.command.starts_with("perl "));
        let input = String::from_utf8(request.input.clone().unwrap_or_default()).unwrap();
        let mut stdout = Vec::new();
        for line in input.lines() {
            let line: serde_json::Value = serde_json::from_str(line).unwrap();
            let text = |name: &str| line[name].as_str().unwrap_or_default().to_owned();
            let request = HttpRequest::new(&text("method"), text("path")).json(&text("body"));
            let reply = self.0.exchange(call, &request)?;
            let body = base64::engine::general_purpose::STANDARD.encode(&reply.body);
            stdout.extend(
                json!({"status": reply.status, "body": body})
                    .to_string()
                    .bytes(),
            );
            stdout.push(b'\n');
        }
        Ok(ShellReply {
            stdout,
            stderr: vec![],
            exit: Some(0),
        })
    }
}

fn device() -> Device {
    let device = Device::default();
    // The service gives each of these fields, also at its default.
    let fields = json!({"enforcementMode": "blocking", "description": "start",
        "protocolIndependent": false, "enablePassiveMode": false,
        "general": {"enforcementReadinessPeriod": 7, "maskCreditCardNumbersInRequest": true,
            "pathParameterHandling": "as-parameters", "triggerAsmIruleEvent": "disabled",
            "trustXff": false, "enableEventCorrelation": true,
            "allowedResponseCodes": [400, 404]},
        "data-guard": {"enabled": true, "creditCardNumbers": true, "usSocialSecurityNumbers": true,
            "customPatterns": false, "exceptionPatterns": false, "fileContentDetection": false,
            "maskData": true, "enforcementMode": "ignore-urls-in-list",
            "lastCcnDigitsToExpose": 4, "lastSsnDigitsToExpose": 4},
        "csrf-protection": {"enabled": true, "expirationTimeInSeconds": "disabled", "sslOnly": false},
        "behavioral-enforcement": {"enableBehavioralEnforcement": false},
        "cookie-settings": {"maximumCookieHeaderLength": "8192"},
        "header-settings": {"maximumHttpHeaderLength": "8192"},
        "database-protection": {"databaseProtectionEnabled": false, "userSource": "apm"},
        "antivirus": {"inspectHttpUploads": false},
        "policy-builder": {"fullyAutomatic": false, "learningMode": "manual"},
        "signature-settings": {"minimumAccuracyForAutoAddedSignatures": "low",
            "signatureStaging": true}});
    device.add_waf_policy_at(ID, POLICY, &fields);
    let sets = [("s1", "Generic"), ("s2", "Other set: 100%")];
    device.state().waf.signature_sets = sets.map(|(id, n)| (id.into(), n.into())).into();
    device
}

fn open(driver: Driver) -> blocking::Adaptor {
    blocking::Adaptor::open([("east-a", driver)], Providers::in_memory()).unwrap()
}

/// The two carriers of the WAF routes, each with a device of its own.
fn carriers() -> [(&'static str, Device, blocking::Adaptor); 2] {
    let https = device();
    let rest = RestDriver::new(Connection::exchange(https.clone()));
    let shell = device();
    let connection = Connection::shell(Shell(shell.clone())).with_account("admin");
    let asm = Connection::asm_shell(&connection).unwrap();
    let tmsh = TmshDriver::new(Connection::tmsh(shell.clone()));
    [
        ("https", https, open(rest.into())),
        ("shell", shell, open(Driver::from(tmsh).with_asm(asm))),
    ]
}

fn policy() -> ObjectRef {
    ObjectRef::new("asm/policy", POLICY)
}

fn known(kind: &Kind) -> &'static [Field] {
    &bigip_adaptor::schema()
        .get(kind)
        .expect("a known kind")
        .fields
}

/// The kinds of the parts of a policy, with a name for a new part of each.
fn parts() -> Vec<(Kind, &'static str)> {
    let kinds = known(&policy().kind).iter().filter_map(|f| match &f.form {
        Form::Parts(kind) => Some(kind.clone()),
        _ => None,
    });
    kinds
        .map(|kind| {
            let name = match kind.path().as_ref() {
                "asm/policy/url" => "https:/a:b/{policy}",
                "asm/policy/signature-set" => "Other set: 100%",
                "asm/policy/host-name" => "shop.example",
                _ => "new-one",
            };
            (kind, name)
        })
        .collect()
}

/// Two values that fit a field.
fn values(field: &Field) -> [Value; 2] {
    match field.form {
        Form::Flag => [Value::Flag(true), Value::Flag(false)],
        Form::Integer => [Value::Integer(10), Value::Integer(20)],
        Form::Text => {
            let word = |at: usize, other: &str| {
                let keyword = field.keywords.get(at).map(ToString::to_string);
                Value::Text(keyword.unwrap_or_else(|| other.into()).into())
            };
            [word(0, "one {policy}"), word(1, "two")]
        }
        ref other => panic!("{}: no value for {other:?}", field.name),
    }
}

/// The fields of a policy or a part that a change can write, without the
/// collections of parts.
fn writable(kind: &Kind) -> impl Iterator<Item = &'static Field> {
    let entry = bigip_adaptor::catalogue().kind(&kind.path()).unwrap();
    let fixed: Vec<_> = entry
        .fields
        .into_iter()
        .filter(|f| f.replace_only)
        .collect();
    let all = known(kind).iter();
    all.filter(|f| !f.device && !matches!(f.form, Form::Parts(_)))
        .filter(move |f| !fixed.iter().any(|other| *other.name == *f.name))
}

type Facts = BTreeMap<String, String>;

/// Each field of the policy and of each part, from the entities, after a check that the policy
/// document gives the same.
fn facts(device: &Device, adaptor: &blocking::Adaptor) -> Facts {
    let of = |view: &bigip_control::View| -> Facts {
        let observation = view.observation(&policy()).expect("the policy");
        let mut facts = Facts::new();
        for field in writable(&policy().kind) {
            if let Some(value) = observation.field(&field.name).value() {
                facts.insert(field.name.to_string(), value.to_string());
            }
        }
        for (name, part) in &observation.parts {
            facts.insert(name.to_string(), String::new());
            for (field, state) in &part.fields {
                if let Some(value) = state.value() {
                    facts.insert(format!("{name}.{field}"), value.to_string());
                }
            }
        }
        facts
    };
    let view = adaptor.device("east-a").unwrap();
    let entities = of(&view.load(&Call::new(), &[policy()]).unwrap());
    let link = json!({"policyReference": {"link": format!("https://localhost/x/{ID}")}});
    let task = device.state().waf.export(&link).unwrap();
    let text = task["result"]["file"].as_str().unwrap().to_owned();
    let document = of(&document_view("east-a", &text, false).unwrap());
    assert_eq!(entities, document);
    entities
}

fn change(
    adaptor: &blocking::Adaptor,
    edit: impl FnOnce(&mut blocking::Transaction),
) -> Result<blocking::CommitOutcome, Error> {
    let mut tx = adaptor.device("east-a")?.transaction(None);
    edit(&mut tx);
    tx.accept_irreversible();
    let mut outcome = tx.commit(&Call::new())?;
    assert!(outcome.is_committed(), "{:?}", outcome.run().status());
    outcome.accept_irreversible();
    Ok(outcome)
}

fn revert(outcome: &blocking::CommitOutcome) {
    assert!(outcome.revert(&Call::new()).unwrap().is_committed());
}

/// Sets each field to its first or its second value.
fn set_all(tx: &mut blocking::Transaction, key: &ObjectRef, at: usize) {
    for field in writable(&key.kind) {
        // The device gives the details of these two only while they are on.
        let switch = ["data-guard-enabled", "csrf-protection-enabled"];
        let at = if switch.contains(&&*field.name) {
            0
        } else {
            at
        };
        tx.set(key, &[&field.name], values(field)[at].clone());
    }
}

/// Gives each field that has a default its default. False if there is none. A
/// field that shows its default already needs no write.
fn clear_all(adaptor: &blocking::Adaptor, key: &ObjectRef) -> bool {
    let mut fields = writable(&key.kind)
        .filter(|f| f.omitted.is_some())
        .peekable();
    if fields.peek().is_none() {
        return false;
    }
    let mut tx = adaptor.device("east-a").unwrap().transaction(None);
    fields.for_each(|f| tx.clear(key, &[&f.name]));
    tx.accept_irreversible();
    tx.commit(&Call::new()).unwrap();
    true
}

/// Runs each step on one part kind, and gives the facts after each.
fn exercise(device: &Device, adaptor: &blocking::Adaptor, kind: &Kind, name: &str) -> Vec<Facts> {
    let part = policy().part(kind.path().as_ref(), name);
    let start = facts(device, adaptor);
    let fields: Vec<(String, Value)> = writable(kind)
        .map(|f| (f.name.to_string(), values(f)[0].clone()))
        .collect();
    change(adaptor, |tx| tx.add(&part, fields)).unwrap();
    let made = facts(device, adaptor);
    let mut seen = vec![start.clone(), made.clone()];
    if writable(kind).next().is_some() {
        let changed = change(adaptor, |tx| set_all(tx, &part, 1)).unwrap();
        seen.push(facts(device, adaptor));
        assert_ne!(seen[2], made, "{kind}");
        revert(&changed);
        assert_eq!(
            facts(device, adaptor),
            made,
            "{kind}: the inverse of a change"
        );
    }
    if clear_all(adaptor, &part) {
        seen.push(facts(device, adaptor));
    }
    let before = facts(device, adaptor);
    let deleted = change(adaptor, |tx| tx.delete(&part)).unwrap();
    assert_eq!(facts(device, adaptor), start, "{kind}: deleted");
    if kind.path() == "asm/policy/url" {
        // The service gives a URL records that no program writes, so no
        // create gives the same URL back.
        let refused = deleted.revert(&Call::new()).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.revert.irreversible");
        assert_eq!(facts(device, adaptor), start);
    } else {
        revert(&deleted);
        let after = facts(device, adaptor);
        assert_eq!(after, before, "{kind}: the inverse of a delete");
    }
    seen
}

#[test]
fn every_part_and_field_works_on_each_carrier_and_in_the_document() {
    let parts = parts();
    assert_eq!(parts.len(), 8);
    let runs = carriers().map(|(carrier, device, adaptor)| {
        let seen: Vec<Vec<Facts>> = parts
            .iter()
            .map(|(kind, name)| exercise(&device, &adaptor, kind, name))
            .collect();
        assert!(!device.state().waf.by_id[ID].modified, "{carrier}");
        seen
    });
    assert_eq!(runs[0], runs[1], "the carriers give the same");
}

#[test]
fn every_field_of_a_policy_works_on_each_carrier_and_in_the_document() {
    let runs = carriers().map(|(_, device, adaptor)| {
        change(&adaptor, |tx| set_all(tx, &policy(), 0)).unwrap();
        let first = facts(&device, &adaptor);
        let changed = change(&adaptor, |tx| set_all(tx, &policy(), 1)).unwrap();
        let second = facts(&device, &adaptor);
        assert_eq!(second.len(), writable(&policy().kind).count());
        assert_ne!(first, second);
        revert(&changed);
        assert_eq!(facts(&device, &adaptor), first);
        assert!(clear_all(&adaptor, &policy()));
        [first, second, facts(&device, &adaptor)]
    });
    assert_eq!(runs[0], runs[1], "the carriers give the same");
}

#[test]
fn a_signature_set_that_the_device_does_not_have_is_not_sent() {
    for (carrier, device, adaptor) in carriers() {
        let set = policy().part("asm/policy/signature-set", "Unknown");
        let mut tx = adaptor.device("east-a").unwrap().transaction(None);
        tx.add(&set, [("block".to_owned(), Value::Flag(true))]);
        let refused = tx.commit(&Call::new()).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.waf.part", "{carrier}");
        let state = device.state();
        let bulk = |(method, path): &&(String, String)| method == "POST" && path.contains("/bulk");
        assert_eq!(state.log.iter().filter(bulk).count(), 0, "{carrier}");
    }
}

#[test]
fn a_policy_that_the_account_does_not_see_is_not_absent() {
    for (carrier, device, adaptor) in carriers() {
        let partition = POLICY.trim_start_matches('/').split('/').next().unwrap();
        device.state().hidden.insert(partition.to_owned());
        let url = policy().part("asm/policy/url", "https:/new");
        let edits: [&dyn Fn(&mut blocking::Transaction); 4] = [
            &|tx| tx.set(&policy(), &["description"], Value::Text("two".into())),
            &|tx| tx.add(&url, [("method".to_owned(), Value::Text("GET".into()))]),
            &|tx| tx.set(&url, &["method"], Value::Text("GET".into())),
            &|tx| tx.delete(&url),
        ];
        for (at, edit) in edits.iter().enumerate() {
            let mut tx = adaptor.device("east-a").unwrap().transaction(None);
            edit(&mut tx);
            let refused = tx.commit(&Call::new()).unwrap_err();
            let problem = refused.problem();
            assert_eq!(
                problem.code, "bigip.preview.incomplete-baseline",
                "{carrier} {at}"
            );
            assert!(
                !device
                    .state()
                    .log
                    .iter()
                    .any(|(_, path)| path.contains("/bulk"))
            );
        }
    }
}

#[test]
fn a_build_without_a_settings_resource_keeps_the_other_fields() {
    for (carrier, device, adaptor) in carriers() {
        {
            let mut state = device.state();
            let held = state.waf.by_id.get_mut(ID).unwrap();
            held.fields.remove("policy-builder");
        }
        let handle = adaptor.device("east-a").unwrap();
        let view = handle.load(&Call::new(), &[policy()]).unwrap();
        let seen = view.observation(&policy()).expect("the policy");
        assert_eq!(seen.field("trust-xff").value(), Some(&Value::Flag(false)));
        let missing = seen.field("learning-mode");
        assert!(
            matches!(missing, bigip_object::FieldState::Unread(_)),
            "{carrier}: {missing:?}"
        );
        let mut tx = handle.transaction(None);
        tx.set(&policy(), &["learning-mode"], Value::Text("manual".into()));
        assert!(tx.commit(&Call::new()).is_err(), "{carrier}");
        let state = device.state();
        let bulk = |(method, path): &&(String, String)| method == "POST" && path.contains("/bulk");
        assert_eq!(state.log.iter().filter(bulk).count(), 0, "{carrier}");
    }
}

#[test]
fn data_guard_and_its_details_change_in_one_request() {
    for (carrier, device, adaptor) in carriers() {
        let commit = |fields: &[(&str, bool)]| {
            let mut tx = adaptor.device("east-a").unwrap().transaction(None);
            for (name, value) in fields {
                tx.set(&policy(), &[name], Value::Flag(*value));
            }
            tx.commit(&Call::new())
        };
        let (on, mask) = ("data-guard-enabled", "data-guard-mask-data");
        let held = || device.state().waf.by_id[ID].fields["data-guard"].clone();
        let off = json!({"enabled": false, "enforcementMode": "ignore-urls-in-list"});
        assert!(commit(&[(on, false)]).unwrap().is_committed());
        assert_eq!(held(), off, "{carrier}");

        // The device would answer 200 and drop the value.
        let refused = commit(&[(mask, true)]).unwrap_err();
        assert_eq!(refused.problem().code, "bigip.units.field");
        assert!(refused.problem().message.contains(on), "{refused:?}");

        let outcome = commit(&[(on, true), (mask, true)]).unwrap();
        assert!(outcome.is_committed());
        assert_eq!(
            (&held()["enabled"], &held()["maskData"]),
            (&json!(true), &json!(true))
        );
        revert(&outcome);
        assert_eq!(held(), off, "{carrier}");
    }
}

/// A build that does not give each setting, so the read asks the next driver.
fn older(name: &str) -> Device {
    let device = Device::default();
    device.add_waf_policy_at(
        ID,
        name,
        &json!({"enforcementMode": "blocking", "active": true}),
    );
    let urls = vec![json!({"id": "u1", "name": "/a", "protocol": "http", "isAllowed": true})];
    let mut state = device.state();
    let parts = &mut state.waf.by_id.get_mut(ID).unwrap().parts;
    parts.insert("urls".into(), urls);
    drop(state);
    device
}

fn rest(device: &Device) -> Driver {
    RestDriver::new(Connection::exchange(device.clone())).into()
}

fn tmsh(device: &Device) -> Driver {
    TmshDriver::new(Connection::tmsh(device.clone())).into()
}

/// tmsh does not find a policy outside `/Common` with `all-properties` (WB-077).
#[test]
fn a_policy_in_any_partition_is_there_with_each_order_of_the_drivers() -> Result<(), Error> {
    for name in ["/Common/wp", POLICY] {
        let device = older(name);
        let key = ObjectRef::new("asm/policy", name);
        let missing = ObjectRef::new("asm/policy", "/P/missing");
        let read = |drivers: Vec<Driver>| {
            let adaptor = blocking::Adaptor::open(
                [("east-a", Drivers::from(drivers))],
                Providers::in_memory(),
            )?;
            adaptor
                .device("east-a")?
                .load(&Call::new(), Read::keys([key.clone(), missing.clone()]))
        };
        let alone = read(vec![rest(&device)])?;
        let alone = alone.observation(&key).unwrap();
        assert!(alone.fields.values().any(|state| !state.is_read()));
        assert_eq!(alone.parts.len(), 1);
        for drivers in [
            vec![rest(&device), tmsh(&device)],
            vec![tmsh(&device), rest(&device)],
            vec![tmsh(&device)],
        ] {
            let count = drivers.len();
            let view = read(drivers)?;
            let found = view.observation(&key).unwrap();
            assert_eq!(found.presence, Presence::Present);
            for (field, state) in alone.fields.iter().filter(|(_, state)| state.is_read()) {
                let now = &found.fields[field];
                assert!(
                    if count == 1 {
                        !now.is_read() || now.same_value(state)
                    } else {
                        now.same_value(state)
                    },
                    "{name} {field}: {now:?} {state:?}"
                );
            }
            let parts = if count == 1 { 0 } else { alone.parts.len() };
            assert_eq!(found.parts.len(), parts);
            let absent = view.observation(&missing).unwrap();
            assert_eq!(absent.presence, Presence::Absent, "{count}");
        }

        for drivers in [vec![rest(&device), tmsh(&device)], vec![tmsh(&device)]] {
            let adaptor = blocking::Adaptor::open(
                [("east-a", Drivers::from(drivers))],
                Providers::in_memory(),
            )?;
            let east = adaptor.device("east-a")?;
            let all = east.load(&Call::new(), Read::kind("asm/policy"))?;
            assert!(all.observation(&key).is_some(), "{name}");
        }
        let both = Drivers::from([rest(&device), tmsh(&device)]);
        let adaptor = blocking::Adaptor::open([("east-a", both)], Providers::in_memory())?;
        let mut tx = adaptor.device("east-a")?.transaction(None);
        tx.set(&key, &["enforcement-mode"], "blocking".into());
        tx.load(&Call::new())?;
        assert!(tx.preview().is_ready(), "{:?}", tx.preview().blockers);
        assert_eq!(tx.preview().to_json()["units"], json!([]));
    }
    Ok(())
}

/// tmsh does not give the parts of a policy, so it does not show that one is absent.
#[test]
fn a_part_that_tmsh_does_not_give_is_not_known() -> Result<(), Error> {
    let device = older(POLICY);
    let adaptor = blocking::Adaptor::open(
        [("east-a", Drivers::from(tmsh(&device)))],
        Providers::in_memory(),
    )?;
    for (kind, _) in parts() {
        // The URL is on the device, and no other part is.
        let part = policy().part(kind, "http:/a");
        let blockers = |edit: &dyn Fn(&mut blocking::Transaction)| -> Result<_, Error> {
            let mut tx = adaptor.device("east-a")?.transaction(None);
            edit(&mut tx);
            tx.load(&Call::new())?;
            Ok(tx.check())
        };
        for found in [
            blockers(&|tx| tx.delete(&part))?,
            blockers(&|tx| tx.add(&part, []))?,
            blockers(&|tx| tx.set(&policy(), &["urls", "http:/a", "is-allowed"], false.into()))?,
        ] {
            let codes: Vec<_> = found.iter().map(|problem| &*problem.code).collect();
            assert_eq!(codes, ["bigip.preview.incomplete-baseline"], "{found:?}");
            assert!(found[0].message.contains("read"), "{found:?}");
        }
    }
    Ok(())
}

/// The first driver has answered, so a failure of the next leaves only the extra
/// fields unread.
#[test]
fn a_refusal_of_the_next_driver_does_not_hide_the_policy() -> Result<(), Error> {
    let device = older(POLICY);
    let open = Drivers::from([rest(&device), tmsh(&device)]);
    let adaptor = blocking::Adaptor::open([("east-a", open)], Providers::in_memory())?;
    let load = || {
        adaptor
            .device("east-a")?
            .load(&Call::new(), Read::keys([policy()]))
    };
    device.fault_at(
        "TMSH",
        "list asm policy",
        Point::Reply(1, "Syntax Error: no such module"),
    );
    let view = load()?;
    let found = view.observation(&policy()).unwrap();
    assert_eq!(found.presence, Presence::Present);
    let unread: Vec<_> = found
        .fields
        .values()
        .filter(|state| !state.is_read())
        .collect();
    assert_ne!(unread.len(), 0);
    for state in unread {
        let FieldState::Unread(UnreadReason::Failed(why)) = state else {
            panic!("{state:?}");
        };
        assert!(
            why.contains("tmsh driver") && why.contains("no such module"),
            "{why}"
        );
    }
    Ok(())
}

/// A build without one kind of part answers its page with 404. The policy is there,
/// and only that list is unread.
#[test]
fn a_missing_kind_of_part_does_not_make_the_policy_absent() -> Result<(), Error> {
    let texts = ["", "Public URI path not registered"];
    let cases = texts.map(|text| carriers().into_iter().map(move |carrier| (carrier, text)));
    for ((route, device, adaptor), text) in cases.into_iter().flatten() {
        let east = adaptor.device("east-a")?;
        for _ in 0..2 {
            device.fault_at("GET", "/wpid/host-names", Point::Reply(404, text));
        }
        let view = east.load(&Call::new(), Read::key(policy()))?;
        let found = view.observation(&policy()).unwrap();
        assert_eq!(found.presence, Presence::Present, "{route}");
        assert!(!found.fields["host-names"].is_read(), "{route}");
        assert!(found.fields["urls"].is_read(), "{route}");
        device.clear_faults();

        // An entry of the list that was not read is not known.
        for _ in 0..2 {
            device.fault_at("GET", "/wpid/host-names", Point::Reply(404, text));
        }
        let mut tx = east.transaction(None);
        let kind = Kind::new("asm/policy/host-name");
        tx.delete(&policy().part(kind, "shop.example"));
        tx.load(&Call::new())?;
        let codes: Vec<_> = tx.check().into_iter().map(|problem| problem.code).collect();
        assert_eq!(codes, ["bigip.preview.incomplete-baseline"], "{route}");
        device.clear_faults();
        let view = east.load(&Call::new(), Read::key(policy()))?;
        let found = view.observation(&policy()).unwrap();
        assert!(found.fields["host-names"].is_read(), "{route}");
    }
    Ok(())
}

/// The service answers 200 to such a change, and keeps the old value.
#[test]
fn a_field_of_the_create_does_not_change_later() {
    for (carrier, device, adaptor) in carriers() {
        let url = policy().part("asm/policy/url", "https:/fixed");
        let handle = adaptor.device("east-a").unwrap();
        let mut tx = handle.transaction(None);
        tx.add(&url, [("is-allowed".to_owned(), Value::Flag(false))]);
        assert!(tx.commit(&Call::new()).unwrap().is_committed(), "{carrier}");
        let bulk = |(method, path): &&(String, String)| method == "POST" && path.contains("/bulk");
        let sent = device.state().log.iter().filter(bulk).count();
        let edits: [&dyn Fn(&mut blocking::Transaction); 2] = [
            &|tx| tx.set(&url, &["is-allowed"], Value::Flag(true)),
            &|tx| tx.clear(&url, &["is-allowed"]),
        ];
        for edit in edits {
            let mut tx = handle.transaction(None);
            edit(&mut tx);
            let refused = tx.commit(&Call::new()).unwrap_err();
            assert_eq!(refused.problem().code, "bigip.units.field", "{carrier}");
            assert!(refused.problem().message.contains("is-allowed"));
        }
        assert_eq!(device.state().log.iter().filter(bulk).count(), sent);
    }
}

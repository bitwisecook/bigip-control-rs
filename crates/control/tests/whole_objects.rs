// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A delete that names only the object, and the revert that gives it back with
//! its parts (WB-086).

use std::collections::BTreeMap;

use bigip_control::blocking::{Adaptor, CommitOutcome, Device, Providers, Transaction};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, Read};
use bigip_object::{FieldState, Presence, Value};
use bigip_transport_fixture::{Device as Fixture, Point};
use serde_json::json;

fn device(fixture: &Fixture, driver: &str) -> Device {
    let providers = Providers::in_memory();
    let adaptor = if driver == "rest" {
        let rest = RestDriver::new(Connection::exchange(fixture.clone()));
        Adaptor::open([("east-a", rest)], providers)
    } else {
        let tmsh = TmshDriver::new(Connection::tmsh(fixture.clone()));
        Adaptor::open([("east-a", tmsh)], providers)
    };
    adaptor.unwrap().device("east-a").unwrap()
}

type Fields = BTreeMap<String, Option<Value>>;

/// The value, from the device or as its default.
fn known(state: &FieldState) -> Option<Value> {
    match state {
        FieldState::Opaque(text) => Some(Value::Text(text.clone())),
        state => state.value().cloned(),
    }
}

/// The fields of the object and of each part, or `None` if it is absent.
fn seen(device: &Device, key: &ObjectRef) -> Option<BTreeMap<String, Fields>> {
    let view = device.load(&Call::new(), Read::key(key.clone())).unwrap();
    let object = view.observation(key)?;
    if object.presence != Presence::Present {
        return None;
    }
    let all = [object].into_iter().chain(object.parts.values());
    let fields = all.map(|one| {
        // The parts have what is in a subcollection, in no order.
        let own = one.fields.iter();
        let own = own.filter(|(n, _)| !n.ends_with("Reference") && &***n != "profiles");
        let fields = own.map(|(n, s)| (n.to_string(), known(s)));
        (one.key.to_string(), fields.collect())
    });
    Some(fields.collect())
}

/// Checks that each value from before is there again.
fn same(before: &BTreeMap<String, Fields>, after: &BTreeMap<String, Fields>, what: &str) {
    for (part, fields) in before {
        for (field, state) in fields {
            assert_eq!(
                after[part].get(field),
                Some(state),
                "{what}: {part} {field}"
            );
        }
    }
    assert_eq!(after.len(), before.len(), "{what}");
}

fn goes_and_comes_back(fixture: &Fixture, driver: &str, kind: &str, name: &str, parts: usize) {
    let call = Call::new();
    let device = device(fixture, driver);
    let key = ObjectRef::new(kind, name);
    let what = format!("{kind} over {driver}");
    let before = seen(&device, &key).unwrap();
    assert_eq!(before.len(), parts + 1, "{what}: {before:#?}");

    let mut tx = device.transaction(None);
    tx.delete(&key);
    tx.load(&call).unwrap();
    let preview = tx.preview();
    assert_eq!(preview.blockers, [], "{what}");
    assert_eq!(preview.irreversible, [], "{what}");
    let removed = tx.commit(&call).unwrap();
    assert_eq!(seen(&device, &key), None, "{what}");
    assert!(removed.revert(&call).unwrap().is_committed(), "{what}");
    same(&before, &seen(&device, &key).unwrap(), &what);
}

#[test]
fn a_pool_comes_back_with_its_members() {
    for driver in ["rest", "tmsh"] {
        let members = [("/P/a:80", 1), ("/P/b:443", 7)];
        let fixture = Fixture::with_pool("/P/shop", &members);
        goes_and_comes_back(&fixture, driver, "ltm/pool", "/P/shop", 2);
    }
}

#[test]
fn a_virtual_server_comes_back_with_its_profiles() {
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        fixture.add_listener("/P/plain", "192.0.2.9:80");
        goes_and_comes_back(&fixture, driver, "ltm/virtual", "/P/plain", 1);

        fixture.add_listener("/P/web", "192.0.2.10:80");
        fixture.add_ltm_policy("/P/routes", &[]);
        fixture.protect_virtual("/P/web", "/P/routes");
        goes_and_comes_back(&fixture, driver, "ltm/virtual", "/P/web", 4);
    }
}

/// A revert undoes only what its own run did. A part that came later stops it,
/// and the part that BIG-IP added with the create does not.
#[test]
fn the_revert_of_a_create_stops_for_a_part_of_another_writer() {
    let call = Call::new();
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, driver);
        let create = |key: &ObjectRef, fields: &[(&str, Value)]| {
            let mut tx = device.transaction(None);
            let fields = fields.iter().map(|(n, v)| ((*n).to_owned(), v.clone()));
            tx.add(key, fields);
            tx.commit(&call).unwrap()
        };
        let pool = ObjectRef::new("ltm/pool", "/P/new");
        let listener = ObjectRef::new("ltm/virtual", "/P/web");
        let pool_run = create(&pool, &[]);
        let listener_run = create(
            &listener,
            &[
                ("destination", "/P/192.0.2.9:80".into()),
                ("ip-protocol", "tcp".into()),
            ],
        );
        assert_eq!(fixture.virtual_profiles("/P/web"), ["/Common/tcp"]);

        let mut other = device.transaction(None);
        let member = pool.clone().part("ltm/pool/members", "/P/other:80");
        other.add(&member, [("address".to_owned(), "192.0.2.7".into())]);
        other.commit(&call).unwrap();
        let stopped = pool_run.revert(&call).unwrap_err();
        let problem = stopped.problem();
        assert_eq!(problem.code, "bigip.preview.changed", "{driver}");
        assert!(problem.message.contains("/P/other:80"), "{problem:?}");
        assert!(fixture.state().pools.contains_key("/P/new"), "{driver}");

        assert!(
            listener_run.revert(&call).unwrap().is_committed(),
            "{driver}"
        );
        assert!(fixture.state().virtuals.is_empty(), "{driver}");

        let mut own = device.transaction(None);
        own.delete(&pool);
        assert!(own.commit(&call).unwrap().is_committed(), "{driver}");
        assert!(!fixture.state().pools.contains_key("/P/new"), "{driver}");
    }
}

/// A revert without a result keeps its run, so nothing goes twice. When the run ends
/// with the proof that nothing changed, the next revert is a new run.
#[test]
fn only_a_revert_with_a_known_result_gets_another_run() {
    let call = Call::new();
    for point in [Point::AfterSend, Point::AfterApply] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, "rest");
        let pool = ObjectRef::new("ltm/pool", "/P/new");
        let mut tx = device.transaction(None);
        tx.add(&pool, []);
        let made = tx.commit(&call).unwrap();
        fixture.fault_at("PATCH", "/mgmt/tm/transaction/", point);
        fixture.fault_at("GET", "/mgmt/tm/transaction/", Point::BeforeSend);
        let Error::InDoubt(doubt) = made.revert(&call).unwrap_err() else {
            panic!("{point:?}");
        };
        let doubt = doubt.run.to_string();
        let second = made.revert(&call).unwrap_err();
        let problem = second.problem();
        if point == Point::AfterApply {
            assert_eq!(problem.code, "bigip.request.reused");
            let text = format!("{doubt}, has no result yet");
            assert!(problem.message.contains(&text), "{problem:?}");
        } else {
            assert_eq!(problem.code, "bigip.commit.lost");
            let third = made.revert(&call).unwrap();
            assert!(third.is_committed());
            assert_ne!(third.run().id(), doubt);
        }
        assert!(!fixture.state().pools.contains_key("/P/new"));
    }
}

/// A revert that another writer stopped can run again when that change is gone. After
/// it committed, it does not.
#[test]
fn a_revert_that_another_writer_stopped_can_run_again() {
    let call = Call::new();
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, driver);
        let pool = ObjectRef::new("ltm/pool", "/P/new");
        let mut tx = device.transaction(None);
        tx.add(&pool, []);
        let made = tx.commit(&call).unwrap();

        let member = pool.clone().part("ltm/pool/members", "/P/other:80");
        for _ in 0..2 {
            let mut other = device.transaction(None);
            other.add(&member, [("address".to_owned(), "192.0.2.7".into())]);
            other.commit(&call).unwrap();
            for _ in 0..2 {
                let stopped = made.revert(&call).unwrap_err();
                let problem = stopped.problem();
                assert_eq!(problem.code, "bigip.preview.changed", "{driver}");
                assert!(problem.message.contains("/P/other:80"), "{problem:?}");
            }
            let mut other = device.transaction(None);
            other.delete(&member);
            other.commit(&call).unwrap();
        }
        let reverted = made.revert(&call).unwrap();
        assert!(reverted.is_committed(), "{driver}");
        assert!(!fixture.state().pools.contains_key("/P/new"), "{driver}");

        // The run was reverted, so the pool of another writer stays.
        let mut other = device.transaction(None);
        other.add(&pool, []);
        other.commit(&call).unwrap();
        let again = made.revert(&call).unwrap_err();
        assert_eq!(again.problem().code, "bigip.request.reused");
        let message = &again.problem().message;
        assert!(message.contains(reverted.run().id()), "{message}");
        assert!(fixture.state().pools.contains_key("/P/new"), "{driver}");
    }
}

/// Another object uses the pool, so the device refuses its delete. A new revert goes
/// to the device again.
#[test]
fn a_revert_that_the_device_refused_can_run_again() {
    const IN_USE: &str = "01070265:3: The Pool (/P/new) cannot be deleted because it is in use.";
    let call = Call::new();
    for (driver, method, path) in [
        ("rest", "PATCH", "/mgmt/tm/transaction/"),
        ("tmsh", "TMSH", "submit"),
    ] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, driver);
        let pool = ObjectRef::new("ltm/pool", "/P/new");
        let mut tx = device.transaction(None);
        tx.add(&pool, []);
        let made = tx.commit(&call).unwrap();
        for _ in 0..2 {
            fixture.fault_at(method, path, Point::Reply(400, IN_USE));
            let refused = made.revert(&call).unwrap_err();
            assert!(
                matches!(refused, Error::Refused(_)),
                "{driver}: {refused:?}"
            );
            assert!(fixture.state().pools.contains_key("/P/new"), "{driver}");
        }
        assert!(made.revert(&call).unwrap().is_committed(), "{driver}");
        assert!(!fixture.state().pools.contains_key("/P/new"), "{driver}");
    }
}

/// A profile of the lab as a GET gives it, and the persistence of a virtual server.
#[test]
fn the_lists_and_blocks_of_rest_come_back() {
    let mut http: serde_json::Value =
        serde_json::from_str(include_str!("data/http-profile.json")).unwrap();
    let plain = http.clone();
    http["fallbackHost"] = json!("http://fallback.example.test");
    http["fallbackStatusCodes"] = json!(["500", "503-504"]);
    http["responseHeadersPermitted"] = json!(["Server"]);
    http["encryptCookies"] = json!(["one", "two"]);
    http["explicitProxy"]["dnsResolver"] = json!("/P/res");
    http["explicitProxy"]["hostNames"] = json!(["a.example.test", "b.example.test"]);
    let call = Call::new();
    for (name, fields) in [("/P/plain", &plain), ("/P/full", &http)] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let kind = "ltm/profile/http";
        fixture.add_object(kind, name, fields);
        goes_and_comes_back(&fixture, "rest", kind, name, 0);
        let state = fixture.state();
        let back = &state.gtm[kind][name];
        for (field, value) in fields.as_object().unwrap() {
            if field.ends_with("Reference") || field == "appService" {
                continue;
            }
            // REST leaves out a text without a value.
            if value != "none" || back.get(field).is_some() {
                assert_eq!(back.get(field), Some(value), "{name}: {field}");
            }
        }
    }

    let fixture = Fixture::with_pool("/P/shop", &[]);
    fixture.add_listener("/P/web", "192.0.2.10:80");
    let persist = json!([{"name": "cookie", "partition": "Common", "tmDefault": "yes",
        "nameReference": {"link": "https://device/x"}}]);
    let mut state = fixture.state();
    let fields = state.virtual_fields.entry("/P/web".into()).or_default();
    fields.insert("persist".into(), persist);
    drop(state);
    let device = device(&fixture, "rest");
    let mut tx = device.transaction(None);
    tx.delete(&ObjectRef::new("ltm/virtual", "/P/web"));
    assert!(
        tx.commit(&call)
            .unwrap()
            .revert(&call)
            .unwrap()
            .is_committed()
    );
    assert_eq!(
        fixture.state().virtual_fields["/P/web"]["persist"],
        json!([{"name": "cookie", "partition": "Common", "tmDefault": "yes"}])
    );
}

/// What the preview says of the delete of an object. If it promises a way back,
/// the object goes and comes back.
fn promise(device: &Device, key: &ObjectRef) -> String {
    let call = Call::new();
    let mut tx = device.transaction(None);
    tx.delete(key);
    tx.load(&call).unwrap();
    let preview = tx.preview();
    if let Some(blocker) = preview.blockers.first() {
        return blocker.message.clone();
    }
    if let Some(why) = preview.irreversible.first() {
        return why.message.clone();
    }
    let before = seen(device, key).unwrap();
    let removed = tx.commit(&call).unwrap();
    assert_eq!(seen(device, key), None);
    assert!(removed.revert(&call).unwrap().is_committed());
    same(&before, &seen(device, key).unwrap(), &key.to_string());
    "comes back".into()
}

/// With the public records alone, a delete is refused, or it promises a way
/// back and keeps it, or the preview says that there is none.
#[test]
fn a_delete_promises_only_what_the_public_records_allow() {
    let entry = json!([{"name": "rsa", "cert": "/P/a.crt", "key": "/P/a.key"}]);
    let client = |more: serde_json::Value| {
        let mut fields = json!({"appService": "none", "inheritCertkeychain": "true",
            "inheritCaCertkeychain": "true", "proxyCaCert": "none", "proxyCaKey": "none",
            "tmOptions": "{ dont-insert-empty-fragments no-tlsv1.3 }",
            "certExtensionIncludes": ["basic-constraints", "subject-alternative-name"],
            "helloExtensionIncludes": []});
        let more = more.as_object().unwrap().clone();
        fields.as_object_mut().unwrap().extend(more);
        fields
    };
    let ssl = "ltm/profile/client-ssl";
    let objects = [
        (ssl, "/P/default", client(json!({}))),
        (ssl, "/P/none", client(json!({"tmOptions": "none"}))),
        (
            ssl,
            "/P/empty",
            client(json!({"certExtensionIncludes": []})),
        ),
        (
            ssl,
            "/P/hello",
            client(json!({"helloExtensionIncludes": ["one"]})),
        ),
        (
            ssl,
            "/P/owned",
            client(json!({"appService": "/P/app.app/app"})),
        ),
        (
            "ltm/profile/server-ssl",
            "/P/own",
            json!({"appService": "none", "tmOptions": "none",
                "c3dCertExtensionIncludes": ["basic-constraints", "key-usage"]}),
        ),
        ("ltm/node", "/P/own", json!({"address": "192.0.2.7"})),
        (
            "ltm/profile/client-ssl",
            "/P/own",
            json!({"inheritCertkeychain": "true"}),
        ),
        (
            "ltm/profile/client-ssl",
            "/P/entry",
            json!({"inheritCertkeychain": "false", "certKeyChain": entry}),
        ),
        ("ltm/profile/http", "/P/own", json!({})),
        (
            "ltm/profile/http",
            "/P/quote",
            json!({"explicitProxy": {"badRequestMessage": "say \"no\""}}),
        ),
        ("gtm/pool/a", "/P/own", json!({})),
        ("gtm/wideip/a", "/P/own", json!({})),
    ];
    let (back, none) = ("comes back", "no capability record for delete");
    let owned = "belongs to application service /P/app.app/app";
    let quote = "no lab result shows that BIG-IP keeps a double quote";
    for (kind, name, rest, tmsh) in [
        ("ltm/pool", "/P/shop", back, Some(back)),
        ("ltm/virtual", "/P/web", back, Some(back)),
        ("ltm/node", "/P/own", back, Some(back)),
        ("ltm/profile/client-ssl", "/P/own", back, Some(back)),
        ("ltm/profile/client-ssl", "/P/entry", back, Some(back)),
        (ssl, "/P/default", back, Some(back)),
        (ssl, "/P/none", back, Some(back)),
        (ssl, "/P/empty", back, Some(back)),
        (ssl, "/P/hello", "a create cannot give back", None),
        (ssl, "/P/owned", owned, Some(owned)),
        ("ltm/profile/server-ssl", "/P/own", back, Some(back)),
        // The commit of the revert would refuse the quote.
        ("ltm/profile/http", "/P/quote", quote, None),
        // The fixture has no tmsh for these.
        ("ltm/profile/http", "/P/own", back, None),
        ("gtm/pool/a", "/P/own", none, None),
        ("gtm/wideip/a", "/P/own", none, None),
        ("ltm/data-group/internal", "/P/own", back, Some(back)),
    ] {
        for (driver, expected) in [("rest", Some(rest)), ("tmsh", tmsh)] {
            let Some(expected) = expected else {
                continue;
            };
            let fixture = Fixture::with_pool("/P/shop", &[("/P/a:80", 1)]);
            fixture.add_listener("/P/web", "192.0.2.10:80");
            let mut state = fixture.state();
            let records = [("k".to_owned(), "v".to_owned())];
            let groups = [("/P/own".to_owned(), (records.into(), 5))];
            state.data_groups = groups.into();
            drop(state);
            for (kind, name, fields) in &objects {
                fixture.add_object(kind, name, fields);
            }
            let found = promise(&device(&fixture, driver), &ObjectRef::new(kind, name));
            assert!(found.contains(expected), "{kind} over {driver}: {found}");
        }
    }
}

/// REST writes `/Common/none` for a node or a member without a monitor. A create
/// without the field takes `default`, which is another setting.
#[test]
fn no_monitor_on_a_node_or_a_member_comes_back() {
    let call = Call::new();
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[("/P/a:80", 1), ("/P/b:80", 1)]);
        fixture.add_object(
            "ltm/node",
            "/P/none",
            &json!({"address": "192.0.2.7", "monitor": "none"}),
        );
        fixture.add_object("ltm/node", "/P/own", &json!({"address": "192.0.2.8"}));
        {
            let mut state = fixture.state();
            let members = &mut state.pools.get_mut("/P/shop").unwrap().members;
            for (name, monitor) in [("/P/a:80", "/Common/none"), ("/P/b:80", "default")] {
                let other = &mut members.get_mut(name).unwrap().other;
                other.insert("monitor".into(), json!(monitor));
            }
        }
        let device = device(&fixture, driver);
        let pool = ObjectRef::new("ltm/pool", "/P/shop");
        let node = |name| ObjectRef::new("ltm/node", name);
        let member = |name| pool.clone().part("ltm/pool/members", name);
        let shown = |key: &ObjectRef| {
            let state = fixture.state();
            let name = key.name.as_deref().unwrap();
            let object = match &key.parent {
                Some(_) => json!(state.pools["/P/shop"].members[name].other),
                None => state.gtm["ltm/node"][name].clone(),
            };
            object["monitor"].as_str().unwrap_or("absent").to_owned()
        };
        for key in [node("/P/none"), member("/P/a:80")] {
            let mut tx = device.transaction(None);
            tx.delete(&key);
            let removed = tx.commit(&call).unwrap();
            assert!(removed.revert(&call).unwrap().is_committed());
            assert_eq!(shown(&key), "/Common/none", "{driver}: {key}");
        }
        for key in [node("/P/new"), member("/P/c:80")] {
            let mut tx = device.transaction(None);
            let fields = [("address", "192.0.2.9"), ("monitor", "none")];
            tx.add(&key, fields.map(|(n, v)| (n.to_owned(), v.into())));
            let created = tx.commit(&call).unwrap();
            assert_eq!(shown(&key), "/Common/none", "{driver}: {key}");
            assert!(created.revert(&call).unwrap().is_committed());
            assert_eq!(seen(&device, &key), None, "{driver}: {key}");
        }
        // No public record has a change of a node over tmsh.
        let changed = [member("/P/b:80"), node("/P/own")];
        for key in changed
            .into_iter()
            .take(if driver == "rest" { 2 } else { 1 })
        {
            let set = |monitor: &str| {
                let mut tx = device.transaction(None);
                tx.set(&key, &["monitor"], monitor.into());
                tx.load(&call).unwrap();
                tx
            };
            assert!(set("default").preview().units.is_empty(), "{driver}: {key}");
            let cleared = set("none").commit(&call).unwrap();
            assert_eq!(shown(&key), "/Common/none", "{driver}: {key}");
            assert!(set("none").preview().units.is_empty(), "{driver}: {key}");
            assert!(cleared.revert(&call).unwrap().is_committed());
            assert_eq!(shown(&key), "default", "{driver}: {key}");
        }
    }
}

/// BIG-IP takes the options of an SSL profile as a list, gives them as one text,
/// and sorts them.
#[test]
fn a_list_of_a_profile_is_the_same_in_another_order_and_goes_back() {
    let call = Call::new();
    for (kind, field, rest, listed) in [
        (
            "ltm/profile/client-ssl",
            "options",
            "tmOptions",
            "{ no-ssl no-tlsv1 }",
        ),
        (
            "ltm/profile/server-ssl",
            "options",
            "tmOptions",
            "{ no-ssl no-tlsv1 }",
        ),
        ("ltm/profile/http", "encrypt-cookies", "encryptCookies", ""),
    ] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, "rest");
        let key = ObjectRef::new(kind, "/P/one");
        let list = |names: &[&str]| Value::List(names.iter().map(|n| Value::from(*n)).collect());
        let mut tx = device.transaction(None);
        tx.add(&key, [(field.to_owned(), list(&["no-tlsv1", "no-ssl"]))]);
        let made = tx.commit(&call).unwrap();
        assert!(made.is_committed(), "{kind}");

        let set = |value: Value| {
            let mut tx = device.transaction(None);
            tx.set(&key, &[field], value);
            tx.load(&call).unwrap();
            tx
        };
        let again = set(list(&["no-ssl", "no-tlsv1"])).preview();
        assert_eq!(again.blockers, [], "{kind}");
        assert_eq!(again.units.len(), 0, "{kind}");
        if !listed.is_empty() {
            assert_eq!(set(listed.into()).preview().units.len(), 0, "{kind}");
            let changed = set(list(&["no-tlsv1.3"])).commit(&call).unwrap();
            let stored = || fixture.state().gtm[kind]["/P/one"][rest].clone();
            assert_eq!(stored(), "{ no-tlsv1.3 }", "{kind}");
            assert!(changed.revert(&call).unwrap().is_committed(), "{kind}");
            assert_eq!(stored(), listed, "{kind}");
        }
        assert!(made.revert(&call).unwrap().is_committed(), "{kind}");
        assert!(fixture.state().gtm[kind].is_empty(), "{kind}");
    }
}

/// BIG-IP can write the name of an entry in another form (WB-097), and another
/// writer can remove one. The revert puts back the rest and names each of them.
#[test]
fn a_revert_names_what_the_run_made_and_what_is_gone() {
    let call = Call::new();
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[("/P/a:80", 1)]);
        let device = device(&fixture, driver);
        let pool = |name| ObjectRef::new("ltm/pool", name);
        let member = |owner: &ObjectRef, name| owner.clone().part("ltm/pool/members", name);
        let commit = |edits: &dyn Fn(&mut Transaction)| {
            let mut tx = device.transaction(None);
            edits(&mut tx);
            tx.commit(&call).unwrap()
        };
        let address = || [("address".to_owned(), "192.0.2.7".into())];
        let revert = |made: &CommitOutcome| {
            let reverted = made.revert(&call).unwrap();
            let status = reverted.run().status().unwrap();
            (reverted.is_committed(), status.state, status.cause)
        };
        let shop = pool("/P/shop");
        let names = || -> Vec<String> {
            let state = fixture.state();
            state.pools["/P/shop"].members.keys().cloned().collect()
        };
        let add = |tx: &mut Transaction| {
            for name in ["/P/b:80", "/P/c:80", "/P/d:80"] {
                tx.add(&member(&shop, name), address());
            }
        };

        let made = commit(&add);
        assert_eq!(revert(&made), (true, "committed".into(), None), "{driver}");
        assert_eq!(names(), ["/P/a:80"], "{driver}");

        let made = commit(&add);
        {
            let mut state = fixture.state();
            let members = &mut state.pools.get_mut("/P/shop").unwrap().members;
            let renamed = members.remove("/P/b:80").unwrap();
            members.insert("/P/b.new:80".into(), renamed);
            members.remove("/P/c:80");
        }
        let (committed, state, cause) = revert(&made);
        let cause = cause.unwrap();
        assert!(committed && state == "committed", "{driver}");
        assert_eq!(cause.code, "bigip.revert.gone");
        for (name, named) in [("/P/b:80", true), ("/P/c:80", true), ("/P/d:80", false)] {
            assert_eq!(cause.message.contains(name), named, "{driver}: {cause}");
        }
        assert_eq!(names(), ["/P/a:80", "/P/b.new:80"], "{driver}");

        // An object stands for its entries, and a revert with nothing left to do
        // says so too.
        let new = pool("/P/new");
        let made = commit(&|tx: &mut Transaction| {
            tx.add(&new, []);
            tx.add(&member(&new, "/P/e:80"), address());
        });
        commit(&|tx: &mut Transaction| tx.delete(&new));
        let (committed, state, cause) = revert(&made);
        let cause = cause.unwrap();
        assert!(!committed && state == "satisfied", "{driver}");
        assert!(cause.message.contains("ltm pool /P/new,"), "{cause}");
        assert!(!cause.message.contains("/P/e:80"), "{cause}");
    }
}

/// A new delete needs proof that its target is present. The same request ID
/// can still return the outcome of the delete that it recorded before.
#[test]
fn a_new_delete_of_an_absent_object_or_entry_is_refused() {
    let call = Call::new();
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[("/P/a:80", 1), ("/P/b:80", 2)]);
        let device = device(&fixture, driver);
        let pool = ObjectRef::new("ltm/pool", "/P/shop");
        let absent = [
            ObjectRef::new("ltm/pool", "/P/missing"),
            pool.clone().part("ltm/pool/members", "/P/missing:80"),
        ];
        for key in absent {
            let mut tx = device.transaction(None);
            tx.delete(&key);
            tx.load(&call).unwrap();
            let preview = tx.preview();
            assert_eq!(preview.blockers.len(), 1, "{driver}: {key}");
            assert_eq!(preview.blockers[0].code, "bigip.preview.absent");
            assert_eq!(preview.blockers[0].class, bigip_control::Class::NotFound);
            assert_eq!(preview.units, []);
            let mut restored = device.restore(&tx.stored()).unwrap();
            assert_eq!(
                restored.commit(&call).unwrap_err().problem().code,
                "bigip.preview.absent"
            );
            assert_eq!(
                tx.commit(&call).unwrap_err().problem().code,
                "bigip.preview.absent"
            );
            assert_eq!(fixture.state().commits, 0);
        }
        let member = pool.clone().part("ltm/pool/members", "/P/b:80");
        let mut mixed = device.transaction(None);
        mixed.delete(&member);
        mixed.delete(&pool.part("ltm/pool/members", "/P/missing:80"));
        assert_eq!(
            mixed.commit(&call).unwrap_err().problem().code,
            "bigip.preview.absent"
        );
        assert_eq!(fixture.state().commits, 0);
        let request = "remove-b";
        let mut tx = device.transaction(Some(request));
        tx.delete(&member);
        let outcome = tx.commit(&call).unwrap();
        assert!(outcome.is_committed());
        let commits = fixture.state().commits;
        let mut again = device.transaction(Some(request));
        again.delete(&member);
        again.load(&call).unwrap();
        assert_eq!(again.preview().blockers, []);
        let recovered = again.commit(&call).unwrap();
        assert_eq!(recovered.run().id(), outcome.run().id());
        assert_eq!(fixture.state().commits, commits);
        let mut new_request = device.transaction(None);
        new_request.delete(&member);
        assert_eq!(
            new_request.commit(&call).unwrap_err().problem().code,
            "bigip.preview.absent"
        );
        assert_eq!(fixture.state().commits, commits);
    }
}

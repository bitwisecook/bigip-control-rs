// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A delete that names only the object, and the revert that gives it back with
//! its parts (WB-086).

use std::collections::BTreeMap;

use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, ObjectRef, Read};
use bigip_object::{FieldState, Presence, Value};
use bigip_transport_fixture::Device as Fixture;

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
        let fields = one.fields.iter().map(|(n, s)| (n.to_string(), known(s)));
        (one.key.to_string(), fields.collect())
    });
    Some(fields.collect())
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
    let after = seen(&device, &key).unwrap();
    for (part, fields) in &before {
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

        // The lab has not tested the create with a policy, so no revert is
        // promised.
        fixture.add_listener("/P/web", "192.0.2.10:80");
        fixture.protect_virtual("/P/web", "/P/routes");
        let mut tx = device(&fixture, driver).transaction(None);
        tx.delete(&ObjectRef::new("ltm/virtual", "/P/web"));
        tx.load(&Call::new()).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.blockers, [], "{driver}");
        let [why] = &preview.irreversible[..] else {
            panic!("{driver}: {:?}", preview.irreversible)
        };
        assert!(
            why.message.contains("add-part of ltm/virtual/policies"),
            "{why:?}"
        );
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

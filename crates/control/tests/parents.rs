// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The values that a profile or a monitor has from its parent (WB-092).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, ObjectRef, Problem};
use bigip_object::Value;
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport_fixture::Device as Fixture;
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

/// A program that asks for `none` does not get the value of the parent.
#[test]
fn an_explicit_none_is_sent_in_a_create() {
    let call = Call::new();
    for (driver, kind, field, sent) in [
        (
            "rest",
            "ltm/profile/http",
            "fallback-host",
            r#""fallbackHost":"none""#,
        ),
        (
            "rest",
            "ltm/profile/http",
            "header-insert",
            r#""headerInsert":"none""#,
        ),
        (
            "rest",
            "ltm/profile/client-ssl",
            "options",
            r#""tmOptions":"none""#,
        ),
        ("tmsh", "ltm/profile/client-ssl", "options", "options none"),
        (
            "tmsh",
            "ltm/profile/client-ssl",
            "description",
            "description none",
        ),
        ("rest", "ltm/monitor/http", "recv", r#""recv":"none""#),
    ] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, driver);
        let mut tx = device.transaction(None);
        let key = ObjectRef::new(kind, "/P/own");
        tx.add(&key, [(field.to_owned(), Value::from("none"))]);
        tx.load(&call).unwrap();
        let preview = tx.preview();
        let what = format!("{kind} {field} over {driver}");
        assert_eq!(preview.blockers, [], "{what}");
        let native = &preview.units[0].native;
        assert!(native.contains(sent), "{what}: {native}");
        let commit = tx.commit(&call);
        assert!(
            commit
                .as_ref()
                .is_ok_and(bigip_control::blocking::CommitOutcome::is_committed),
            "{what}: {commit:?}"
        );
    }
}

/// The fixture, with the reads of `/P/base` counted.
struct Counted(Fixture, Arc<AtomicUsize>);

impl HttpExchange for Counted {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if request.path.contains("~P~base") {
            self.1.fetch_add(1, SeqCst);
        }
        self.0.exchange(call, request)
    }
}

/// The warnings of the delete of these profiles.
fn warnings(device: &Device, names: &[&str]) -> Vec<String> {
    let mut tx = device.transaction(None);
    for name in names {
        tx.delete(&ObjectRef::new("ltm/profile/http", name));
    }
    tx.load(&Call::new()).unwrap();
    let preview = tx.preview();
    assert!(preview.is_ready(), "{:?}", preview.blockers);
    assert_eq!(preview.irreversible, []);
    assert!(
        preview
            .warnings
            .iter()
            .all(|one| one.code == "bigip.preview.inherited")
    );
    let texts = preview.warnings.iter().map(|one| one.message.clone());
    texts.collect()
}

/// The lab saw that a value of a profile that a write gives does not follow the
/// parent again, also when it is the old one.
#[test]
fn a_change_warns_that_a_revert_ends_what_a_profile_follows() {
    let call = Call::new();
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, driver);
        let base = ObjectRef::new("ltm/profile/client-ssl", "/P/base");
        let child = ObjectRef::new("ltm/profile/client-ssl", "/P/tls");
        let mut tx = device.transaction(None);
        tx.add(&base, [("alert-timeout".to_owned(), "20".into())]);
        assert!(tx.commit(&call).unwrap().is_committed());
        let mut tx = device.transaction(None);
        tx.add(
            &child,
            [
                ("alert-timeout".to_owned(), "20".into()),
                ("defaults-from".to_owned(), "/P/base".into()),
            ],
        );
        assert!(tx.commit(&call).unwrap().is_committed());

        let warnings = |field: &str| {
            let mut tx = device.transaction(None);
            tx.set(&child, &[field], "30".into());
            tx.load(&call).unwrap();
            let texts = tx.preview().warnings.into_iter().map(|one| one.message);
            texts
                .filter(|text| text.contains("an own one"))
                .collect::<Vec<_>>()
        };
        let found = warnings("alert-timeout");
        assert_eq!(found.len(), 1, "{driver}: {found:?}");
        let text = "the old value of alert-timeout an own one";
        assert!(found[0].contains(text), "{found:?}");
        assert_eq!(warnings("description"), [""; 0], "{driver}");

        // Another value than that of the parent is an own one already.
        let own = json!({"alertTimeout": "40", "defaultsFrom": "/P/base"});
        fixture.add_object("ltm/profile/client-ssl", "/P/tls", &own);
        assert_eq!(warnings("alert-timeout"), [""; 0], "{driver}");
    }
}

#[test]
fn a_delete_warns_of_each_value_that_the_parent_would_give() {
    let kind = "ltm/profile/http";
    let fixture = Fixture::with_pool("/P/shop", &[]);
    let mut base: serde_json::Value =
        serde_json::from_str(include_str!("data/http-profile.json")).unwrap();
    base["defaultsFrom"] = json!("/P/base");
    fixture.add_object(kind, "/P/web", &base);
    fixture.add_object(kind, "/P/api", &base);
    base["defaultsFrom"] = json!("/Common/http");
    fixture.add_object(kind, "/P/base", &base);
    base["defaultsFrom"] = json!("none");
    fixture.add_object(kind, "/Common/http", &base);
    base["defaultsFrom"] = json!("/Common/http");
    let reads = Arc::new(AtomicUsize::new(0));
    let rest = Connection::exchange(Counted(fixture.clone(), Arc::clone(&reads)));
    let device = Adaptor::open([("east-a", RestDriver::new(rest))], Providers::in_memory())
        .unwrap()
        .device("east-a")
        .unwrap();
    // The parent also has `none`.
    assert_eq!(warnings(&device, &["/P/web"]), [""; 0]);

    base["fallbackHost"] = json!("http://fallback.example.test");
    base["headerInsert"] = json!("X-New: 1");
    base["description"] = json!("only of the parent");
    // Options that the catalogue does not describe.
    base["newOption"] = json!("one");
    base["otherOption"] = json!("two");
    fixture.add_object(kind, "/P/base", &base);
    let one = |name: &str| {
        let text = |field: &str, value: &str| {
            format!(
                "a revert of the delete of ltm profile http {name} leaves {field} out, so it gets \
                 the value of the parent ltm profile http /P/base: {value}"
            )
        };
        [text("newOption", "one"), text("otherOption", "two")]
    };
    assert_eq!(warnings(&device, &["/P/web"]), one("/P/web"));
    reads.store(0, SeqCst);
    let sorted = |names: &[&str]| {
        let mut found = warnings(&device, names);
        found.sort();
        found
    };
    let both = [one("/P/api"), one("/P/web")].concat();
    assert_eq!(sorted(&["/P/web", "/P/api"]), both);
    // Each load reads an object two times, to see that it does not change.
    assert_eq!(reads.swap(0, SeqCst), 2);

    // The same change deletes the parent, and the revert gives it back first.
    assert_eq!(sorted(&["/P/web", "/P/base"]), one("/P/web"));
    // One more read asks for the own fields of the parent.
    assert_eq!(reads.load(SeqCst), 3);

    // A parent that the read does not find.
    fixture.state().gtm.get_mut(kind).unwrap().remove("/P/base");
    let found = warnings(&device, &["/P/web"]);
    assert!(
        matches!(&found[..], [one, other] if one.contains("its parent is not known")
            && other.contains("makes each value an own one")),
        "{found:?}"
    );
}

/// A profile without a value keeps that when its parent has one.
#[test]
fn a_revert_sends_none_for_a_field_that_takes_it() {
    let call = Call::new();
    let kind = "ltm/profile/http";
    let key = ObjectRef::new(kind, "/P/web");
    let fixture = Fixture::with_pool("/P/shop", &[]);
    let mut fields: serde_json::Value =
        serde_json::from_str(include_str!("data/http-profile.json")).unwrap();
    fields["defaultsFrom"] = json!("/P/base");
    fixture.add_object(kind, "/P/web", &fields);
    fields["fallbackHost"] = json!("http://fallback.example.test");
    fixture.add_object(kind, "/P/base", &fields);
    let device = device(&fixture, "rest");
    assert_eq!(warnings(&device, &["/P/web"]), [""; 0]);
    let mut tx = device.transaction(None);
    tx.delete(&key);
    let removed = tx.commit(&call).unwrap();
    // The fixture gives no values of a parent, so what it stores is what came.
    assert!(removed.revert(&call).unwrap().is_committed());
    let state = fixture.state();
    for field in ["fallbackHost", "headerInsert", "viaHostName"] {
        assert_eq!(state.gtm[kind]["/P/web"][field], "none", "{field}");
    }
}

/// The lab saw that a read without the default properties leaves out what a
/// profile follows, over REST and tmsh.
#[test]
fn the_revert_of_a_delete_writes_only_the_own_values() {
    let call = Call::new();
    let kind = "ltm/profile/client-ssl";
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, driver);
        fixture.add_object(kind, "/P/base", &json!({"alertTimeout": "20"}));
        // An own value that is the same as that of the parent, and one that the
        // list of the device lacks and that is not the same.
        let child = json!({"alertTimeout": "20", "cacheSize": 7, "defaultsFrom": "/P/base"});
        fixture.add_object(kind, "/P/tls", &child);
        let own = vec!["alertTimeout".to_owned()];
        fixture.state().own.insert("/P/tls".into(), own);

        let mut tx = device.transaction(None);
        tx.delete(&ObjectRef::new(kind, "/P/tls"));
        tx.load(&call).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.blockers, [], "{driver}");
        assert_eq!(preview.irreversible, [], "{driver}");
        assert_eq!(preview.warnings, [], "{driver}");
        let back = format!("{:?}", preview.inverse());
        for (field, is_sent) in [
            ("defaults-from", true),
            ("alert-timeout", true),
            ("cache-size", true),
            ("cache-timeout", false),
            ("ciphers", false),
        ] {
            let field = format!("\"{field}\"");
            assert_eq!(back.contains(&field), is_sent, "{driver} {field}: {back}");
        }
        let before = fixture.state().gtm[kind]["/P/tls"].clone();
        let gone = tx.commit(&call).unwrap();
        assert!(gone.is_committed(), "{driver}");
        assert!(gone.revert(&call).unwrap().is_committed(), "{driver}");
        let after = fixture.state().gtm[kind]["/P/tls"].clone();
        for field in ["alertTimeout", "cacheSize", "defaultsFrom"] {
            assert_eq!(after[field], before[field], "{driver} {field}");
        }
    }
}

/// One member of a nested block changes, the other ones stay, and the revert
/// gives the old value back.
#[test]
fn a_member_of_a_block_changes_and_goes_back() {
    let call = Call::new();
    for driver in ["rest", "tmsh"] {
        let fixture = Fixture::with_pool("/P/shop", &[]);
        let device = device(&fixture, driver);
        let hsts = json!({"mode": "enabled", "maximumAge": 100, "includeSubdomains": "enabled",
            "preload": "enabled"});
        for (name, parent) in [("/P/base", "/Common/http"), ("/P/web", "/P/base")] {
            let fields = json!({"defaultsFrom": parent, "hsts": hsts});
            fixture.add_object("ltm/profile/http", name, &fields);
        }
        let web = ObjectRef::new("ltm/profile/http", "/P/web");
        let members = || {
            let view = device.load(&call, std::slice::from_ref(&web)).unwrap();
            let [block] = &view.observation(&web).unwrap().blocks["hsts"][..] else {
                panic!("one block")
            };
            let names = ["include-subdomains", "maximum-age", "mode", "preload"];
            names.map(|name| block.field(name).value().unwrap().to_string())
        };
        assert_eq!(members(), ["enabled", "100", "enabled", "enabled"]);

        let mut tx = device.transaction(None);
        tx.set(&web, &["hsts", "maximum-age"], Value::Integer(200));
        tx.load(&call).unwrap();
        let preview = tx.preview();
        assert_eq!(preview.blockers, [], "{driver}");
        assert_eq!(preview.irreversible, [], "{driver}");
        let [warning] = &preview.warnings[..] else {
            panic!("{driver}: {:?}", preview.warnings)
        };
        let text = "the old value of hsts.maximum-age an own one";
        assert!(warning.message.contains(text), "{}", warning.message);
        let changed = tx.commit(&call).unwrap();
        assert!(changed.is_committed(), "{driver}: {changed:?}");
        assert_eq!(members(), ["enabled", "200", "enabled", "enabled"]);
        assert!(changed.revert(&call).unwrap().is_committed(), "{driver}");
        assert_eq!(members(), ["enabled", "100", "enabled", "enabled"]);

        // No lab run shows a change of the whole block, or of another one.
        for path in [&["hsts"][..], &["enforcement", "max-requests"]] {
            let mut tx = device.transaction(None);
            tx.set(&web, path, "1".into());
            tx.load(&call).unwrap();
            assert!(!tx.preview().is_ready(), "{driver} {path:?}");
        }
    }
}

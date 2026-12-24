// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The values that a profile or a monitor has from its parent (WB-092).

use bigip_control::blocking::{Adaptor, Device, Providers};
use bigip_control::driver::rest::RestDriver;
use bigip_control::driver::tmsh::TmshDriver;
use bigip_control::transport::Connection;
use bigip_control::{Call, ObjectRef};
use bigip_object::Value;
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
            commit.as_ref().is_ok_and(|run| run.is_committed()),
            "{what}: {commit:?}"
        );
    }
}

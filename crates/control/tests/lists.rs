// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Fields that hold a list, over the generated types only.

use bigip_control::blocking::{Adaptor, Driver, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::model::{self, OrKeyword, ltm, sys};
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, Read, View};

const SAVED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/lists.scf");

fn loaded(kind: &str) -> Result<View, Error> {
    let driver = ArchiveDriver::new(Connection::file(SAVED));
    let driver = Driver::archive(&driver, Some(Format::Scf), None);
    let device = Adaptor::open([("backup", driver)], Providers::in_memory())?.device("backup")?;
    device.load(&Call::new(), Read::kind(kind))
}

#[test]
fn an_empty_list_is_not_a_field_that_is_not_set() -> Result<(), Error> {
    let view = loaded(ltm::ProfileHttp::KIND)?;
    let profiles = model::all::<ltm::ProfileHttp>(&view)?;
    for (name, words) in [
        ("two-words", &["session", "basket"][..]),
        ("one-word", &["session"]),
        ("no-word", &[]),
    ] {
        let found = profiles[format!("/Common/{name}").as_str()].encrypt_cookies()?;
        assert_eq!(found.expect("a list"), words, "{name}");
    }
    Ok(())
}

#[test]
fn a_monitor_has_the_address_and_the_port_of_its_probes() -> Result<(), Error> {
    let view = loaded(ltm::MonitorTcp::KIND)?;
    let own = model::all::<ltm::MonitorTcp>(&view)?["/Common/own-port"].destination()?;
    assert_eq!(own, Some(model::ProbeTarget::new(None, Some(8080))));
    let view = loaded(ltm::MonitorHttps::KIND)?;
    let six = model::all::<ltm::MonitorHttps>(&view)?["/Common/six"].destination()?;
    let six = six.expect("a destination");
    assert_eq!(
        (six.port, &*six.to_string()),
        (Some(443), "2001:db8::5.443")
    );
    let view = loaded(ltm::MonitorIcmp::KIND)?;
    let one = model::all::<ltm::MonitorIcmp>(&view)?["/Common/one-host"].destination()?;
    let host = "192.0.2.5".parse().expect("an address");
    assert_eq!(one, Some(model::ProbeTarget::host(Some(host))));
    Ok(())
}

#[test]
fn an_item_has_its_type_or_stays_text() -> Result<(), Error> {
    let view = loaded(ltm::ProfileHttp2::KIND)?;
    let profile = model::all::<ltm::ProfileHttp2>(&view)?["/Common/modes"];
    let modes = profile.activation_modes()?.expect("a list");
    assert_eq!(modes[0], ltm::ProfileHttp2ActivationModes::Alpn);
    assert_eq!(modes[1].as_str(), "h3");
    let view = loaded(sys::Sshd::KIND)?;
    let settings = model::all::<sys::Sshd>(&view)?;
    let allow = settings[""].allow()?.expect("a list");
    let text = |item: &OrKeyword<'_, model::Network>| match item {
        OrKeyword::Value(network) => format!("network {network}"),
        OrKeyword::Keyword(word) => format!("word {word}"),
    };
    let allow: Vec<_> = allow.iter().map(text).collect();
    assert_eq!(
        allow,
        ["network 10.0.0.0/8", "network 192.0.2.5", "word ALL"]
    );
    Ok(())
}

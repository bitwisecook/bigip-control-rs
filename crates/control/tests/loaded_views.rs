// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The facts that a loaded view gives from each source: an SCF, a UCS, a
//! `QKView` and REST.

use bigip_control::blocking::{self, Driver, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::driver::rest::RestDriver;
use bigip_control::model::{self, cli, gtm, ltm};
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, ObjectRef, View};
use bigip_transport_fixture::{Device, gtm::object};
use serde_json::{Value as Json, json};

const RULE: &str = "when HTTP_REQUEST {\n    pool /P/checkout\n}";
const DNS_RULE: &str = "when DNS_REQUEST {\n    host 192.0.2.1\n}";
const SCRIPT: &str = "proc script::run {} {\n    puts done\n}";

fn device(driver: impl Into<Driver>) -> blocking::Device {
    blocking::Adaptor::open([("edge", driver.into())], Providers::in_memory())
        .unwrap()
        .device("edge")
        .unwrap()
}

fn tar_gzip(path: &str, text: &str) -> Vec<u8> {
    use flate2::{Compression, write::GzEncoder};
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o600);
    header.set_size(text.len() as u64);
    header.set_cksum();
    tar.append_data(&mut header, path, text.as_bytes()).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

fn archive(format: Format, text: &str, keys: &[ObjectRef]) -> View {
    let bytes = match format {
        Format::Scf => text.as_bytes().to_vec(),
        _ => tar_gzip("config/bigip.conf", text),
    };
    let driver = ArchiveDriver::new(Connection::bytes("archive", bytes));
    device(Driver::archive(&driver, Some(format), None))
        .load(&Call::new(), keys)
        .unwrap()
}

/// The same objects from each archive format.
fn archives(text: &str, keys: &[ObjectRef]) -> Vec<(Format, View)> {
    [Format::Scf, Format::Ucs, Format::Qkview]
        .map(|format| (format, archive(format, text, keys)))
        .into()
}

fn rest(objects: &[(&str, &str, Json)]) -> (Device, blocking::Device) {
    let fixture = Device::with_pool("/P/checkout", &[]);
    for (kind, name, fields) in objects {
        fixture
            .state()
            .gtm
            .entry((*kind).into())
            .or_default()
            .insert((*name).into(), object(kind, name, 100, fields));
    }
    let driver = RestDriver::new(Connection::exchange(fixture.clone()));
    (fixture, device(driver))
}

#[test]
fn the_typed_source_of_a_rule_is_the_source_that_each_driver_gives() -> Result<(), Error> {
    let rule = ObjectRef::new("ltm/rule", "/P/web");
    let dns_rule = ObjectRef::new("gtm/rule", "/P/dns");
    let script = ObjectRef::new("cli/script", "/P/drain");
    let text = format!(
        "ltm rule /P/web {{\n{RULE}\n}}\ngtm rule /P/dns {{\n{DNS_RULE}\n}}\ncli script /P/drain {{\n{SCRIPT}\n}}\n"
    );
    for (format, view) in archives(&text, &[rule.clone(), dns_rule.clone(), script.clone()]) {
        let web: ltm::Rule = model::get(&view, &rule)?;
        assert_eq!(web.definition()?.as_deref(), Some(RULE), "{format:?}");
        let dns: gtm::Rule = model::get(&view, &dns_rule)?;
        assert_eq!(dns.definition()?.as_deref(), Some(DNS_RULE), "{format:?}");
        let drain: cli::Script = model::get(&view, &script)?;
        assert_eq!(drain.definition()?.as_deref(), Some(SCRIPT), "{format:?}");
    }
    let (_, device) = rest(&[
        ("ltm/rule", "/P/web", json!({"apiAnonymous": RULE})),
        ("gtm/rule", "/P/dns", json!({"apiAnonymous": DNS_RULE})),
    ]);
    let view = device.load(&Call::new(), &[rule.clone(), dns_rule.clone()])?;
    let web: ltm::Rule = model::get(&view, &rule)?;
    assert_eq!(web.definition()?.as_deref(), Some(RULE));
    let dns: gtm::Rule = model::get(&view, &dns_rule)?;
    assert_eq!(dns.definition()?.as_deref(), Some(DNS_RULE));
    Ok(())
}

#[test]
fn a_typed_edit_of_a_rule_changes_its_source() -> Result<(), Error> {
    let rule = ObjectRef::new("ltm/rule", "/P/web");
    let (fixture, device) = rest(&[("ltm/rule", "/P/web", json!({"apiAnonymous": RULE}))]);
    let changed = RULE.replace("checkout", "spare");
    let mut tx = device.transaction(None);
    ltm::RuleEdit::new(&mut tx, &rule)?.set_definition(changed.as_str());
    tx.load(&Call::new())?;
    tx.commit(&Call::new())?;
    assert_eq!(
        fixture.state().gtm["ltm/rule"]["/P/web"]["apiAnonymous"],
        changed
    );
    Ok(())
}

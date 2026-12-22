// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The facts that a loaded view gives from each source: an SCF, a UCS, a
//! `QKView` and REST.

use bigip_control::blocking::{self, Driver, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::driver::rest::RestDriver;
use bigip_control::model::{self, cli, gtm, ltm};
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, FieldState, ObjectRef, Origin, View};
use bigip_transport_fixture::{Device, gtm::object};
use serde_json::{Value as Json, json};

const RULE: &str = "when HTTP_REQUEST {\n    pool /P/checkout\n}";
const DNS_RULE: &str = "when DNS_REQUEST {\n    host 192.0.2.1\n}";
const SCRIPT: &str = "proc script::run {} {\n    puts done\n}";

const DNS_OBJECTS: &str = "\
gtm pool a /P/answers {
    members {
        /Common/edge:/P/blue {
            member-order 0
        }
        /Common/edge:/P/green {
            member-order 1
        }
    }
}
gtm wideip a /P/www.example.net {
    pools {
        /P/answers {
            order 0
            ratio 3
        }
        /P/spare {
            order 1
            ratio 1
        }
    }
}
gtm server /Common/edge {
    virtual-servers {
        /P/blue {
            destination 192.0.2.1:443
        }
        /P/green {
            destination 192.0.2.2:443
        }
    }
}
";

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

/// The entries of an object: the kind, the name and the values that the source
/// states.
fn entries(view: &View, key: &ObjectRef) -> Vec<(String, String, String)> {
    view.observation(key)
        .unwrap()
        .parts
        .values()
        .map(|part| {
            let known: Vec<_> = part
                .fields
                .iter()
                .filter_map(|(name, state)| match state {
                    FieldState::Known {
                        value,
                        origin: Origin::Explicit,
                    } => Some(format!("{name}={value}")),
                    _ => None,
                })
                .collect();
            assert_eq!(part.key.parent.as_deref(), Some(key));
            (
                part.key.kind.path(),
                part.key.name.as_deref().unwrap_or_default().to_owned(),
                known.join(" "),
            )
        })
        .collect()
}

#[test]
fn each_driver_gives_the_entries_of_dns_objects_as_typed_parts() {
    let pool = ObjectRef::new("gtm/pool/a", "/P/answers");
    let wide_ip = ObjectRef::new("gtm/wideip/a", "/P/www.example.net");
    let server = ObjectRef::new("gtm/server", "/Common/edge");
    let keys = [pool.clone(), wide_ip.clone(), server.clone()];
    let part = |kind: &str, name: &str, known: &str| (kind.into(), name.into(), known.into());
    let check = |view: &View, source: &str| {
        assert_eq!(
            entries(view, &pool),
            [
                part("gtm/pool/a/members", "/Common/edge:/P/blue", ""),
                part("gtm/pool/a/members", "/Common/edge:/P/green", ""),
            ],
            "{source}"
        );
        assert_eq!(
            entries(view, &wide_ip),
            [
                part("gtm/wideip/a/pools", "/P/answers", "order=0 ratio=3"),
                part("gtm/wideip/a/pools", "/P/spare", "order=1 ratio=1"),
            ],
            "{source}"
        );
        assert_eq!(
            entries(view, &server),
            [
                part(
                    "gtm/server/virtual-servers",
                    "/P/blue",
                    "destination=192.0.2.1:443"
                ),
                part(
                    "gtm/server/virtual-servers",
                    "/P/green",
                    "destination=192.0.2.2:443"
                ),
            ],
            "{source}"
        );
    };
    for (format, view) in archives(DNS_OBJECTS, &keys) {
        check(&view, &format!("{format:?}"));
    }
    let items = |names: [&str; 2]| json!({"isSubcollection": true, "items": names.map(|name| json!({"name": name, "fullPath": name}))});
    let (_, device) = rest(&[
        (
            "gtm/pool/a",
            "/P/answers",
            json!({"membersReference": items(["/Common/edge:/P/blue", "/Common/edge:/P/green"])}),
        ),
        (
            "gtm/wideip/a",
            "/P/www.example.net",
            json!({"pools": [
                {"name": "answers", "partition": "P", "order": 0, "ratio": 3},
                {"name": "spare", "partition": "P", "order": 1, "ratio": 1}
            ]}),
        ),
        (
            "gtm/server",
            "/Common/edge",
            json!({"virtualServersReference": {"items": [
                {"name": "/P/blue", "fullPath": "/P/blue", "destination": "192.0.2.1:443"},
                {"name": "/P/green", "fullPath": "/P/green", "destination": "192.0.2.2:443"}
            ]}}),
        ),
    ]);
    check(&device.load(&Call::new(), &keys).unwrap(), "REST");
}

#[test]
fn dns_entries_that_an_archive_does_not_state_once_are_not_parts() {
    let pool = ObjectRef::new("gtm/pool/a", "/P/answers");
    for members in [
        "members none",
        "members { }",
        "members { /Common/edge:/P/blue { } }\n    members { /Common/edge:/P/green { } }",
    ] {
        let text = format!("gtm pool a /P/answers {{\n    {members}\n}}\n");
        for (format, view) in archives(&text, std::slice::from_ref(&pool)) {
            assert_eq!(entries(&view, &pool), [], "{format:?} {members}");
        }
    }
}

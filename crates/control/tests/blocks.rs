// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Fields that hold nested blocks, over the generated types only.

use bigip_control::blocking::{Adaptor, Driver, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::model::{self, apm, ltm, net};
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, Read, View};

const SAVED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/blocks.scf");

fn loaded() -> Result<View, Error> {
    let driver = ArchiveDriver::new(Connection::file(SAVED));
    let driver = Driver::archive(&driver, Some(Format::Scf), None);
    let device = Adaptor::open([("backup", driver)], Providers::in_memory())?.device("backup")?;
    let kinds = [
        ltm::ProfileHttp::KIND,
        net::DnsResolver::KIND,
        net::TunnelsTunnel::KIND,
        apm::PolicyPolicyItem::KIND,
    ];
    device.load(&Call::new(), Read::all_of(kinds))
}

#[test]
fn one_block_has_typed_fields_and_links() -> Result<(), Error> {
    let view = loaded()?;
    let profiles = model::all::<ltm::ProfileHttp>(&view)?;
    // The file leaves out the block, so each of its fields is unknown.
    let plain = profiles["/Common/plain"]
        .explicit_proxy()?
        .expect("a block");
    let error = plain.tunnel_name().unwrap_err();
    assert_eq!(&*error.problem().code, "bigip.view.not-provided");
    let proxy = profiles["/Common/proxy"]
        .explicit_proxy()?
        .expect("a block");
    assert_eq!(proxy.enabled()?, Some(true));
    assert_eq!(
        proxy.host_names()?.expect("a list"),
        ["proxy.example.com", "proxy.example.net"]
    );
    let tunnel = proxy.tunnel_name()?.expect("a tunnel");
    assert_eq!(tunnel.name(), Some("/Common/clients"));
    let users = tunnel.used_by();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].field, "explicit-proxy.tunnel-name");
    Ok(())
}

#[test]
fn blocks_with_names_are_a_map_at_each_depth() -> Result<(), Error> {
    let view = loaded()?;
    let proxy = model::all::<ltm::ProfileHttp>(&view)?["/Common/proxy"].explicit_proxy()?;
    let resolver = proxy.expect("a block").dns_resolver()?.expect("a resolver");
    let zones = resolver.forward_zones()?;
    assert_eq!(
        zones.keys().collect::<Vec<_>>(),
        [&"example.com", &"example.net"]
    );
    let servers = zones["example.com"].nameservers()?;
    assert_eq!(
        servers.keys().collect::<Vec<_>>(),
        [&"192.0.2.53:53", &"192.0.2.54:53"]
    );
    Ok(())
}

#[test]
fn blocks_without_names_keep_their_order() -> Result<(), Error> {
    let view = loaded()?;
    let rules = model::all::<apm::PolicyPolicyItem>(&view)?["/Common/start"].rules()?;
    let mut found = vec![];
    for rule in &rules {
        let next = rule.next_item()?.expect("the next item");
        found.push((
            rule.caption()?.expect("a caption"),
            next.name().expect("a name"),
        ));
    }
    assert_eq!(
        found,
        [
            ("Successful".into(), "/Common/allow"),
            ("fallback".into(), "/Common/deny")
        ]
    );
    Ok(())
}

#[test]
fn a_kind_of_block_has_no_objects_of_its_own() -> Result<(), Error> {
    let view = loaded()?;
    let refused = model::all::<ltm::ProfileHttpExplicitProxy>(&view);
    assert!(refused.is_err());
    Ok(())
}

#[test]
fn a_load_follows_a_link_in_a_block() -> Result<(), Error> {
    let driver = ArchiveDriver::new(Connection::file(SAVED));
    let driver = Driver::archive(&driver, Some(Format::Scf), None);
    let device = Adaptor::open([("backup", driver)], Providers::in_memory())?.device("backup")?;
    for path in [
        "explicit-proxy.tunnel-name",
        "explicit-proxy.dns-resolver.forward-zones",
    ] {
        device.load(
            &Call::new(),
            Read::all_of([ltm::ProfileHttp::KIND]).follow(path),
        )?;
    }
    let wrong = Read::all_of([ltm::ProfileHttp::KIND]).follow("explicit-proxy.enabled");
    let error = device.load(&Call::new(), wrong).unwrap_err();
    assert_eq!(&*error.problem().code, "bigip.load.unknown");
    Ok(())
}

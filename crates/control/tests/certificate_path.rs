// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The path from a virtual server to its certificate and key, over the
//! generated types only.

use std::time::{Duration, UNIX_EPOCH};

use bigip_control::blocking::{Adaptor, Driver, Providers};
use bigip_control::driver::archive::{ArchiveDriver, Format};
use bigip_control::model::{self, OrKeyword, ltm};
use bigip_control::transport::Connection;
use bigip_control::{Call, Error, Read, View};

const ARCHIVE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/tls-path/backup.ucs"
);

fn loaded() -> Result<View, Error> {
    let driver = ArchiveDriver::new(Connection::file(ARCHIVE));
    let driver = Driver::archive(&driver, Some(Format::Ucs), None);
    let device = Adaptor::open([("backup", driver)], Providers::in_memory())?.device("backup")?;
    let read = Read::kind(ltm::Virtual::KIND)
        .follow("profiles.cert-key-chain.cert")
        .follow("profiles.cert-key-chain.key");
    device.load(&Call::new(), read)
}

fn server<'v>(view: &'v View, name: &str) -> ltm::Virtual<'v> {
    model::all(view).expect("the load read the kind")[name]
}

/// The one entry of the one client SSL profile of a virtual server.
fn entry<'v>(view: &'v View, name: &str) -> Result<ltm::ProfileClientSslCertKeyChain<'v>, Error> {
    let profiles = server(view, name).profiles();
    let found: Vec<_> = profiles
        .of::<ltm::ProfileClientSsl>()
        .collect::<Result<_, _>>()?;
    assert_eq!(found.len(), 1);
    let entries = found[0].cert_key_chain()?;
    assert_eq!(entries.len(), 1);
    Ok(*entries.values().next().expect("one entry"))
}

#[test]
fn a_virtual_server_leads_to_its_certificate_its_serial_number_and_its_key() -> Result<(), Error> {
    let view = loaded()?;
    let entry = entry(&view, "/Shop/checkout")?;
    let certificate = entry.cert()?.expect("a certificate");
    let key = entry.key()?.expect("a key");
    assert_eq!(certificate.name(), Some("/Shop/shop.crt"));
    assert_eq!(certificate.serial_number()?.as_deref(), Some("4A0FC301"));
    assert!(certificate.matches(&key)?);
    let from = certificate.not_before()?.expect("a start");
    let to = certificate.not_after()?.expect("an end");
    assert!(UNIX_EPOCH < from && from + Duration::from_hours(24) < to);
    Ok(())
}

#[test]
fn another_key_is_no_match_and_a_locked_key_is_an_error() -> Result<(), Error> {
    let view = loaded()?;
    let other = entry(&view, "/Shop/mismatch")?;
    let (certificate, key) = (other.cert()?.unwrap(), other.key()?.unwrap());
    assert!(!certificate.matches(&key)?);
    let locked = entry(&view, "/Shop/locked")?;
    let (certificate, key) = (locked.cert()?.unwrap(), locked.key()?.unwrap());
    let error = certificate.matches(&key).expect_err("a passphrase");
    assert_eq!(error.problem().code, "bigip.view.not-readable");
    Ok(())
}

#[test]
fn each_link_has_its_own_result() -> Result<(), Error> {
    let view = loaded()?;
    let server = server(&view, "/Shop/checkout");
    // The archive names the TCP profile and leaves it out, because BIG-IP supplies it.
    let states: Vec<_> = server.profiles().iter().collect();
    let failed: Vec<_> = states.iter().filter_map(|s| s.as_ref().err()).collect();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].problem().code, "bigip.view.not-loaded");
    let tcp = server.profiles().of::<ltm::ProfileTcp>().next();
    assert!(tcp.expect("it can only be a TCP profile").is_err());
    let links = server.profiles_links()?;
    let context = links["/Shop/shop-tls"].context()?;
    assert_eq!(context, Some(ltm::VirtualProfileContext::Clientside));
    Ok(())
}

#[test]
fn a_certificate_leads_back_to_its_profiles() -> Result<(), Error> {
    let view = loaded()?;
    let certificate = entry(&view, "/Shop/checkout")?.cert()?.unwrap();
    let mut servers = vec![];
    for user in certificate.used_by() {
        let profile = user.owner().get::<ltm::ProfileClientSsl>();
        let profile = profile.expect("a client SSL profile");
        servers.extend(profile.used_by().iter().filter_map(|u| u.owner().name()));
    }
    assert_eq!(servers, ["/Shop/locked", "/Shop/checkout"]);
    Ok(())
}

#[test]
fn a_word_in_place_of_a_link_stays_a_word() -> Result<(), Error> {
    let view = loaded()?;
    match server(&view, "/Shop/checkout").snat()? {
        None => {}
        Some(OrKeyword::Keyword(word)) => assert_eq!(word, "automap"),
        Some(OrKeyword::Value(pool)) => panic!("{pool:?}"),
    }
    Ok(())
}

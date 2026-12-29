// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The path from a virtual server through its client SSL profile to the
//! certificate and the key, over the links of a view.

use std::sync::Arc;

use bigip_adaptor::{Bound, Read, View, codec::archive::ArchiveCodec, field, load, tls};
use bigip_call::{Call, Class};
use bigip_object::{Kind, Object, ObjectRef, Observation, Reason, Value};
use bigip_transport_file::Bytes;

const CONFIG: &str = include_str!("../../../fixtures/tls-path/bigip.conf");
const PATH: &str = "profiles.cert-key-chain.cert";
const KEY: &str = "profiles.cert-key-chain.key";

macro_rules! file {
    ($name:literal) => {
        include_str!(concat!("../../../fixtures/tls-path/", $name))
    };
}

fn read(files: &[(&str, &str)]) -> View {
    let name = if files.is_empty() {
        "saved.scf"
    } else {
        "backup.ucs"
    };
    let bytes = if files.is_empty() {
        CONFIG.as_bytes().to_vec()
    } else {
        let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        let store = |path: &str| format!("var/tmp/filestore_temp/files_d/Shop_d/{path}_1_1");
        let members = files.iter().map(|(path, text)| (store(path), *text));
        let fixed = [
            ("config/ucs_version".to_owned(), "21.1.0"),
            ("config/bigip.conf".to_owned(), CONFIG),
        ];
        for (path, text) in fixed.into_iter().chain(members) {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            header.set_mode(0o600);
            archive
                .append_data(&mut header, path, text.as_bytes())
                .unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap()
    };
    let source = ArchiveCodec::new(Arc::new(Bytes::new(name, bytes)));
    let read = Read::kind("ltm/virtual").follow(PATH).follow(KEY);
    load(&Call::new(), "east", &Bound::Codec(Arc::new(source)), &read).unwrap()
}

fn ucs() -> View {
    read(&[
        ("certificate_d/:Shop:shop.crt", file!("shop.crt")),
        ("certificate_d/:Shop:old.crt", file!("old.crt")),
        ("certificate_key_d/:Shop:shop.key", file!("shop.key")),
        ("certificate_key_d/:Shop:locked.key", file!("locked.key")),
    ])
}

/// The certificate and key entry of the client SSL profile of a virtual server.
fn chain_entry<'v>(view: &'v View, server: &str) -> Object<'v> {
    let server = view.get(&ObjectRef::new("ltm/virtual", server)).unwrap();
    let profiles = server
        .parts()
        .filter_map(|entry| entry.link("profile").ok());
    let mut ssl = profiles.filter(|found| *found.kind() == Kind::new("ltm/profile/client-ssl"));
    ssl.next().unwrap().parts().next().unwrap()
}

/// The certificate and the key of the client SSL profile of a virtual server.
fn pair<'v>(view: &'v View, server: &str) -> (&'v Observation, &'v Observation) {
    let entry = chain_entry(view, server);
    let file = |object: Object<'v>| view.observation(object.reference()).unwrap();
    (
        file(entry.link("cert").unwrap()),
        file(entry.link("key").unwrap()),
    )
}

#[test]
fn a_virtual_server_leads_to_its_certificate_and_its_key() {
    let view = ucs();
    let (certificate, key) = pair(&view, "/Shop/checkout");
    let text = |field| field::value(certificate, field).unwrap().cloned();
    assert_eq!(text("serial-number"), Some(Value::from("4A0FC301")));
    assert_eq!(
        text("subject-alternative-name"),
        Some(Value::from(
            "DNS:shop.example.test, IP Address:192.0.2.10, IP Address:2001:db8::10"
        ))
    );
    assert_eq!(tls::is_pair(certificate, key), Ok(true));
}

#[test]
fn a_chain_entry_has_its_own_name() {
    let view = ucs();
    let entry = chain_entry(&view, "/Shop/checkout");
    assert_eq!(entry.name(), Some("shop"));
    assert_eq!(entry.parent().unwrap().name(), Some("/Shop/shop-tls"));
    assert_eq!(entry.link("cert").unwrap().name(), Some("/Shop/shop.crt"));
    assert_eq!(entry.link("key").unwrap().name(), Some("/Shop/shop.key"));
}

#[test]
fn a_certificate_with_another_key_is_not_a_pair() {
    let view = ucs();
    let (certificate, key) = pair(&view, "/Shop/mismatch");
    assert_eq!(tls::is_pair(certificate, key), Ok(false));
}

#[test]
fn a_key_with_a_passphrase_is_an_error_and_not_a_mismatch() {
    let view = ucs();
    let (certificate, key) = pair(&view, "/Shop/locked");
    let error = tls::is_pair(certificate, key).unwrap_err();
    assert_eq!(&*error.code, field::NOT_READABLE);
    assert_eq!(
        error.message,
        "sys file ssl-key /Shop/locked.key public-key: the key has a passphrase"
    );
}

#[test]
fn a_source_without_the_files_is_an_error_that_names_it() {
    let view = read(&[]);
    let (certificate, key) = pair(&view, "/Shop/checkout");
    let error = tls::is_pair(certificate, key).unwrap_err();
    assert_eq!(
        (error.class, &*error.code),
        (Class::Unsupported, field::NOT_PROVIDED)
    );
    assert_eq!(
        error.target.as_deref(),
        Some("sys file ssl-cert /Shop/shop.crt")
    );
    assert_eq!(error.native.source.as_deref(), Some("archive"));
}

#[test]
fn a_certificate_leads_back_to_its_virtual_servers() {
    let view = ucs();
    let file = view
        .get(&ObjectRef::new("sys/file/ssl-cert", "/Shop/shop.crt"))
        .unwrap();
    let mut servers: Vec<_> = file
        .used_by()
        .filter_map(|entry| entry.object.parent())
        .flat_map(Object::used_by)
        .filter_map(|entry| entry.object.parent()?.name())
        .collect();
    servers.sort_unstable();
    assert_eq!(servers, ["/Shop/checkout", "/Shop/locked"]);
}

#[test]
fn a_path_reads_only_the_kinds_that_can_continue_it() {
    let read = Read::kind("ltm/virtual").follow(PATH);
    let found: Vec<_> = bigip_adaptor::kinds(&read)
        .unwrap()
        .iter()
        .map(Kind::path)
        .collect();
    assert_eq!(
        found,
        ["ltm/profile/client-ssl", "ltm/virtual", "sys/file/ssl-cert"]
    );
    let read = Read::kind("ltm/virtual").follow("profiles.no-such-link");
    assert_eq!(
        &*bigip_adaptor::kinds(&read).unwrap_err().code,
        "bigip.load.unknown"
    );
}

#[test]
fn a_profile_that_is_not_there_is_an_error_of_its_link_only() {
    let view = ucs();
    let server = view
        .get(&ObjectRef::new("ltm/virtual", "/Shop/checkout"))
        .unwrap();
    let states: Vec<_> = server
        .parts()
        .map(|entry| entry.link("profile").map_err(|error| error.reason))
        .collect();
    assert_eq!(states.len(), 2);
    assert!(states.iter().any(Result::is_ok));
    // BIG-IP supplies this profile, and a saved configuration leaves it out.
    assert!(states.contains(&Err(Reason::NotLoaded)), "{states:?}");
}

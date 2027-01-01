// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::io::Write as _;

use bigip_transport_file::Bytes;

use super::*;

fn gzip_tar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, bytes) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, path, *bytes).unwrap();
    }
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&builder.into_inner().unwrap()).unwrap();
    gzip.finish().unwrap()
}

#[test]
fn a_saved_configuration_opens_as_one_file() {
    let source = Bytes::new("a.scf", b"ltm pool /Common/p { }\n".to_vec());
    let opened = open(&Call::new(), &source, Open::default()).unwrap();
    assert_eq!(opened.name, "a.scf");
    assert_eq!(opened.set.format, Format::Scf);
    assert_eq!(opened.set.sha256.len(), 64);
    assert_eq!(opened.set.text(), "ltm pool /Common/p { }\n");
}

#[test]
fn each_file_of_an_archive_keeps_its_scope() {
    let bytes = gzip_tar(&[
        ("config/ucs_version", b"21.1.0.4\n"),
        ("config/bigip_base.conf", b"net vlan /Common/v { }\n"),
        ("config/bigip.conf", b"ltm pool /Common/p { }\n"),
        (
            "config/partitions/Tenant/bigip.conf",
            b"ltm pool /Tenant/q { }\n",
        ),
        ("config/bigip_script.conf", b"cli script /Common/s { }\n"),
    ]);
    let opened = open(&Call::new(), &Bytes::new("a.ucs", bytes), Open::default()).unwrap();
    assert_eq!(opened.set.format, Format::Ucs);
    let scopes: Vec<_> = opened
        .set
        .files
        .iter()
        .map(|file| (file.scope, file.partition.as_str()))
        .collect();
    assert_eq!(
        scopes,
        [
            (Scope::Base, "Common"),
            (Scope::Partition, "Common"),
            (Scope::Partition, "Tenant"),
            (Scope::Scripts, "Common"),
        ]
    );
}

#[test]
fn one_archive_can_use_an_explicit_expanded_budget() {
    let bytes = gzip_tar(&[("config/bigip.conf", b"ltm pool /Common/p { }\n")]);
    let driver = ArchiveDriver::new(Bytes::new("capture.qkview", bytes)).with_limits(Limits {
        expanded: 1024,
        ..Limits::default()
    });
    assert!(driver.open(&Call::new(), Open::default()).is_err());
    let driver = driver.with_limits(Limits {
        expanded: 4096,
        ..Limits::default()
    });
    assert_eq!(
        driver
            .open(&Call::new(), Open::default())
            .unwrap()
            .set
            .format,
        Format::Qkview
    );
}

#[test]
fn each_failure_of_the_archive_has_its_class() {
    let call = Call::new();
    let encrypted = Bytes::new("e.ucs", vec![0x8C, 0x0D, 0x04, 0x09]);
    let problem = open(&call, &encrypted, Open::default()).unwrap_err();
    assert_eq!(problem.class, Class::MissingInput);
    assert_eq!(problem.code, "bigip.archive.passphrase");

    let refuse = || Err(bigip_archive::UcsError("refused".into()));
    let how = Open {
        passphrase: Some(&refuse),
        ..Open::default()
    };
    assert_eq!(
        open(&call, &encrypted, how).unwrap_err().class,
        Class::Invalid
    );

    let text = Bytes::new("a.scf", b"ltm pool /Common/p { }\n".to_vec());
    let how = Open {
        format: Some(Format::Ucs),
        ..Open::default()
    };
    let problem = open(&call, &text, how).unwrap_err();
    assert_eq!(
        (problem.class, problem.code.as_str()),
        (Class::Invalid, "bigip.archive.format")
    );
    assert_eq!(problem.retry, bigip_call::Advice::Never);

    let empty = gzip_tar(&[("config/ntp.conf", b"server 192.0.2.1\n")]);
    let problem = open(&call, &Bytes::new("e.ucs", empty), Open::default()).unwrap_err();
    assert_eq!(problem.code, "bigip.archive.empty");
}

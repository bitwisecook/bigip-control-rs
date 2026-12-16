// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use serde_json::{Value, json};

use super::{profiles::Configuration, *};
use crate::{
    api::Api,
    appliance::Appliance,
    http::{Request, Response},
    transport::{self, Transport},
};

const REPLIES: &str = include_str!("../../../../fixtures/tls/replies.json");
const LISTED: &str = include_str!("../../../../fixtures/tls/certificates.tmsh");
const LISTED_PROFILES: &str = include_str!("../../../../fixtures/tls/profiles.tmsh");
const SAVED: &str = include_str!("../../../../fixtures/tls/bigip.conf");
const FILES: [(&str, &str); 3] = [
    (
        "Common_d/certificate_d/:Common:www.crt_60405_1",
        include_str!("../../../../fixtures/tls/www.crt"),
    ),
    (
        "Common_d/certificate_d/:Common:legacy.crt_60405_1",
        include_str!("../../../../fixtures/tls/legacy.crt"),
    ),
    (
        "Shop_d/certificate_d/:Shop:api.crt_60405_1",
        include_str!("../../../../fixtures/tls/api.crt"),
    ),
];

struct Device(Value);

impl Transport for Device {
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, transport::Error> {
        let reply = match request.uri().path() {
            "/mgmt/tm/sys/version" => json!({"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0"}, "Build": {"description": "0.0.26"},
            }}}}}),
            "/mgmt/tm/cm/device" => json!({"items": [{"selfDevice": true, "machineId": "east"}]}),
            path => self.0[path].clone(),
        };
        Ok(Response::new(reply.to_string().into_bytes()))
    }
}

fn device(change: impl FnOnce(&mut Value)) -> Appliance<Device> {
    let mut replies = serde_json::from_str(REPLIES).unwrap();
    change(&mut replies);
    Appliance::connect(Api::new(Device(replies))).unwrap()
}

fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    let compressed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut archive = tar::Builder::new(compressed);
    let mut add = |path: String, text: &str| {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o600);
        archive
            .append_data(&mut header, path, text.as_bytes())
            .unwrap();
    };
    add("config/bigip.conf".into(), SAVED);
    for (path, text) in files {
        add(format!("var/tmp/filestore_temp/files_d/{path}"), text);
    }
    archive.into_inner().unwrap().finish().unwrap()
}

fn rows(found: &Certificates) -> Vec<String> {
    let row = |found: &Certificate| {
        format!(
            "{} {} {} {} {}",
            serde_json::to_value(found).unwrap()["expires"],
            found.key,
            found.path,
            found.position,
            found.subject
        )
    };
    found.certificates.iter().map(row).collect()
}

const FIRST_OF_EACH_FILE: [&str; 3] = [
    "1798761599 RSA 2048 /Common/legacy.crt 1 CN=legacy.example.test,O=Example,C=AU",
    "1804895999 EC 256 prime256v1 /Common/www.crt 1 CN=www.example.test,O=Example,C=AU",
    "1843430400 EC 384 secp384r1 /Shop/api.crt 1 CN=api.example.test,O=Example,C=AU",
];
const ISSUER: &str =
    "2051222400 RSA 3072 /Common/www.crt 2 CN=Example Issuing CA,O=Example, Pty Ltd,C=AU";

#[test]
fn every_source_describes_the_same_certificates() {
    let rest = rest::certificates(&device(|_| ())).unwrap();
    let file = certificates_in(&archive(&FILES), Format::Ucs).unwrap();
    assert_eq!(rest, file);
    let [first, second, third] = FIRST_OF_EACH_FILE;
    assert_eq!(rows(&rest), [first, second, ISSUER, third]);

    let tmsh = text::certificates(LISTED, Names::FromRoot, None);
    assert_eq!(rows(&tmsh), FIRST_OF_EACH_FILE);
    assert!(rest.unread.is_empty() && tmsh.unread.is_empty());
    assert_eq!(rest.certificates[1], tmsh.certificates[1]);
}

#[test]
fn a_certificate_that_a_source_does_not_describe_is_not_lost() {
    let text_only = certificates_in(SAVED.as_bytes(), Format::Scf).unwrap();
    assert_eq!(text_only.certificates, []);
    let paths: Vec<_> = text_only.unread.iter().map(|row| &row.path).collect();
    assert_eq!(
        paths,
        ["/Common/legacy.crt", "/Common/www.crt", "/Shop/api.crt"]
    );

    let damaged = [FILES[0], (FILES[1].0, "not a certificate")];
    let found = certificates_in(&archive(&damaged), Format::Ucs).unwrap();
    assert_eq!(found.certificates.len(), 2);
    let unread = serde_json::to_value(&found.unread).unwrap();
    assert_eq!(
        unread,
        json!([
            {"path": "/Common/legacy.crt", "reason": "the file has no PEM certificate"},
            {"path": "/Shop/api.crt", "reason": "the source has only the name of the certificate file"},
        ])
    );

    let found = rest::certificates(&device(|replies| {
        replies["/mgmt/tm/sys/file/ssl-cert"]["items"][1]["expirationDate"] = json!("soon");
    }))
    .unwrap();
    assert_eq!(found.certificates.len(), 3);
    assert_eq!(found.unread[0].path, "/Common/legacy.crt");
}

#[test]
fn the_size_of_a_curve_is_not_the_size_of_its_point() {
    let file = include_bytes!("../../../../fixtures/tls/p521.crt");
    let found = files::certificates("/Common/p521.crt", file).unwrap();
    assert_eq!(found[0].key.to_string(), "EC 521 secp521r1");
    assert!(found[0].key.is_elliptic(521) && !found[0].key.is_elliptic(256));
}

fn summary(profiles: &[SslProfile]) -> Vec<String> {
    let row = |profile: &SslProfile| {
        let ciphers = profile.ciphers.as_ref().map(ToString::to_string);
        format!(
            "{} {} {} {:?}",
            profile.side,
            profile.path,
            ciphers.unwrap_or_else(|| "unknown".into()),
            profile.post_quantum
        )
    };
    profiles.iter().map(row).collect()
}

#[test]
fn every_source_describes_the_same_profiles() {
    let rest = rest::profiles(&device(|_| ())).unwrap().resolve().unwrap();
    let tmsh = text::profiles(LISTED_PROFILES, Names::FromRoot)
        .resolve()
        .unwrap();
    assert_eq!(rest, tmsh);
    assert_eq!(
        summary(&rest),
        [
            "client /Common/clientssl /Common/f5-default Some([])",
            "client /Shop/legacy ECDHE:!RC4 Some([])",
            r#"client /Shop/pqc /Common/pqc Some(["X25519MLKEM768"])"#,
            "client /Shop/pqc-without-tls13 /Common/pqc Some([])",
            "server /Common/serverssl /Common/f5-default Some([])",
            "server /Shop/to-origin /Common/f5-default Some([])",
        ]
    );

    let file = ssl_profiles_in(&archive(&FILES), Format::Ucs).unwrap();
    assert_eq!(
        summary(&file),
        [
            "client /Shop/legacy ECDHE:!RC4 Some([])",
            r#"client /Shop/pqc /Common/pqc Some(["X25519MLKEM768"])"#,
            "client /Shop/pqc-without-tls13 /Common/pqc Some([])",
            "server /Shop/to-origin DEFAULT Some([])",
        ]
    );
}

/// Puts each setting on its own line, as BIG-IP does.
fn lines(source: &str) -> String {
    source.replace(" ;", "\n")
}

fn saved(source: &str) -> Vec<String> {
    let profiles = text::profiles(&lines(source), Names::Full);
    summary(&profiles.resolve().unwrap())
}

#[test]
fn a_source_without_the_definition_does_not_decide_post_quantum() {
    let group = "ltm cipher group /Common/pqc { ; allow { ; /Common/pqc { } ; } ; }\n\
                 ltm cipher rule /Common/pqc { ; dh-groups X25519MLKEM768 ; }\n";
    let parent = "ltm profile client-ssl /Common/a { ; defaults-from /Common/elsewhere ; }";
    assert_eq!(saved(parent), ["client /Common/a unknown None"]);

    // The options come from a factory profile, and TLS 1.3 is not in all of
    // them.
    let options = "ltm profile client-ssl /Common/a { ; cipher-group /Common/pqc ; }\n";
    assert_eq!(
        saved(&format!("{group}{options}")),
        ["client /Common/a /Common/pqc None"]
    );
    let explicit = "ltm profile client-ssl /Common/a { ; cipher-group /Common/pqc ; options { no-sslv3 } ; }\n";
    assert_eq!(saved(explicit), ["client /Common/a /Common/pqc None"]);
    assert_eq!(
        saved(&format!("{group}{explicit}")),
        [r#"client /Common/a /Common/pqc Some(["X25519MLKEM768"])"#]
    );
}

#[test]
fn a_cipher_group_removes_excluded_rules_and_then_keeps_required_ones() {
    let group = |parts: &str| {
        let source = format!(
            "ltm cipher rule /Common/hybrid {{ ; dh-groups X25519MLKEM768:P256:X25519KYBER768 ; }}\n\
             ltm cipher rule /Common/standard {{ ; dh-groups x25519mlkem768 ; }}\n\
             ltm cipher rule /Common/classic {{ ; dh-groups DEFAULT ; }}\n\
             ltm cipher group /Common/g {{ ; allow {{ ; /Common/hybrid {{ }} ; /Common/classic {{ }} ; }} ; {parts} ; }}\n\
             ltm profile client-ssl /Common/a {{ ; cipher-group /Common/g ; options none ; }}\n"
        );
        let profiles = text::profiles(&lines(&source), Names::Full)
            .resolve()
            .unwrap();
        profiles[0].post_quantum.clone()
    };
    let groups = |names: &[&str]| Some(names.iter().map(ToString::to_string).collect());
    assert_eq!(group(""), groups(&["X25519MLKEM768", "X25519KYBER768"]));
    assert_eq!(
        group("require { ; /Common/standard { } ; }"),
        groups(&["X25519MLKEM768"])
    );
    assert_eq!(
        group("exclude { ; /Common/standard { } ; }"),
        groups(&["X25519KYBER768"])
    );
    assert_eq!(group("require { ; /Common/classic { } ; }"), groups(&[]));
    assert_eq!(group("require { ; /Common/f5-secure { } ; }"), groups(&[]));
    assert_eq!(group("require { ; /Common/absent { } ; }"), None);
}

#[test]
fn a_loop_of_parents_ends() {
    let source = "ltm profile server-ssl /Common/a { ; defaults-from /Common/b ; }\n\
                  ltm profile server-ssl /Common/b { ; defaults-from /Common/a ; }\n";
    assert_eq!(
        saved(source),
        [
            "server /Common/a unknown None",
            "server /Common/b unknown None",
        ]
    );
    assert_eq!(Configuration::default().resolve().unwrap(), []);
}

#[test]
fn one_read_only_command_lists_every_kind() {
    assert_eq!(
        TmshList::every(&[CERTIFICATE, CIPHER_RULE]).shell_command(),
        "tmsh -q -c 'cd /; list sys file ssl-cert recursive all-properties; \
         list ltm cipher rule recursive all-properties'"
    );
}

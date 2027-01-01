// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The TLS findings read views. REST, tmsh and an archive give the same
//! certificate fields, and the same SSL profiles.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::UNIX_EPOCH,
};

use bigip_adaptor::{
    Bound, Read, Source, View,
    codec::archive::ArchiveCodec,
    codec::rest::RestCodec,
    codec::tmsh::TmshCodec,
    load, tls,
    tls::{Certificate, Certificates, ExpiryUnavailable, Side, SslProfile},
};
use bigip_call::{Call, Problem};
use bigip_object::{Kind, ObjectRef, Presence, ReadRefusal, UnreadReason, Value};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};
use bigip_transport_file::Bytes;
use serde_json::{Value as Json, json};

const REPLIES: &str = include_str!("../../../fixtures/tls/replies.json");
const LISTED: &str = include_str!("../../../fixtures/tls/certificates.tmsh");
const LISTED_PROFILES: &str = include_str!("../../../fixtures/tls/profiles.tmsh");
const SAVED: &str = include_str!("../../../fixtures/tls/bigip.conf");
const FILES: [(&str, &str); 3] = [
    (
        "Common_d/certificate_d/:Common:www.crt_60405_1",
        include_str!("../../../fixtures/tls/www.crt"),
    ),
    (
        "Common_d/certificate_d/:Common:legacy.crt_60405_1",
        include_str!("../../../fixtures/tls/legacy.crt"),
    ),
    (
        "Shop_d/certificate_d/:Shop:api.crt_60405_1",
        include_str!("../../../fixtures/tls/api.crt"),
    ),
];

/// A device that answers GET from the table of replies.
struct Replies(BTreeMap<String, Json>);

impl HttpExchange for Replies {
    fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let path = request.path.split('?').next().unwrap_or_default();
        let body = match path {
            "/mgmt/tm/sys/version" => json!({"entries": {"version": {"nestedStats": {"entries": {
                "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
            }}}}}),
            "/mgmt/tm/cm/device" => json!({"items": [{"selfDevice": true, "machineId": "east"}]}),
            path => self
                .0
                .get(path)
                .cloned()
                .unwrap_or_else(|| json!({"items": []})),
        };
        Ok(HttpReply {
            status: 200,
            headers: vec![],
            body: body.to_string().into_bytes(),
        })
    }
}

/// Answers `list` with the stanzas of a text for the component.
struct Shell(&'static str);

impl TmshCarrier for Shell {
    fn run(&self, _call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.as_deref().unwrap_or_default();
        let component = command
            .strip_prefix("cd / ; list ")
            .and_then(|rest| rest.split(" all-properties").next())
            .unwrap_or_default()
            .trim_end_matches(" recursive");
        let (stanzas, _) = bigip_conf_tree::tmsh::stanzas(self.0);
        let header = format!("{component} ");
        let stdout = stanzas
            .iter()
            .filter(|stanza| stanza.header.starts_with(&header))
            .map(|stanza| &self.0[stanza.start..stanza.end])
            .collect::<Vec<_>>()
            .join("\n");
        Ok(TmshReply {
            stdout,
            stderr: String::new(),
            exit: Some(0),
        })
    }
}

fn view(source: impl Source + 'static, read: &Read) -> View {
    load(&Call::new(), "east", &Bound::Codec(Arc::new(source)), read).unwrap()
}

fn rest(change: impl FnOnce(&mut Json)) -> RestCodec<Replies> {
    let mut replies: Json = serde_json::from_str(REPLIES).unwrap();
    change(&mut replies);
    let table = replies.as_object().unwrap().clone().into_iter().collect();
    RestCodec::new(Replies(table))
}

fn archive(files: &[(&str, &str)]) -> ArchiveCodec {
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
    let bytes = archive.into_inner().unwrap().finish().unwrap();
    ArchiveCodec::new(Arc::new(Bytes::new("backup.ucs", bytes)))
}

fn saved(text: &str) -> ArchiveCodec {
    ArchiveCodec::new(Arc::new(Bytes::new("bigip.conf", text.as_bytes().to_vec())))
}

fn certificates(source: impl Source + 'static) -> (View, Certificates) {
    let view = view(source, &Read::kind("sys/file/ssl-cert"));
    let found = tls::certificates(&view);
    (view, found)
}

/// The profiles of both sides, with their cipher groups and rules.
fn profiles(source: &Shared) -> Vec<SslProfile> {
    let mut found = vec![];
    for (kind, side) in [
        ("ltm/profile/client-ssl", Side::Client),
        ("ltm/profile/server-ssl", Side::Server),
    ] {
        let read = Read::kind(kind)
            .follow("cipher-group.allow")
            .follow("cipher-group.require")
            .follow("cipher-group.exclude");
        // An archive gives every kind in each read.
        let each = tls::ssl_profiles(&view(source.clone(), &read)).unwrap();
        found.extend(each.into_iter().filter(|profile| profile.side == side));
    }
    found
}

fn rows(found: &Certificates) -> Vec<String> {
    let row = |found: &Certificate| {
        let expires = found.expires.duration_since(UNIX_EPOCH).unwrap().as_secs();
        format!(
            "{expires} {} {} {} {}",
            found.key, found.path, found.position, found.subject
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

/// The facts of a certificate, as each source gives them.
const FACTS: [&str; 7] = [
    "subject",
    "issuer",
    "expiration-date",
    "key-type",
    "certificate-key-size",
    "certificate-key-curve-name",
    "fingerprint",
];

#[test]
fn every_source_describes_the_same_certificates() {
    let (rest_view, rest) = certificates(rest(|_| ()));
    let (file_view, file) = certificates(archive(&FILES));
    assert_eq!(rest, file);
    let [first, second, third] = FIRST_OF_EACH_FILE;
    assert_eq!(rows(&rest), [first, second, ISSUER, third]);

    // An archive gives the same certificate fields as REST, also for each
    // certificate of a bundle.
    let kind = Kind::new("sys/file/ssl-cert");
    for (key, from_rest) in rest_view.observations() {
        if key.kind != kind {
            continue;
        }
        let from_file = file_view.observation(key).unwrap();
        for (name, part) in &from_rest.parts {
            let other = &from_file.parts[name];
            for fact in FACTS {
                assert!(
                    part.field(fact).same_value(&other.field(fact)),
                    "{key} {name} {fact}"
                );
            }
        }
        assert_eq!(from_rest.parts.len(), from_file.parts.len(), "{key}");
        for fact in FACTS.into_iter().chain(["bundle-certificates"]) {
            assert!(
                from_rest.field(fact).same_value(&from_file.field(fact)),
                "{key} {fact}: {:?} {:?}",
                from_rest.field(fact),
                from_file.field(fact)
            );
        }
    }

    let (tmsh_view, tmsh) = certificates(TmshCodec::new(Shell(LISTED)));
    assert_eq!(rows(&tmsh), FIRST_OF_EACH_FILE);
    assert!(rest.unread.is_empty() && tmsh.unread.is_empty());
    assert_eq!(rest.certificates[1], tmsh.certificates[1]);
    // tmsh writes `bundle-certificates none` also for a bundle, so it does not
    // give the certificates of a bundle.
    let www = ObjectRef::new("sys/file/ssl-cert", "/Common/www.crt");
    let bundle = tmsh_view
        .observation(&www)
        .unwrap()
        .field("bundle-certificates");
    assert!(
        matches!(bundle, bigip_object::FieldState::Unread(_)),
        "{bundle:?}"
    );
}

#[test]
fn file_expiry_inventory_is_independent_of_key_and_bundle_details() {
    let read = Read::kind("sys/file/ssl-cert").whole();
    let source = rest(|replies| {
        let files = replies["/mgmt/tm/sys/file/ssl-cert"]["items"]
            .as_array_mut()
            .unwrap();
        let bundle = &mut files[0];
        bundle.as_object_mut().unwrap().remove("certificateKeySize");
        bundle["bundleCertificatesReference"]["items"][0]["certificateKeySize"] = Json::Null;
        files[1]["expirationDate"] = json!("soon");
        files[2]["expirationDate"] = json!(-1);
    });
    let snapshot = view(source, &read);
    let report = tls::certificate_expiry_inventory(&snapshot);
    assert_eq!(report.authority, "east");
    assert!(report.complete);
    assert_eq!(report.refusal, None);
    assert_eq!(report.files.len(), 3);

    let by_name: BTreeMap<_, _> = report
        .files
        .iter()
        .map(|file| {
            (
                file.key.name.as_deref().unwrap(),
                &file.expires_unix_seconds,
            )
        })
        .collect();
    assert_eq!(
        by_name["/Common/legacy.crt"],
        &Err(ExpiryUnavailable::Invalid)
    );
    assert_eq!(by_name["/Common/www.crt"], &Ok(1_804_895_999));
    assert_eq!(by_name["/Shop/api.crt"], &Ok(-1));
    assert!(
        tls::certificates(&snapshot)
            .unread
            .iter()
            .any(|file| file.path == "/Common/www.crt")
    );
}

#[test]
fn file_expiry_distinguishes_unread_metadata_from_unscoped_inventory() {
    let read = Read::kind("sys/file/ssl-cert");
    let unscoped = view(rest(|_| ()), &read);
    let report = tls::certificate_expiry_inventory(&unscoped);
    assert!(!report.complete);
    assert_eq!(report.files.len(), 3);
    assert!(
        report
            .files
            .iter()
            .all(|file| file.expires_unix_seconds.is_ok())
    );

    let archive_view = view(saved(SAVED), &read);
    let report = tls::certificate_expiry_inventory(&archive_view);
    assert_eq!(report.files.len(), 3);
    assert!(
        report
            .files
            .iter()
            .all(|file| matches!(file.expires_unix_seconds, Err(ExpiryUnavailable::Unread(_))))
    );
}

#[test]
fn file_expiry_retains_refused_coverage_and_unproved_presence() {
    let snapshot = view(rest(|_| ()), &Read::kind("sys/file/ssl-cert").whole());
    let mut files: Vec<_> = snapshot.observations().values().cloned().collect();
    files[0].presence = Presence::Unknown(UnreadReason::NotVisible);
    files[1].presence = Presence::Absent;
    let unknown = files[0].key.clone();
    let absent = files[1].key.clone();
    let refusal = ReadRefusal {
        class: "denied".into(),
        code: "fixture.denied".into(),
        message: "no access to this kind".into(),
    };
    let coverage = snapshot.coverage().clone();
    let snapshot = snapshot
        .observed(files)
        .with_read(
            coverage,
            BTreeMap::from([(Kind::new("sys/file/ssl-cert"), refusal.clone())]),
        )
        .with_read_at(UNIX_EPOCH);
    let report = tls::certificate_expiry_inventory(&snapshot);
    assert_eq!(report.read_at, Some(UNIX_EPOCH));
    assert!(!report.complete);
    assert_eq!(report.refusal, Some(refusal));
    assert!(report.files.iter().all(|row| row.key != absent));
    let row = report.files.iter().find(|row| row.key == unknown).unwrap();
    assert_eq!(
        row.expires_unix_seconds,
        Err(ExpiryUnavailable::PresenceUnknown(UnreadReason::NotVisible))
    );
}

#[test]
fn a_certificate_that_a_source_does_not_describe_is_not_lost() {
    let (view, text_only) = certificates(saved(SAVED));
    assert_eq!(text_only.certificates, []);
    let paths: Vec<_> = text_only.unread.iter().map(|row| &row.path).collect();
    assert_eq!(
        paths,
        ["/Common/legacy.crt", "/Common/www.crt", "/Shop/api.crt"]
    );
    // A saved configuration does not prove that a certificate has no facts.
    let www = ObjectRef::new("sys/file/ssl-cert", "/Common/www.crt");
    let expires = view.observation(&www).unwrap().field("expiration-date");
    assert!(
        matches!(expires, bigip_object::FieldState::Unread(_)),
        "{expires:?}"
    );

    let damaged = [FILES[0], (FILES[1].0, "not a certificate")];
    let (_, found) = certificates(archive(&damaged));
    assert_eq!(found.certificates.len(), 2);
    let unread: Vec<_> = found.unread.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(unread, ["/Common/legacy.crt", "/Shop/api.crt"]);

    let (_, found) = certificates(rest(|replies| {
        replies["/mgmt/tm/sys/file/ssl-cert"]["items"][1]["expirationDate"] = json!("soon");
    }));
    assert_eq!(found.certificates.len(), 3);
    assert_eq!(found.unread[0].path, "/Common/legacy.crt");
    assert_eq!(
        found.unread[0].reason,
        "expiration-date is not a number: soon"
    );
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
    let rest = profiles(&Shared::new(rest(|_| ())));
    let tmsh = profiles(&Shared::new(TmshCodec::new(Shell(LISTED_PROFILES))));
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

    // On 21.1.0.4 the factory profiles use the cipher group
    // `/Common/f5-default`, so an archive that leaves them out agrees.
    let file = profiles(&Shared::new(archive(&FILES)));
    assert_eq!(
        summary(&file),
        [
            "client /Shop/legacy ECDHE:!RC4 Some([])",
            r#"client /Shop/pqc /Common/pqc Some(["X25519MLKEM768"])"#,
            "client /Shop/pqc-without-tls13 /Common/pqc Some([])",
            "server /Shop/to-origin /Common/f5-default Some([])",
        ]
    );
}

#[test]
fn a_client_ssl_cipher_string_is_text_and_a_cipher_group_is_a_link() {
    let read = Read::kind("ltm/profile/client-ssl")
        .follow("cipher-group.allow")
        .follow("cipher-group.require")
        .follow("cipher-group.exclude");
    let profile = |name: &str| ObjectRef::new("ltm/profile/client-ssl", name);
    let legacy = profile("/Shop/legacy");
    let pqc = profile("/Shop/pqc");
    let group = ObjectRef::new("ltm/cipher/group", "/Common/pqc");
    for (source, loaded) in [
        ("REST", view(rest(|_| ()), &read)),
        ("tmsh", view(TmshCodec::new(Shell(LISTED_PROFILES)), &read)),
        ("archive", view(archive(&FILES), &read)),
    ] {
        // The cipher string stays text, including the operators and the word none.
        for (reference, expected) in [(&legacy, "ECDHE:!RC4"), (&pqc, "none")] {
            let found = loaded.observation(reference).unwrap();
            assert_eq!(
                found.field("ciphers").value(),
                Some(&Value::from(expected)),
                "{source}"
            );
        }
        // The cipher-group field is a link to a separate object.
        assert_eq!(
            loaded
                .get(&pqc)
                .unwrap()
                .link("cipher-group")
                .unwrap()
                .reference(),
            &group,
            "{source}"
        );
        // The profile reader uses the string directly, or finds the group in a parent.
        let profiles = tls::ssl_profiles(&loaded).unwrap();
        let ciphers = |path: &str| {
            profiles
                .iter()
                .find(|p| p.side == Side::Client && p.path.to_string() == path)
                .unwrap()
                .ciphers
                .as_ref()
                .unwrap()
        };
        assert!(
            matches!(ciphers("/Shop/legacy"), tls::Ciphers::Suites(suites) if suites == "ECDHE:!RC4"),
            "{source}"
        );
        for path in ["/Shop/pqc", "/Shop/pqc-without-tls13"] {
            assert!(
                matches!(ciphers(path), tls::Ciphers::Group(group) if group.to_string() == "/Common/pqc"),
                "{source} {path}"
            );
        }
    }
}

#[test]
fn a_client_ssl_server_name_is_text_in_each_source() {
    let read = Read::kind("ltm/profile/client-ssl");
    for (source, loaded) in [
        ("REST", view(rest(|_| ()), &read)),
        ("tmsh", view(TmshCodec::new(Shell(LISTED_PROFILES)), &read)),
        ("archive", view(archive(&FILES), &read)),
    ] {
        // SNI uses a domain name or wildcard pattern, not an object name.
        for (path, expected) in [
            ("/Shop/legacy", "legacy.example.test"),
            ("/Shop/pqc", "*.example.test"),
            ("/Shop/pqc-without-tls13", "none"),
        ] {
            let reference = ObjectRef::new("ltm/profile/client-ssl", path);
            let found = loaded.observation(&reference).unwrap();
            assert_eq!(
                found.field("server-name").value(),
                Some(&Value::from(expected)),
                "{source} {path}"
            );
            // A view exposes the field as text and does not make it a link.
            assert_eq!(
                loaded.get(&reference).unwrap().value("server-name"),
                Some(&Value::from(expected)),
                "{source} {path}"
            );
        }
    }
}

#[test]
fn client_ssl_options_retain_the_reported_flags_and_saved_omissions() {
    let read = Read::kind("ltm/profile/client-ssl");
    let profile = |path| ObjectRef::new("ltm/profile/client-ssl", path);
    let legacy = profile("/Shop/legacy");
    for (source, loaded) in [
        ("REST", view(rest(|_| ()), &read)),
        ("tmsh", view(TmshCodec::new(Shell(LISTED_PROFILES)), &read)),
        ("archive", view(archive(&FILES), &read)),
    ] {
        for (reference, expected) in [
            (
                profile("/Shop/pqc"),
                &[
                    "dont-insert-empty-fragments",
                    "no-tlsv1.1",
                    "no-tlsv1",
                    "no-ssl",
                ][..],
            ),
            (
                profile("/Shop/pqc-without-tls13"),
                &["dont-insert-empty-fragments", "no-tlsv1.3"][..],
            ),
        ] {
            let observation = loaded.observation(&reference).unwrap();
            let options = observation.field("options");
            // The current model keeps the flag set in one text value. Compare
            // the members because the carriers need not write the same order.
            let Some(Value::Text(text)) = options.value() else {
                panic!("{source} {reference}: expected the reported option text");
            };
            let flags = text.trim().trim_start_matches('{').trim_end_matches('}');
            assert_eq!(
                flags.split_whitespace().collect::<BTreeSet<_>>(),
                expected.iter().copied().collect(),
                "{source} {reference}"
            );
        }
        // The saved legacy stanza leaves options to its parent, whereas the
        // connected sources report a value in their full-property replies.
        assert_eq!(
            loaded
                .observation(&legacy)
                .unwrap()
                .field("options")
                .value()
                .is_some(),
            source != "archive",
            "{source}"
        );
    }
}

/// One source for more than one load.
#[derive(Clone)]
struct Shared(Arc<dyn Source>);

impl Shared {
    fn new(source: impl Source + 'static) -> Self {
        Self(Arc::new(source))
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Shared")
    }
}

impl Source for Shared {
    fn identity(&self, call: &Call) -> Result<bigip_adaptor::DeviceIdentity, Problem> {
        self.0.identity(call)
    }

    fn read(
        &self,
        call: &Call,
        plan: &bigip_adaptor::ReadPlan,
    ) -> Result<bigip_adaptor::Batch, Problem> {
        self.0.read(call, plan)
    }
}

/// Puts each setting on its own line, as BIG-IP does.
fn lines(source: &str) -> String {
    source.replace(" ;", "\n")
}

fn from_text(source: &str) -> Vec<String> {
    let text: &'static str = Box::leak(lines(source).into_boxed_str());
    summary(&profiles(&Shared::new(saved(text))))
}

#[test]
fn a_source_without_the_definition_does_not_decide_post_quantum() {
    let group = "ltm cipher group /Common/pqc { ; allow { ; /Common/pqc { } ; } ; }\n\
                 ltm cipher rule /Common/pqc { ; dh-groups X25519MLKEM768 ; }\n";
    let parent = "ltm profile client-ssl /Common/a { ; defaults-from /Common/elsewhere ; }";
    assert_eq!(from_text(parent), ["client /Common/a unknown None"]);

    // The options come from a factory profile, and TLS 1.3 is not in all of
    // them.
    let options = "ltm profile client-ssl /Common/a { ; cipher-group /Common/pqc ; }\n";
    assert_eq!(
        from_text(&format!("{group}{options}")),
        ["client /Common/a /Common/pqc None"]
    );
    let explicit = "ltm profile client-ssl /Common/a { ; cipher-group /Common/pqc ; options { no-sslv3 } ; }\n";
    assert_eq!(from_text(explicit), ["client /Common/a /Common/pqc None"]);
    assert_eq!(
        from_text(&format!("{group}{explicit}")),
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
        let text: &'static str = Box::leak(lines(&source).into_boxed_str());
        profiles(&Shared::new(saved(text)))[0].post_quantum.clone()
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
        from_text(source),
        [
            "server /Common/a unknown None",
            "server /Common/b unknown None",
        ]
    );
}

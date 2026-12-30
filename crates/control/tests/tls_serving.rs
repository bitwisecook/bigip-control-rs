// Copyright (C) 2026 James Deucker (bitwisecook) <me@bitwisecook.org>
// SPDX-License-Identifier: MIT

#![cfg(not(target_family = "wasm"))]

use std::{
    io,
    net::{SocketAddr, TcpListener},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, UNIX_EPOCH},
};

use bigip_conf_tree::value::ObjectPath;
use bigip_control::{
    files::Digest,
    tls::{
        rollout::{
            ConfiguredInventory, ConfiguredSelection, LeafIdentity, RequiredSelection, Rollout,
            SelectionStatus, Selector, ServingPath, verify_rollout,
        },
        serving::{self, Attribution},
    },
    transport::https::{CaCertificates, handshake::InspectionError},
};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};

fn serve(
    certificate: Vec<u8>,
    key: &KeyPair,
) -> (SocketAddr, JoinHandle<(SocketAddr, Option<String>)>) {
    let config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.into()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into()),
        )
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, remote) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut session = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        while session.is_handshaking() {
            session.complete_io(&mut stream).unwrap();
        }
        (remote, session.server_name().map(str::to_owned))
    });
    (endpoint, server)
}

struct Fixture {
    roots: CaCertificates,
    key: KeyPair,
    fallback: Vec<u8>,
    replacement: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let mut root = CertificateParams::new(Vec::new()).unwrap();
        root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let issuer = CertifiedIssuer::self_signed(root, KeyPair::generate().unwrap()).unwrap();
        let roots = CaCertificates::from_pem(issuer.pem()).unwrap();
        let key = KeyPair::generate().unwrap();
        let certificate = |serial: u64| {
            let mut params = CertificateParams::new(vec!["localhost".into()]).unwrap();
            params.serial_number = Some(serial.into());
            params.signed_by(&key, &issuer).unwrap().der().to_vec()
        };
        let fallback = certificate(127);
        let replacement = certificate(128);
        Self {
            roots,
            key,
            fallback,
            replacement,
        }
    }

    fn rollout(&self) -> Rollout {
        let start = bigip_control::clock::wall_time()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        Rollout {
            generation: "order-1".into(),
            scope_revision: Digest::of(b"reviewed fleet scope"),
            expected_leaf: LeafIdentity {
                serial: "80".into(),
                sha256: Digest::of(&self.replacement),
            },
            evidence_not_before: start,
            leaf_expires_at: start + 60,
            max_evidence_age: 60,
            required: vec![RequiredSelection {
                path: ServingPath {
                    member: "lab2".into(),
                    listener: ObjectPath::parse_qualified("/Common/checkout").unwrap(),
                    selector: Selector::IRule(
                        ObjectPath::parse_qualified("/Common/choose_tls").unwrap(),
                    ),
                    server_name: Some("localhost".into()),
                },
                selector_digest: Digest::of(b"reviewed selection"),
                verification_name: "localhost".into(),
                trust_revision: serving::trust_revision(&self.roots),
            }],
        }
    }
}

#[test]
fn live_receipts_hold_wrong_leaf_and_unverified_attribution_then_verify() {
    let fixture = Fixture::new();
    let rollout = fixture.rollout();
    let path = &rollout.required[0].path;
    let selector_digest = &rollout.required[0].selector_digest;
    for (serial, member, selector, status) in [
        (
            127,
            Some("lab2"),
            Some(selector_digest),
            SelectionStatus::WrongServedLeaf,
        ),
        (
            128,
            None,
            Some(selector_digest),
            SelectionStatus::UnverifiedMember,
        ),
        (128, Some("lab2"), None, SelectionStatus::UnverifiedSelector),
        (
            128,
            Some("lab2"),
            Some(selector_digest),
            SelectionStatus::Verified,
        ),
    ] {
        let cert = if serial == 128 {
            &fixture.replacement
        } else {
            &fixture.fallback
        };
        let (endpoint, server) = serve(cert.clone(), &fixture.key);
        let mut local = None;
        let receipt = serving::observe(
            &rollout,
            path,
            endpoint,
            &fixture.roots,
            Duration::from_secs(3),
            |socket| {
                assert_eq!(socket.peer_addr(), endpoint);
                assert!(socket.remaining().is_ok());
                local = Some(socket.local_addr());
                Ok(Attribution {
                    member: member.map(str::to_owned),
                    selector_digest: selector.cloned(),
                })
            },
        )
        .unwrap();
        assert_eq!(
            server.join().unwrap(),
            (local.unwrap(), Some("localhost".into()))
        );
        assert_eq!(receipt.generation, "order-1");
        assert_eq!(receipt.scope_revision, rollout.scope_revision);
        assert!(receipt.chain_verified && receipt.fresh_handshake);
        assert_eq!(receipt.leaf.as_ref().unwrap().serial, format!("{serial:x}"));
        let inventory = ConfiguredInventory {
            scope_revision: rollout.scope_revision.clone(),
            complete: true,
            selections: vec![ConfiguredSelection {
                path: path.clone(),
                observed_at: receipt.observed_at,
                selector_digest: Some(selector_digest.clone()),
                leaf: Some(rollout.expected_leaf.clone()),
            }],
        };
        let report = verify_rollout(
            &rollout,
            &inventory,
            std::slice::from_ref(&receipt),
            receipt.observed_at,
        );
        assert_eq!(report.selections[0].status, status);
        assert_eq!(report.complete(), status == SelectionStatus::Verified);
    }
}

#[test]
fn default_path_has_no_sni_and_rejects_an_out_of_scope_or_invalid_selector() {
    let fixture = Fixture::new();
    let mut rollout = fixture.rollout();
    let mut path = rollout.required[0].path.clone();
    path.selector = Selector::DefaultProfile;
    assert!(matches!(
        serving::observe(&rollout, &path, "127.0.0.1:1".parse().unwrap(), &fixture.roots, Duration::from_secs(3),
            |_| panic!("unexpected inspection")),
        Err(InspectionError::Inspection(error)) if error.kind() == io::ErrorKind::InvalidInput
    ));
    rollout.required[0].path = path.clone();
    assert!(matches!(
        serving::observe(&rollout, &path, "127.0.0.1:1".parse().unwrap(), &fixture.roots, Duration::from_secs(3),
            |_| panic!("unexpected inspection")),
        Err(InspectionError::Inspection(error)) if error.kind() == io::ErrorKind::InvalidInput
    ));
    path.server_name = None;
    rollout.required[0].path = path.clone();
    let (endpoint, server) = serve(fixture.replacement, &fixture.key);
    serving::observe(
        &rollout,
        &path,
        endpoint,
        &fixture.roots,
        Duration::from_secs(3),
        |_| {
            Ok(Attribution {
                member: None,
                selector_digest: None,
            })
        },
    )
    .unwrap();
    assert_eq!(server.join().unwrap().1, None);
}

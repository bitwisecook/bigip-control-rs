// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Private certificate authorities, against a TLS server on this host.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use bigip_transport::HttpRequest;
use bigip_transport_https::handshake::{self, Sni};
use bigip_transport_https::{CaCertificates, Error, Https, Options};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::{CertificateError, pki_types::PrivateKeyDer};

type Authority = CertifiedIssuer<'static, KeyPair>;

fn authority() -> Authority {
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap()
}

/// A server with a certificate for `localhost`. It gives its port and counts
/// the requests that it reads.
fn serve(issuer: &Authority) -> (u16, Arc<AtomicUsize>) {
    let (config, _) = server_config(issuer);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let session = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut stream = rustls::StreamOwned::new(session, stream.unwrap());
            let ended = BufReader::new(&mut stream)
                .lines()
                .map_while(Result::ok)
                .any(|line| line.is_empty());
            if ended {
                count.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok",
                );
                stream.conn.send_close_notify();
                let _ = stream.flush();
            }
        }
    });
    (port, requests)
}

fn server_config(issuer: &Authority) -> (Arc<rustls::ServerConfig>, Vec<u8>) {
    let key = KeyPair::generate().unwrap();
    let certificate = CertificateParams::new(vec!["localhost".into()])
        .unwrap()
        .signed_by(&key, issuer)
        .unwrap();
    let config = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![certificate.der().clone()],
                PrivateKeyDer::Pkcs8(key.serialize_der().into()),
            )
            .unwrap(),
    );
    (config, certificate.der().to_vec())
}

fn trusting(ca: CaCertificates) -> Options {
    Options {
        ca: Some(ca),
        ..Options::default()
    }
}

fn read(host: &str, port: u16, options: &Options) -> Result<Vec<u8>, bigip_call::Problem> {
    use bigip_transport::HttpExchange;
    let https = Https::new(&format!("{host}:{port}"), options).unwrap();
    assert!(https.protects_secrets());
    https
        .exchange(&bigip_call::Call::new(), &HttpRequest::new("GET", "/"))
        .map(|reply| reply.body)
}

#[test]
fn only_the_private_authority_is_trusted() {
    let ours = authority();
    let other = authority();
    let (port, requests) = serve(&ours);
    let trusted = trusting(CaCertificates::from_pem(ours.pem()).unwrap());
    assert_eq!(read("localhost", port, &trusted).unwrap(), b"ok");
    let both = [other.pem(), ours.pem()].concat();
    let both = trusting(CaCertificates::from_pem(both).unwrap());
    assert_eq!(read("localhost", port, &both).unwrap(), b"ok");
    assert_eq!(requests.load(Ordering::SeqCst), 2);

    let refused = |host: &str, options: &Options, reason: &str| {
        let problem = read(host, port, options).unwrap_err();
        assert_eq!(problem.code, "bigip.transport.certificate");
        assert_eq!(problem.class, bigip_call::Class::Integrity);
        assert_eq!(problem.delivery, bigip_call::Delivery::NotSent);
        assert!(!problem.retryable());
        let start = format!("the certificate of {host}:{port} is not trusted: ");
        assert!(problem.message.starts_with(&start), "{}", problem.message);
        assert!(problem.message.contains(reason), "{}", problem.message);
    };
    let unknown = "no trusted certificate authority signed it";
    let stranger = trusting(CaCertificates::from_pem(other.pem()).unwrap());
    refused("localhost", &stranger, unknown);
    refused("localhost", &Options::default(), unknown);
    refused("127.0.0.1", &trusted, "not valid for name");
    assert_eq!(requests.load(Ordering::SeqCst), 2);
}

#[test]
fn a_source_without_a_certificate_is_an_error_that_hides_its_content() {
    let folder = std::env::temp_dir().join(format!("bigip-ca-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let key = KeyPair::generate().unwrap().serialize_pem();
    let damaged = "-----BEGIN CERTIFICATE-----\nAAECAw==\n-----END CERTIFICATE-----\n";
    let open = "-----BEGIN CERTIFICATE-----\nAAECAw==\n";
    for (name, content, reason) in [
        ("missing.pem", None, "cannot be read"),
        ("empty.pem", Some(""), "has no PEM certificate"),
        ("text.pem", Some("hunter2"), "has no PEM certificate"),
        ("key.pem", Some(key.as_str()), "has no PEM certificate"),
        ("damaged.pem", Some(damaged), "is damaged"),
        ("open.pem", Some(open), "is damaged"),
    ] {
        let path = folder.join(name);
        if let Some(content) = content {
            std::fs::write(&path, content).unwrap();
        }
        let error = CaCertificates::from_file(&path).unwrap_err();
        let message = error.problem().message;
        assert_eq!(error.problem().code, "bigip.connection.ca");
        assert!(message.contains(path.to_str().unwrap()), "{message}");
        assert!(message.contains(reason), "{message}");
        for line in content.unwrap_or_default().lines() {
            assert!(!message.contains(line), "{message}");
        }
        if let Some(content) = content {
            assert!(CaCertificates::from_pem(content).is_err());
        }
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_authorities_need_verification_and_one_source() {
    let pem = authority().pem();
    let options = Options {
        verify_tls: false,
        ..trusting(CaCertificates::from_pem(&pem).unwrap())
    };
    assert!(matches!(
        Https::new("localhost:443", &options),
        Err(Error::Ca(_))
    ));
    let file = std::path::Path::new("ca.pem");
    assert!(CaCertificates::from_options(Some(file), Some(pem.as_bytes())).is_err());
    assert!(
        CaCertificates::from_options(None, Some(pem.as_bytes()))
            .unwrap()
            .is_some()
    );
    assert!(CaCertificates::from_options(None, None).unwrap().is_none());
}

fn receive_handshake(
    config: &Arc<rustls::ServerConfig>,
) -> (SocketAddr, JoinHandle<Option<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let config = Arc::clone(config);
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut session = rustls::ServerConnection::new(config).unwrap();
        while session.is_handshaking() {
            if session.complete_io(&mut stream).is_err() {
                break;
            }
        }
        session.server_name().map(str::to_owned)
    });
    (endpoint, server)
}

#[test]
fn serving_probe_verifies_named_and_default_handshakes() {
    let issuer = authority();
    let other = authority();
    let (config, leaf) = server_config(&issuer);
    let trusted = CaCertificates::from_pem([issuer.pem(), other.pem()].concat()).unwrap();
    let reordered =
        CaCertificates::from_pem([other.pem(), issuer.pem(), other.pem()].concat()).unwrap();

    let (endpoint, server) = receive_handshake(&config);
    let named = handshake::verify(
        endpoint,
        "localhost",
        Sni::Send,
        &trusted,
        Duration::from_secs(3),
    )
    .unwrap();
    assert_eq!(server.join().unwrap().as_deref(), Some("localhost"));
    assert_eq!(named.endpoint, endpoint);
    assert_eq!(named.verified_name, "localhost");
    assert_eq!(named.sni, Sni::Send);
    assert_eq!(named.leaf_der, leaf);

    let (endpoint, server) = receive_handshake(&config);
    let default = handshake::verify(
        endpoint,
        "localhost",
        Sni::Omit,
        &reordered,
        Duration::from_secs(3),
    )
    .unwrap();
    assert_eq!(server.join().unwrap(), None);
    assert_eq!(default.sni, Sni::Omit);
    assert_eq!(default.leaf_der, leaf);
    assert_eq!(default.trust_roots_sha256, named.trust_roots_sha256);
}

#[test]
fn serving_probe_rejects_an_unknown_issuer_or_mismatched_name_without_sni() {
    let issuer = authority();
    let (config, _) = server_config(&issuer);
    let trusted = CaCertificates::from_pem(issuer.pem()).unwrap();
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Unrelated root");
    let other = CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap();
    let untrusted = CaCertificates::from_pem(other.pem()).unwrap();
    for (name, roots) in [("localhost", &untrusted), ("wrong.example", &trusted)] {
        let (endpoint, server) = receive_handshake(&config);
        let error = handshake::with_verified_connection(
            endpoint,
            name,
            Sni::Omit,
            roots,
            Duration::from_secs(3),
            |_| -> io::Result<()> { panic!("inspect ran on an unverified connection") },
        )
        .unwrap_err();
        assert_eq!(server.join().unwrap(), None);
        let handshake::InspectionError::Probe(handshake::Error::Handshake(error)) = error else {
            panic!("expected TLS verification failure: {error}");
        };
        let cause = error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<rustls::Error>());
        assert!(
            matches!(
                (name, cause),
                (
                    "localhost",
                    Some(rustls::Error::InvalidCertificate(
                        CertificateError::UnknownIssuer
                    ))
                ) | (
                    "wrong.example",
                    Some(rustls::Error::InvalidCertificate(
                        CertificateError::NotValidForName
                            | CertificateError::NotValidForNameContext { .. }
                    ))
                )
            ),
            "{error:?}"
        );
    }
}

#[test]
fn serving_probe_times_out_against_a_stalled_peer() {
    let issuer = authority();
    let trusted = CaCertificates::from_pem(issuer.pem()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    // A listening socket accepts the TCP connection into the backlog without replying to TLS.
    let error = handshake::verify(
        endpoint,
        "localhost",
        Sni::Send,
        &trusted,
        Duration::from_millis(100),
    )
    .unwrap_err();
    let handshake::Error::Handshake(error) = error else {
        panic!("expected handshake timeout: {error}");
    };
    assert!(matches!(
        error.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ));
}

const APPROVED_HEAD: &[u8] =
    b"HEAD / HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n";
const RESPONSE_HEAD: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";

#[test]
fn live_inspection_matches_the_socket_and_can_use_the_same_verified_session() {
    let issuer = authority();
    let trusted = CaCertificates::from_pem(issuer.pem()).unwrap();
    let (config, expected_leaf) = server_config(&issuer);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let (send_tuple, observe_tuple) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (tcp, client) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        tcp.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
        send_tuple
            .send((client, tcp.local_addr().unwrap()))
            .unwrap();
        let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), tcp);
        let mut request = vec![0; APPROVED_HEAD.len()];
        tls.read_exact(&mut request).unwrap();
        assert_eq!(request, APPROVED_HEAD);
        assert_eq!(tls.conn.server_name(), None);
        tls.write_all(RESPONSE_HEAD).unwrap();
        tls.flush().unwrap();

        // The socket stays open to return the response, then closes at scope exit.
        match tls.read(&mut [0]) {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
            result => panic!("expected the scoped TLS connection to close: {result:?}"),
        }
    });

    let (evidence, tuple) = handshake::with_verified_connection(
        endpoint,
        "localhost",
        Sni::Omit,
        &trusted,
        Duration::from_secs(3),
        |live| -> io::Result<_> {
            let tuple = observe_tuple.recv_timeout(live.remaining()?).unwrap();
            assert_eq!(tuple, (live.local_addr(), live.peer_addr()));
            assert_eq!(live.observation().leaf_der, expected_leaf);
            live.write_all(APPROVED_HEAD)?;
            live.flush()?;
            let mut response = vec![0; RESPONSE_HEAD.len()];
            live.read_exact(&mut response)?;
            assert_eq!(response, RESPONSE_HEAD);
            Ok(tuple)
        },
    )
    .unwrap();
    assert_eq!(tuple.1, endpoint);
    assert_eq!(evidence.leaf_der, expected_leaf);
    server.join().unwrap();
}

#[test]
fn a_live_inspection_refusal_is_distinct_from_a_late_success() {
    let issuer = authority();
    let trusted = CaCertificates::from_pem(issuer.pem()).unwrap();
    let (config, _) = server_config(&issuer);

    let (endpoint, server) = receive_handshake(&config);
    let error = handshake::with_verified_connection(
        endpoint,
        "localhost",
        Sni::Send,
        &trusted,
        Duration::from_secs(3),
        |_| Err::<(), _>(io::Error::other("connection row was ambiguous")),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        handshake::InspectionError::Inspection(error)
            if error.to_string() == "connection row was ambiguous"
    ));
    server.join().unwrap();

    let (endpoint, server) = receive_handshake(&config);
    let error = handshake::with_verified_connection(
        endpoint,
        "localhost",
        Sni::Send,
        &trusted,
        Duration::from_secs(1),
        |live| -> io::Result<()> {
            let (_sender, receiver) = mpsc::channel::<()>();
            assert_eq!(
                receiver.recv_timeout(live.remaining()? + Duration::from_millis(10)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            assert_eq!(
                live.write(b"late data").unwrap_err().kind(),
                io::ErrorKind::TimedOut
            );
            Ok(())
        },
    )
    .unwrap_err();
    assert!(matches!(error, handshake::InspectionError::Deadline));
    server.join().unwrap();
}

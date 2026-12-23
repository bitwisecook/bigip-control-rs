// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Private certificate authorities, against a TLS server on this host.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bigip_transport::HttpRequest;
use bigip_transport_https::{CaCertificates, Error, Https, Options};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::pki_types::PrivateKeyDer;

type Authority = CertifiedIssuer<'static, KeyPair>;

fn authority() -> Authority {
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap()
}

/// A server with a certificate for `localhost`. It gives its port and counts
/// the requests that it reads.
fn serve(issuer: &Authority) -> (u16, Arc<AtomicUsize>) {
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

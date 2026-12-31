// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![cfg(feature = "http-probe")]

use std::{convert::Infallible, future::poll_fn, net::SocketAddr, sync::Arc, time::Duration};

use bigip_transport_https::{
    CaCertificates,
    probe::{self, Error, Protocol, Request, Source, Trust, TrustEvidence, Verb},
};
use bytes::Bytes;
use http::{Response, StatusCode};
use http_body_util::Empty;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

fn request(endpoint: SocketAddr, protocol: Protocol) -> Request {
    Request {
        endpoint,
        protocol,
        source: Source {
            vantage: "client-vlan".into(),
            scope_revision: "enrolled test origin".into(),
        },
        authority: "probe.example.test".parse().unwrap(),
        resource: probe::origin_path("/health?check=1").unwrap(),
        http_host: None,
        verb: Verb::Head,
        trust: Trust::Plain,
        timeout: Duration::from_secs(3),
    }
}

async fn read_head(stream: &mut tokio::net::TcpStream) -> String {
    let mut buffer = Vec::new();
    while !buffer.ends_with(b"\r\n\r\n") {
        assert!(buffer.len() < 4096);
        buffer.push(stream.read_u8().await.unwrap());
    }
    String::from_utf8(buffer).unwrap()
}

#[tokio::test]
async fn blocking_probe_can_run_from_an_entered_runtime() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let listener = TcpListener::from_std(listener).unwrap();
                let (mut stream, _) = timeout(Duration::from_secs(3), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                let request = timeout(Duration::from_secs(3), read_head(&mut stream))
                    .await
                    .unwrap();
                assert!(request.starts_with("HEAD /health?check=1 HTTP/1.1\r\n"));
                stream
                    .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
            });
    });
    let evidence = probe::observe_blocking(request(endpoint, Protocol::Http11)).unwrap();
    assert_eq!(evidence.status, StatusCode::NO_CONTENT);
    assert_eq!(evidence.peer, endpoint);
    server.join().unwrap();
}

#[tokio::test]
async fn exact_http1_versions_and_bounded_headers_without_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for (sent, version) in [
            ("1.0", "HTTP/1.0"),
            ("1.1", "HTTP/1.1"),
            ("1.1", "HTTP/1.0"),
        ] {
            let (mut socket, local) = listener.accept().await.unwrap();
            let wire = read_head(&mut socket).await.to_ascii_lowercase();
            assert!(wire.starts_with(&format!("head /health?check=1 http/{sent}\r\n")));
            assert!(wire.contains("\r\nhost: logical.example.test\r\n"));
            socket.write_all(format!(
                "{version} 302 Found\r\nLocation: http://127.0.0.1:{}/should-not-follow\r\nSet-Cookie: fixture=private\r\nServer-Timing: total;dur=2\r\nContent-Length: 0\r\n\r\n",
                address.port()
            ).as_bytes()).await.unwrap();
            assert_ne!(local.port(), address.port());
        }
        assert!(
            timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
    });

    let mut input = request(address, Protocol::Http10);
    input.http_host = Some("logical.example.test".parse().unwrap());
    for protocol in [Protocol::Http10, Protocol::Http11] {
        input.protocol = protocol;
        let observed = probe::observe(&input).await.unwrap();
        assert_eq!(observed.requested, protocol);
        assert_eq!(observed.observed, protocol);
        assert_eq!(observed.peer, address);
        assert!(observed.local.is_some());
        assert_eq!(observed.source, input.source);
        assert_eq!(observed.status, StatusCode::FOUND);
        assert_eq!(observed.trust, TrustEvidence::Plain);
        assert_eq!(observed.headers.len(), 2);
        assert!(
            observed
                .headers
                .iter()
                .any(|(name, value)| name == "server-timing" && value == "total;dur=2")
        );
    }
    assert!(matches!(probe::observe(&input).await, Err(Error::Protocol)));
    server.await.unwrap();
}

#[tokio::test]
async fn invalid_input_stops_before_a_tcp_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let mut input = request(address, Protocol::Http11);
    for resource in [
        "//other.example/",
        "https://other.example/",
        "/ready#anchor",
        "/\\other",
    ] {
        assert!(probe::origin_path(resource).is_err());
    }
    input.authority = "127.0.0.2".parse().unwrap();
    assert!(matches!(
        probe::observe(&input).await,
        Err(Error::Invalid(_))
    ));
    input.authority = "probe.example.test".parse().unwrap();
    input.protocol = Protocol::Http3;
    assert!(matches!(
        probe::observe(&input).await,
        Err(Error::Invalid(_))
    ));
    assert!(
        timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn http2_prior_knowledge_uses_pinned_origin() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let service = service_fn(|request: http::Request<hyper::body::Incoming>| async move {
            assert_eq!(request.version(), http::Version::HTTP_2);
            assert_eq!(
                request.uri().authority().unwrap().as_str(),
                "probe.example.test"
            );
            assert_eq!(request.uri().path(), "/health");
            Ok::<_, Infallible>(
                Response::builder()
                    .status(204)
                    .body(Empty::<Bytes>::new())
                    .unwrap(),
            )
        });
        let result = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
            .serve_connection(TokioIo::new(socket), service)
            .await;
        // A probe intentionally closes its connection after the response headers.
        if let Err(error) = result {
            assert!(
                error.is_canceled() || error.is_incomplete_message() || error.is_closed(),
                "{error}"
            );
        }
    });
    let observed = probe::observe(&request(address, Protocol::Http2))
        .await
        .unwrap();
    assert_eq!(observed.observed, Protocol::Http2);
    assert_eq!(observed.status, StatusCode::NO_CONTENT);
    timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}

struct Certificates {
    leaf: CertificateDer<'static>,
    key: KeyPair,
    roots: CaCertificates,
}

impl Certificates {
    fn new() -> Self {
        let mut root = CertificateParams::new(Vec::new()).unwrap();
        root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let issuer = CertifiedIssuer::self_signed(root, KeyPair::generate().unwrap()).unwrap();
        let key = KeyPair::generate().unwrap();
        let leaf = CertificateParams::new(vec!["probe.example.test".into()])
            .unwrap()
            .signed_by(&key, &issuer)
            .unwrap()
            .der()
            .clone();
        Self {
            leaf,
            key,
            roots: CaCertificates::from_pem(issuer.pem()).unwrap(),
        }
    }

    fn server(&self, alpn: &[u8]) -> rustls::ServerConfig {
        let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![self.leaf.clone()],
            PrivatePkcs8KeyDer::from(self.key.serialize_der()).into(),
        )
        .unwrap();
        tls.alpn_protocols = vec![alpn.to_vec()];
        tls
    }

    fn pinned_trust(&self) -> Trust {
        Trust::Tls {
            roots: Some(self.roots.clone()),
            leaf_sha256: Some(Sha256::digest(self.leaf.as_ref()).into()),
        }
    }
}

async fn shared_port(config: quinn::ServerConfig) -> (TcpListener, quinn::Endpoint) {
    // The TCP listener detects fallback at the exact QUIC destination.
    // Kernels allocate ephemeral ports separately for TCP and UDP.
    for _ in 0..16 {
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = tcp.local_addr().unwrap();
        match quinn::Endpoint::server(config.clone(), address) {
            Ok(endpoint) => return (tcp, endpoint),
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {}
            Err(error) => panic!("cannot bind the HTTP/3 fixture at {address}: {error}"),
        }
    }
    panic!("cannot reserve a loopback port for both HTTP/3 and its TCP fallback check");
}

#[tokio::test]
async fn verified_http3_evidence_and_no_tcp_fallback() {
    let cert = Certificates::new();
    let config = quinn::ServerConfig::with_crypto(Arc::new(
        quinn::crypto::rustls::QuicServerConfig::try_from(cert.server(b"h3")).unwrap(),
    ));
    let (tcp, endpoint) = shared_port(config).await;
    let address = endpoint.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let incoming = endpoint.accept().await.unwrap();
        let conn = incoming.await.unwrap();
        let mut h3 = h3::server::builder()
            .build::<_, Bytes>(h3_quinn::Connection::new(conn))
            .await
            .unwrap();
        let (request, mut stream) = h3
            .accept()
            .await
            .unwrap()
            .unwrap()
            .resolve_request()
            .await
            .unwrap();
        assert_eq!(request.method(), http::Method::HEAD);
        assert_eq!(
            request.uri().authority().unwrap().as_str(),
            "probe.example.test"
        );
        assert_eq!(request.uri().path(), "/health");
        stream
            .send_response(
                Response::builder()
                    .status(204)
                    .header("server-timing", "h3;dur=2")
                    .body(())
                    .unwrap(),
            )
            .await
            .unwrap();
        stream.finish().await.unwrap();
        let _ = h3.accept().await;
    });
    let mut input = request(address, Protocol::Http3);
    input.trust = cert.pinned_trust();
    let evidence = probe::observe(&input).await.unwrap();
    assert_eq!(evidence.observed, Protocol::Http3);
    assert_eq!(evidence.peer, address);
    assert_eq!(evidence.status, 204);
    assert_eq!(
        evidence.trust,
        TrustEvidence::Verified {
            name: "probe.example.test".into(),
            leaf_sha256: Sha256::digest(cert.leaf.as_ref()).into(),
            roots_sha256: Some(bigip_transport_https::handshake::trust_roots_fingerprint(
                &cert.roots
            )),
        }
    );
    assert_eq!(
        evidence.headers,
        [("server-timing".into(), "h3;dur=2".into())]
    );
    server.await.unwrap();

    input.timeout = Duration::from_millis(150);
    let (result, clear) = tokio::join!(
        probe::observe(&input),
        timeout(Duration::from_millis(300), tcp.accept())
    );
    assert!(matches!(result, Err(Error::Deadline | Error::Quic(_))));
    assert!(clear.is_err(), "HTTP/3 contacted the TCP listener");

    let backend = tokio::spawn(async move {
        let (mut socket, _) = tcp.accept().await.unwrap();
        assert!(
            read_head(&mut socket)
                .await
                .starts_with("HEAD /health?check=1 HTTP/1.1")
        );
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
    });
    let control = probe::observe(&request(address, Protocol::Http11))
        .await
        .unwrap();
    assert_eq!(control.peer, address);
    assert_eq!(control.status, StatusCode::OK);
    backend.await.unwrap();
}

#[tokio::test]
async fn wrong_quic_pin_sends_no_http_request() {
    let cert = Certificates::new();
    let config = quinn::ServerConfig::with_crypto(Arc::new(
        quinn::crypto::rustls::QuicServerConfig::try_from(cert.server(b"h3")).unwrap(),
    ));
    let endpoint = quinn::Endpoint::server(config, "127.0.0.1:0".parse().unwrap()).unwrap();
    let address = endpoint.local_addr().unwrap();
    let server = tokio::spawn(async move {
        // The rejected client may close while the server is completing the handshake.
        if let Ok(conn) = endpoint.accept().await.unwrap().await {
            assert!(
                conn.accept_bi().await.is_err(),
                "a request stream was opened"
            );
        }
    });
    let mut input = request(address, Protocol::Http3);
    input.trust = Trust::Tls {
        roots: Some(cert.roots),
        leaf_sha256: Some([0; 32]),
    };
    assert!(matches!(probe::observe(&input).await, Err(Error::Leaf)));
    timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn dropped_or_expired_probe_closes_its_tcp_connection() {
    for cancel in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (request_seen, seen) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            read_head(&mut stream).await;
            request_seen.send(()).unwrap();
            let mut byte = [0];
            assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
        });
        let mut input = request(address, Protocol::Http11);
        input.timeout = Duration::from_millis(300);
        let mut operation = Box::pin(probe::observe(&input));
        if cancel {
            tokio::select! {
                result = poll_fn(|cx| operation.as_mut().poll(cx)) => panic!("unexpected early result {result:?}"),
                result = seen => result.unwrap(),
            }
            drop(operation);
        } else {
            assert!(matches!(operation.await, Err(Error::Deadline)));
        }
        timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
    }
}

#[tokio::test]
async fn verifies_http2_tls_on_the_pinned_socket() {
    let certificate = Certificates::new();
    let accept = tokio_rustls::TlsAcceptor::from(Arc::new(certificate.server(b"h2")));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (socket, local) = listener.accept().await.unwrap();
        let tls = accept.accept(socket).await.unwrap();
        let service = service_fn(|request: http::Request<hyper::body::Incoming>| async move {
            assert_eq!(request.version(), http::Version::HTTP_2);
            assert_eq!(request.uri().scheme_str(), Some("https"));
            assert_eq!(request.method(), http::Method::GET);
            Ok::<_, Infallible>(
                Response::builder()
                    .status(200)
                    .body(Empty::<Bytes>::new())
                    .unwrap(),
            )
        });
        let result = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
            .serve_connection(TokioIo::new(tls), service)
            .await;
        if let Err(error) = result {
            assert!(
                error.is_canceled() || error.is_incomplete_message() || error.is_closed(),
                "{error}"
            );
        }
        local
    });
    let mut input = request(endpoint, Protocol::Http2);
    input.trust = certificate.pinned_trust();
    input.verb = Verb::Get;
    let observed = probe::observe(&input).await.unwrap();
    assert_eq!(observed.observed, Protocol::Http2);
    assert_eq!(observed.status, StatusCode::OK);
    assert_eq!(
        observed.trust,
        TrustEvidence::Verified {
            name: "probe.example.test".into(),
            leaf_sha256: Sha256::digest(certificate.leaf.as_ref()).into(),
            roots_sha256: Some(bigip_transport_https::handshake::trust_roots_fingerprint(
                &certificate.roots
            )),
        }
    );
    assert_eq!(
        observed.local,
        Some(
            timeout(Duration::from_secs(3), server)
                .await
                .unwrap()
                .unwrap()
        )
    );
}

#[tokio::test]
async fn tls_name_and_ca_mismatch_refuse_before_http() {
    let certificate = Certificates::new();
    let accept = tokio_rustls::TlsAcceptor::from(Arc::new(certificate.server(b"http/1.1")));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (socket, _) = listener.accept().await.unwrap();
            assert!(
                accept.accept(socket).await.is_err(),
                "unverified TLS handshake completed"
            );
        }
    });
    let mut input = request(endpoint, Protocol::Http11);
    input.trust = certificate.pinned_trust();
    input.authority = "another.example.test".parse().unwrap();
    assert!(matches!(probe::observe(&input).await, Err(Error::Tls(_))));
    input.authority = "probe.example.test".parse().unwrap();
    input.trust = Trust::Tls {
        roots: Some(Certificates::new().roots),
        leaf_sha256: None,
    };
    assert!(matches!(probe::observe(&input).await, Err(Error::Tls(_))));
    server.await.unwrap();
}

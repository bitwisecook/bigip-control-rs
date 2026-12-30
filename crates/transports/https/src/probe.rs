// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One explicitly scoped application HTTP exchange on the caller's network.

use std::{
    error::Error as StdError,
    future::poll_fn,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    thread,
    time::{Duration, SystemTime},
};

use bigip_call::{
    Advice, Class, Delivery, Problem,
    clock::{Instant, wall_time},
};
use bytes::Bytes;
use http::{
    HeaderMap, Method, Request as HttpRequest, StatusCode, Uri, Version,
    header::HOST,
    uri::{Authority, PathAndQuery},
};
use http_body_util::Empty;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName},
};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    task::JoinHandle,
};
use tokio_rustls::TlsConnector;

use crate::{CaCertificates, handshake::trust_roots_fingerprint};

const FIELD_LIMIT: u16 = u16::MAX;
const REPORTED_HEADERS: usize = 32;
const REPORTED_VALUE_BYTES: usize = 1024;

/// Select the exact response protocol. The probe never tries another.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protocol {
    /// HTTP/1.0 over TCP.
    Http10,
    /// HTTP/1.1 over TCP.
    Http11,
    /// HTTP/2 using ALPN or prior knowledge on cleartext TCP.
    Http2,
    /// HTTP/3 over QUIC.
    Http3,
}

impl Protocol {
    const fn version(self) -> Version {
        match self {
            Self::Http10 => Version::HTTP_10,
            Self::Http11 => Version::HTTP_11,
            Self::Http2 => Version::HTTP_2,
            Self::Http3 => Version::HTTP_3,
        }
    }

    /// The observed wire spelling, for logging and binding projections.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http10 => "HTTP/1.0",
            Self::Http11 => "HTTP/1.1",
            Self::Http2 => "HTTP/2",
            Self::Http3 => "HTTP/3",
        }
    }

    const fn alpn(self) -> &'static [u8] {
        match self {
            Self::Http10 | Self::Http11 => b"http/1.1",
            Self::Http2 => b"h2",
            Self::Http3 => b"h3",
        }
    }
}

/// A probe only requests response headers. A GET can still start a server response body.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verb {
    /// HEAD.
    Head,
    /// GET.
    Get,
}

impl Verb {
    const fn method(self) -> Method {
        match self {
            Self::Head => Method::HEAD,
            Self::Get => Method::GET,
        }
    }
}

/// Transport and trust of the reviewed probe. There is no unverified TLS mode.
#[derive(Clone, Debug)]
pub enum Trust {
    /// Cleartext HTTP.
    Plain,
    /// TLS with hostname or IP verification and a bounded root policy.
    Tls {
        /// Explicit exclusive roots, or the compiled Web PKI roots if absent.
        roots: Option<CaCertificates>,
        /// Optional exact leaf DER digest. Checked before any HTTP request.
        leaf_sha256: Option<[u8; 32]>,
    },
}

/// Verification actually applied to the socket that served the response.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrustEvidence {
    /// Cleartext HTTP.
    Plain,
    /// Certificate and name were verified on the live TLS or QUIC connection.
    Verified {
        /// Name or IP checked against the certificate.
        name: String,
        /// SHA-256 fingerprint of the presented DER leaf.
        leaf_sha256: [u8; 32],
        /// Fingerprint of the explicit root set, or absent for Web PKI roots.
        roots_sha256: Option<[u8; 32]>,
    },
}

/// Operator-provided names identifying the caller's vantage and approval scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Source {
    /// The vantage selected by the host. The SDK also observes the local socket address.
    pub vantage: String,
    /// The reviewed scope associated with this request.
    pub scope_revision: String,
}

/// A single pinned request. URI authority supplies the TLS verification name.
#[derive(Clone, Debug)]
pub struct Request {
    /// Caller-provided scope.
    pub source: Source,
    /// Network endpoint to dial without DNS resolution.
    pub endpoint: SocketAddr,
    /// Logical application authority, with optional port.
    pub authority: Authority,
    /// Origin-form resource. Use [`origin_path`] when decoding raw text.
    pub resource: PathAndQuery,
    /// For HTTP/1.x, a reviewed alternate Host header. Leave absent for HTTP/2 or HTTP/3.
    pub http_host: Option<Authority>,
    /// Requested HTTP version.
    pub protocol: Protocol,
    /// No request body or caller-supplied headers are sent.
    pub verb: Verb,
    /// Policy applied on the serving socket.
    pub trust: Trust,
    /// Deadline across connection, trust verification and response headers.
    pub timeout: Duration,
}

/// Owned evidence from one exchange. A non-2xx response is still an observation.
#[derive(Debug)]
pub struct Evidence {
    /// Vantage and scope provided by the caller.
    pub source: Source,
    /// Approved target address.
    pub endpoint: SocketAddr,
    /// The logical application authority used for the TLS name.
    pub authority: Authority,
    /// The reviewed HTTP Host override, when supplied.
    pub http_host: Option<Authority>,
    /// The origin-form resource.
    pub resource: PathAndQuery,
    /// Actual peer.
    pub peer: SocketAddr,
    /// Actual local address, when reported by the socket.
    pub local: Option<SocketAddr>,
    /// Requested HTTP version.
    pub requested: Protocol,
    /// Observed HTTP version.
    pub observed: Protocol,
    /// Request method.
    pub verb: Verb,
    /// TLS trust actually established, or explicit cleartext.
    pub trust: TrustEvidence,
    /// Final response status.
    pub status: StatusCode,
    /// Bounded header names and values. Cookies, Location and authorization headers are omitted.
    pub headers: Vec<(String, String)>,
    /// Start of collection.
    pub started_at: SystemTime,
    /// Elapsed time from collection start to completed response headers.
    pub headers_elapsed: Duration,
}

/// Probe failure, independent of HTTP response status.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// An invalid parameter refused before dispatch.
    #[error("{0}")]
    Invalid(&'static str),
    /// The deadline expired before a result was verified.
    #[error("HTTP probe deadline passed")]
    Deadline,
    /// The pinned socket could not be opened or read.
    #[error("could not connect to the HTTP probe endpoint")]
    Connect(#[source] io::Error),
    /// TLS roots, chain or name verification could not be established.
    #[error("HTTP probe could not establish TLS trust")]
    Tls(#[source] Box<dyn StdError + Send + Sync>),
    /// An exact certificate fingerprint did not match.
    #[error("HTTP probe peer leaf did not match the reviewed fingerprint")]
    Leaf,
    /// No exact certificate evidence was available.
    #[error("HTTP probe peer did not present a usable certificate")]
    MissingLeaf,
    /// QUIC could not establish the requested connection.
    #[error("HTTP/3 probe could not establish QUIC")]
    Quic(#[source] Box<dyn StdError + Send + Sync>),
    /// The negotiated protocol or response version was different.
    #[error("HTTP probe received a different protocol from the requested one")]
    Protocol,
    /// Reported peer differs from the enrolled endpoint.
    #[error("HTTP probe peer did not match the pinned endpoint")]
    Peer,
    /// The synchronous probe could not start or complete its native runtime.
    #[error("could not run the HTTP probe")]
    Runtime,
    /// The HTTP exchange could not be collected.
    #[error("HTTP probe did not receive complete response headers")]
    Response(#[source] Box<dyn StdError + Send + Sync>),
}

impl Error {
    /// The common SDK error record. Preserve uncertainty when a request might
    /// already have been sent, even when no response evidence could be returned.
    #[must_use]
    pub fn problem(&self) -> Problem {
        let (class, code, delivery) = match self {
            Self::Invalid(_) => (
                Class::Invalid,
                "bigip.http.probe-argument",
                Delivery::NotSent,
            ),
            Self::Deadline => (
                Class::Deadline,
                "bigip.http.probe-deadline",
                Delivery::MaybeDelivered,
            ),
            Self::Connect(_) => (
                Class::Unavailable,
                "bigip.http.probe-connect",
                Delivery::MaybeDelivered,
            ),
            Self::Tls(_) => (Class::Integrity, "bigip.http.probe-tls", Delivery::NotSent),
            Self::Leaf | Self::MissingLeaf => {
                (Class::Integrity, "bigip.http.probe-leaf", Delivery::NotSent)
            }
            Self::Quic(_) => (
                Class::Unavailable,
                "bigip.http.probe-quic",
                Delivery::NotSent,
            ),
            Self::Protocol => (
                Class::Integrity,
                "bigip.http.probe-protocol",
                Delivery::MaybeDelivered,
            ),
            Self::Peer => (
                Class::Integrity,
                "bigip.http.probe-peer",
                Delivery::MaybeDelivered,
            ),
            Self::Runtime => (
                Class::Internal,
                "bigip.http.probe-runtime",
                Delivery::MaybeDelivered,
            ),
            Self::Response(_) => (
                Class::Unavailable,
                "bigip.http.probe-response",
                Delivery::MaybeDelivered,
            ),
        };
        let mut problem =
            Problem::new(class, code, self.to_string()).operation("transport.http-probe");
        problem.delivery = delivery;
        problem.retry = Advice::Never;
        if let Self::Connect(error) = self {
            problem = problem.os_error(error.kind());
        }
        problem
    }
}

/// Validate raw origin-form input before parsing a path and query.
///
/// # Errors
/// Refuses absolute targets, authority-like paths, fragments and backslashes.
pub fn origin_path(value: &str) -> Result<PathAndQuery, Error> {
    if value.len() > 1024
        || !value.starts_with('/')
        || value.starts_with("//")
        || value.contains(['#', '\\'])
    {
        return Err(Error::Invalid(
            "HTTP probe requires an origin-form resource",
        ));
    }
    value
        .parse()
        .map_err(|_| Error::Invalid("invalid HTTP probe resource"))
}

fn authority_name(authority: &Authority) -> Result<(String, ServerName<'static>), Error> {
    let host = authority.host();
    let name = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let suffix = authority.as_str().strip_prefix(host);
    if authority.as_str().contains('@')
        || suffix != Some("") && authority.port_u16().is_none_or(|port| port == 0)
    {
        return Err(Error::Invalid("invalid HTTP probe authority"));
    }
    let verify = ServerName::try_from(name.to_owned())
        .map_err(|_| Error::Invalid("HTTP probe authority requires a DNS name or IP"))?;
    Ok((name.into(), verify))
}

struct Reviewed {
    request: HttpRequest<Empty<Bytes>>,
    name: String,
    verify: ServerName<'static>,
}

fn review(input: &Request) -> Result<Reviewed, Error> {
    let (name, verify) = authority_name(&input.authority)?;
    if input.source.vantage.trim().is_empty() || input.source.scope_revision.trim().is_empty() {
        return Err(Error::Invalid(
            "HTTP probe requires a vantage and scope revision",
        ));
    }
    if input.endpoint.port() == 0
        || input.endpoint.ip().is_unspecified()
        || input.endpoint.ip().is_multicast()
        || input.endpoint.ip() == IpAddr::V4(Ipv4Addr::BROADCAST)
        || input
            .authority
            .port_u16()
            .is_some_and(|port| port != input.endpoint.port())
        || name
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip != input.endpoint.ip())
    {
        return Err(Error::Invalid(
            "HTTP probe authority does not match the pinned endpoint",
        ));
    }
    origin_path(input.resource.as_str())?;
    let scheme = match (&input.trust, input.protocol) {
        (Trust::Plain, Protocol::Http3) => return Err(Error::Invalid("HTTP/3 requires TLS")),
        (Trust::Plain, _) => "http",
        (Trust::Tls { .. }, _) => "https",
    };
    let mut request = HttpRequest::builder()
        .method(input.verb.method())
        .version(input.protocol.version());
    if matches!(input.protocol, Protocol::Http10 | Protocol::Http11) {
        let host = input.http_host.as_ref().unwrap_or(&input.authority);
        authority_name(host)?;
        request = request
            .uri(Uri::from(input.resource.clone()))
            .header(HOST, host.as_str());
    } else {
        if input.http_host.is_some() {
            return Err(Error::Invalid("HTTP/2 and HTTP/3 use the target authority"));
        }
        let uri = Uri::builder()
            .scheme(scheme)
            .authority(input.authority.clone())
            .path_and_query(input.resource.clone())
            .build()
            .map_err(|_| Error::Invalid("invalid HTTP probe target"))?;
        request = request.uri(uri);
    }
    let request = request
        .body(Empty::new())
        .map_err(|_| Error::Invalid("invalid HTTP probe request"))?;
    Ok(Reviewed {
        request,
        name,
        verify,
    })
}

fn tls(input: &Request, roots: Option<&CaCertificates>) -> Result<ClientConfig, Error> {
    let roots = if let Some(authorities) = roots {
        authorities
            .root_store()
            .map_err(|error| Error::Tls(Box::new(error)))?
    } else {
        RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        }
    };
    let mut config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|error| Error::Tls(Box::new(error)))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    config.resumption = rustls::client::Resumption::disabled();
    config.alpn_protocols = vec![input.protocol.alpn().to_vec()];
    Ok(config)
}

fn trusted(
    name: String,
    peer_leaf: Option<&CertificateDer<'_>>,
    roots: Option<&CaCertificates>,
    leaf_pin: Option<[u8; 32]>,
) -> Result<TrustEvidence, Error> {
    let leaf = peer_leaf.ok_or(Error::MissingLeaf)?;
    let leaf_sha256 = Sha256::digest(leaf.as_ref()).into();
    if leaf_pin.is_some_and(|pin| pin != leaf_sha256) {
        return Err(Error::Leaf);
    }
    Ok(TrustEvidence::Verified {
        name,
        leaf_sha256,
        roots_sha256: roots.map(trust_roots_fingerprint),
    })
}

struct Driver(JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Quic(quinn::Endpoint);
impl Drop for Quic {
    fn drop(&mut self) {
        self.0.close(quinn::VarInt::from_u32(0), b"probe complete");
    }
}

struct SocketEvidence {
    peer: SocketAddr,
    local: Option<SocketAddr>,
    trust: TrustEvidence,
}

fn response_error(error: impl StdError + Send + Sync + 'static) -> Error {
    Error::Response(Box::new(error))
}

async fn tcp_response<S>(
    stream: S,
    request: HttpRequest<Empty<Bytes>>,
) -> Result<http::response::Parts, Error>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let stream = TokioIo::new(stream);
    let response = if request.version() == Version::HTTP_2 {
        let (mut send, driver) = hyper::client::conn::http2::Builder::new(TokioExecutor::new())
            .max_header_list_size(FIELD_LIMIT.into())
            .handshake(stream)
            .await
            .map_err(response_error)?;
        let _driver = Driver(tokio::spawn(async move {
            let _ = driver.await;
        }));
        send.send_request(request).await
    } else {
        let (mut send, driver) = hyper::client::conn::http1::Builder::new()
            .max_buf_size(FIELD_LIMIT.into())
            .max_headers(128)
            .handshake(stream)
            .await
            .map_err(response_error)?;
        let _driver = Driver(tokio::spawn(async move {
            let _ = driver.await;
        }));
        send.send_request(request).await
    }
    .map_err(response_error)?;
    Ok(response.into_parts().0)
}

async fn tcp(
    input: &Request,
    reviewed: Reviewed,
) -> Result<(SocketEvidence, http::response::Parts), Error> {
    let stream = TcpStream::connect(input.endpoint)
        .await
        .map_err(Error::Connect)?;
    let peer = stream.peer_addr().map_err(Error::Connect)?;
    if peer != input.endpoint {
        return Err(Error::Peer);
    }
    let local = Some(stream.local_addr().map_err(Error::Connect)?);
    let (trust, response) = match &input.trust {
        Trust::Plain => (
            TrustEvidence::Plain,
            tcp_response(stream, reviewed.request).await?,
        ),
        Trust::Tls { roots, leaf_sha256 } => {
            let config = tls(input, roots.as_ref())?;
            let stream = TlsConnector::from(Arc::new(config))
                .connect(reviewed.verify, stream)
                .await
                .map_err(|error| Error::Tls(Box::new(error)))?;
            let session = stream.get_ref().1;
            if session.alpn_protocol() != Some(input.protocol.alpn())
                && (input.protocol == Protocol::Http2 || session.alpn_protocol().is_some())
            {
                return Err(Error::Protocol);
            }
            let trust = trusted(
                reviewed.name,
                session.peer_certificates().and_then(|chain| chain.first()),
                roots.as_ref(),
                *leaf_sha256,
            )?;
            (trust, tcp_response(stream, reviewed.request).await?)
        }
    };
    Ok((SocketEvidence { peer, local, trust }, response))
}

async fn quic(
    input: &Request,
    reviewed: Reviewed,
) -> Result<(SocketEvidence, http::response::Parts), Error> {
    let Trust::Tls { roots, leaf_sha256 } = &input.trust else {
        return Err(Error::Invalid("HTTP/3 requires TLS"));
    };
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls(input, roots.as_ref())?)
        .map_err(|error| Error::Tls(Box::new(error)))?;
    let bind = match input.endpoint {
        SocketAddr::V4(_) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        SocketAddr::V6(_) => SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)),
    };
    let mut endpoint = Quic(quinn::Endpoint::client(bind).map_err(Error::Connect)?);
    endpoint
        .0
        .set_default_client_config(quinn::ClientConfig::new(Arc::new(crypto)));
    let connection = endpoint
        .0
        .connect(input.endpoint, &reviewed.name)
        .map_err(|error| Error::Quic(Box::new(error)))?
        .await
        .map_err(|error| Error::Quic(Box::new(error)))?;
    if connection.remote_address() != input.endpoint {
        return Err(Error::Peer);
    }
    let alpn = connection
        .handshake_data()
        .and_then(|value| {
            value
                .downcast::<quinn::crypto::rustls::HandshakeData>()
                .ok()
        })
        .and_then(|data| data.protocol);
    if alpn.as_deref() != Some(Protocol::Http3.alpn()) {
        return Err(Error::Protocol);
    }
    let chain = connection
        .peer_identity()
        .and_then(|value| value.downcast::<Vec<CertificateDer<'static>>>().ok());
    let trust = trusted(
        reviewed.name,
        chain.as_ref().and_then(|chain| chain.first()),
        roots.as_ref(),
        *leaf_sha256,
    )?;
    let (mut driver, mut send) = h3::client::builder()
        .max_field_section_size(FIELD_LIMIT.into())
        .build::<_, _, Bytes>(h3_quinn::Connection::new(connection.clone()))
        .await
        .map_err(response_error)?;
    let _driver = Driver(tokio::spawn(async move {
        let _ = poll_fn(|cx| driver.poll_close(cx)).await;
    }));
    let (parts, _) = reviewed.request.into_parts();
    let mut stream = send
        .send_request(HttpRequest::from_parts(parts, ()))
        .await
        .map_err(response_error)?;
    stream.finish().await.map_err(response_error)?;
    let response = loop {
        let response = stream.recv_response().await.map_err(response_error)?;
        if !response.status().is_informational() {
            break response;
        }
    };
    let peer = connection.remote_address();
    if peer != input.endpoint {
        return Err(Error::Peer);
    }
    let port = endpoint.0.local_addr().map_err(Error::Connect)?.port();
    let local = connection.local_ip().map(|ip| SocketAddr::new(ip, port));
    Ok((
        SocketEvidence { peer, local, trust },
        response.into_parts().0,
    ))
}

fn safe_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(name, _)| {
            matches!(
                name.as_str(),
                "alt-svc"
                    | "cache-control"
                    | "content-length"
                    | "content-type"
                    | "date"
                    | "server"
                    | "server-timing"
                    | "vary"
            )
        })
        .filter_map(|(name, value)| {
            value.to_str().ok().map(|value| {
                (
                    name.to_string(),
                    value[..value.len().min(REPORTED_VALUE_BYTES)].to_owned(),
                )
            })
        })
        .take(REPORTED_HEADERS)
        .collect()
}

/// Run one exact request on a Tokio runtime with IO and time enabled.
///
/// Returns when the final response headers have arrived. This call does not
/// follow redirects, change protocol, retry, or read the application body.
/// Its future owns the connection, so dropping it closes the probe.
///
/// # Errors
/// Refuses invalid requests before opening a socket. A failed transfer,
/// trust check, protocol check or deadline yields an error without evidence.
pub async fn observe(input: &Request) -> Result<Evidence, Error> {
    let reviewed = review(input)?;
    let start = Instant::now();
    if input.timeout.is_zero() || start.checked_add(input.timeout).is_none() {
        return Err(Error::Invalid(
            "HTTP probe requires a positive representable deadline",
        ));
    }
    let started_at = wall_time();
    let (socket, response) = tokio::time::timeout(input.timeout, async {
        if input.protocol == Protocol::Http3 {
            quic(input, reviewed).await
        } else {
            tcp(input, reviewed).await
        }
    })
    .await
    .map_err(|_| Error::Deadline)??;
    let headers_elapsed = start.elapsed();
    if headers_elapsed >= input.timeout {
        return Err(Error::Deadline);
    }
    if response.version != input.protocol.version() || response.status.is_informational() {
        return Err(Error::Protocol);
    }
    Ok(Evidence {
        source: input.source.clone(),
        endpoint: input.endpoint,
        authority: input.authority.clone(),
        http_host: input.http_host.clone(),
        resource: input.resource.clone(),
        peer: socket.peer,
        local: socket.local,
        requested: input.protocol,
        observed: input.protocol,
        verb: input.verb,
        trust: socket.trust,
        status: response.status,
        headers: safe_headers(&response.headers),
        started_at,
        headers_elapsed,
    })
}

/// Run the same one-shot probe from a synchronous caller.
///
/// A caller on an entered Tokio runtime uses a separate native thread to own
/// the temporary IO runtime. There is no process or external helper.
///
/// # Errors
/// Returns the same transport errors as [`observe`], or [`Error::Runtime`]
/// if the synchronous runtime cannot be started or fails.
pub fn observe_blocking(input: Request) -> Result<Evidence, Error> {
    fn run(input: &Request) -> Result<Evidence, Error> {
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|_| Error::Runtime)?
            .block_on(observe(input))
    }
    if tokio::runtime::Handle::try_current().is_ok() {
        return thread::Builder::new()
            .spawn(move || run(&input))
            .map_err(|_| Error::Runtime)?
            .join()
            .map_err(|_| Error::Runtime)?;
    }
    run(&input)
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The HTTPS exchange to one management origin.
//!
//! [`Https`] sends one prepared request and gives the status, the headers and
//! a bounded body. It holds no session: a driver adds its own credentials,
//! such as the token of the iControl REST driver or the cookie of the GUI.
//! It never sends a request again, and it tells a request that did not leave
//! this host from one that the device possibly got.

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use rustls::pki_types::CertificateDer;
use rustls::{CertificateError, RootCertStore};
use ureq::config::Config;
use ureq::http::header::HOST;
use ureq::http::uri::Authority;
use ureq::http::{Request, Response, Uri};
use ureq::tls::{Certificate, PemItem, RootCerts};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{ConnectionDetails, Connector, DefaultConnector, NextTimeout};

pub mod handshake;
pub mod identity;

/// Application-side HTTP probes from the caller's network vantage.
#[cfg(feature = "http-probe")]
pub mod probe;

pub use ureq::http;

/// The variable that a test sets to use a fixture on this host without a
/// verified certificate.
pub const TEST_FIXTURE: &str = "BIGIP_REST_TEST_INSECURE";

/// The limits and the trust of an exchange.
#[derive(Clone, Debug)]
pub struct Options {
    /// Verify the certificate of the device. Only a verified device gets a
    /// secret.
    pub verify_tls: bool,
    /// The only certificate authorities to trust, in place of the public
    /// ones. It needs `verify_tls`.
    pub ca: Option<CaCertificates>,
    /// The limit of one exchange. A call can make it longer for a command that
    /// takes long, with [`Call::long_exchange`].
    pub timeout: Option<Duration>,
    /// The limit to resolve the name and to connect.
    pub connect_timeout: Duration,
    /// The largest body of a reply.
    pub response_limit: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            verify_tls: true,
            ca: None,
            timeout: Some(Duration::from_secs(30)),
            connect_timeout: Duration::from_secs(5),
            response_limit: 16 * 1024 * 1024,
        }
    }
}

/// The certificates of private authorities, such as the authority of a company
/// or a lab.
#[derive(Clone)]
pub struct CaCertificates(Arc<Vec<Certificate<'static>>>);

impl fmt::Debug for CaCertificates {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "CaCertificates({})", self.0.len())
    }
}

impl CaCertificates {
    /// Reads one or more certificates from PEM text.
    ///
    /// # Errors
    /// [`Error::Ca`] if the text has no certificate, or one that is damaged.
    pub fn from_pem(pem: impl AsRef<[u8]>) -> Result<Self, Error> {
        Self::parse(pem.as_ref(), "the PEM text")
    }

    /// Reads one or more certificates from a PEM file.
    ///
    /// # Errors
    /// [`Error::Ca`], with the path, if the file cannot be read, has no
    /// certificate, or has one that is damaged.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, Error> {
        let file = path.as_ref();
        let path = file.display().to_string();
        let pem = std::fs::read(file)
            .map_err(|error| Error::Ca(format!("{path} cannot be read: {error}")))?;
        Self::parse(&pem, &path)
    }

    /// Reads the one source that a caller gives, if any.
    ///
    /// # Errors
    /// [`Error::Ca`] for two sources, and as [`Self::from_file`] and
    /// [`Self::from_pem`].
    pub fn from_options(file: Option<&Path>, pem: Option<&[u8]>) -> Result<Option<Self>, Error> {
        match (file, pem) {
            (Some(_), Some(_)) => Err(Error::Ca("give a file or PEM text, not both".into())),
            (Some(file), None) => Self::from_file(file).map(Some),
            (None, Some(pem)) => Self::from_pem(pem).map(Some),
            (None, None) => Ok(None),
        }
    }

    fn root_store(&self) -> Result<RootCertStore, rustls::Error> {
        let mut roots = RootCertStore::empty();
        for certificate in self.0.iter() {
            roots.add(CertificateDer::from(certificate.der()))?;
        }
        Ok(roots)
    }

    /// The messages name the source and never its content, which can be a key.
    fn parse(pem: &[u8], source: &str) -> Result<Self, Error> {
        let damaged = || Error::Ca(format!("{source} has a certificate that is damaged"));
        let mut store = RootCertStore::empty();
        let mut certificates = Vec::new();
        for item in ureq::tls::parse_pem(pem) {
            if let PemItem::Certificate(certificate) = item.map_err(|_| damaged())? {
                store
                    .add(CertificateDer::from(certificate.der()))
                    .map_err(|_| damaged())?;
                certificates.push(certificate);
            }
        }
        if certificates.is_empty() {
            return Err(Error::Ca(format!("{source} has no PEM certificate")));
        }
        Ok(Self(Arc::new(certificates)))
    }
}

/// The failure of one exchange.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The request is not valid, so it was not sent.
    #[error("invalid REST request")]
    Request(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The private authorities cannot be used.
    #[error("the certificate authorities are not valid: {0}")]
    Ca(String),
    /// The certificate of the device is not trusted, so the request was not
    /// sent.
    #[error("the certificate of {authority} is not trusted: {reason}")]
    Certificate {
        /// The management authority.
        authority: String,
        /// Why.
        reason: String,
    },
    /// No connection, so the request was not sent.
    #[error("REST connection could not be established")]
    Connect(#[source] ureq::Error),
    /// The exchange failed after the request was possibly sent.
    #[error("REST exchange failed")]
    Exchange(#[source] ureq::Error),
    /// The body of the reply could not be read.
    #[error("REST response body could not be read")]
    Body(#[source] ureq::Error),
}

impl Error {
    /// A request that is not valid.
    pub fn request(reason: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Request(reason.into())
    }

    /// Whether the device possibly got the request.
    #[must_use]
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::Connect(_) | Self::Request(_) | Self::Ca(_) | Self::Certificate { .. } => {
                Delivery::NotSent
            }
            Self::Exchange(_) | Self::Body(_) => Delivery::MaybeDelivered,
        }
    }

    /// The network error of this host, if one ended the exchange.
    fn os_error(&self) -> Option<std::io::ErrorKind> {
        match self {
            Self::Connect(source) | Self::Exchange(source) | Self::Body(source) => match source {
                ureq::Error::Io(io) => Some(io.kind()),
                ureq::Error::Timeout(ureq::Timeout::Connect) => Some(std::io::ErrorKind::TimedOut),
                _ => None,
            },
            _ => None,
        }
    }

    /// The problem of the taxonomy. The message has no request body.
    #[must_use]
    pub fn problem(&self) -> Problem {
        let problem = match self {
            Self::Request(_) => {
                Problem::new(Class::Invalid, "bigip.transport.request", self.to_string())
            }
            Self::Ca(_) => Problem::new(Class::Invalid, "bigip.connection.ca", self.to_string()),
            Self::Certificate { .. } => Problem::new(
                Class::Integrity,
                "bigip.transport.certificate",
                self.to_string(),
            ),
            Self::Connect(source) => Problem::new(
                Class::Unavailable,
                "bigip.transport.not-sent",
                format!("{self}: {source}"),
            ),
            Self::Exchange(_) | Self::Body(_) => Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                self.to_string(),
            )
            .delivered(Delivery::MaybeDelivered),
        };
        match self.os_error() {
            Some(kind) => problem.os_error(kind),
            None => problem,
        }
    }
}

/// The HTTPS exchange to one management origin. One value can send many
/// requests, also from different threads at the same time.
pub struct Https {
    authority: Authority,
    agent: ureq::Agent,
    timeout: Option<Duration>,
    response_limit: u64,
    protects_secrets: bool,
}

impl fmt::Debug for Https {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Https")
            .field("authority", &self.authority)
            .finish_non_exhaustive()
    }
}

impl Https {
    /// An exchange to an HTTPS management authority, for example `bigip:443`.
    ///
    /// # Errors
    /// Returns an error if the authority is not valid or has credentials, or
    /// if the options have private authorities without verification.
    pub fn new(authority: &str, options: &Options) -> Result<Self, Error> {
        if authority.contains('@') {
            return Err(Error::request("credentials are not part of the authority"));
        }
        let authority: Authority = authority
            .parse()
            .map_err(|_| Error::request(format!("invalid management authority {authority:?}")))?;
        if options.ca.is_some() && !options.verify_tls {
            return Err(Error::Ca(
                "they need verification, which is turned off".into(),
            ));
        }
        let roots = options.ca.as_ref().map_or(RootCerts::WebPki, |ca| {
            RootCerts::Specific(Arc::clone(&ca.0))
        });
        let tls = ureq::tls::TlsConfig::builder()
            .disable_verification(!options.verify_tls)
            .root_certs(roots)
            .build();
        let config = ureq::config::Config::builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_global(options.timeout)
            .timeout_connect(Some(options.connect_timeout))
            .timeout_resolve(Some(options.connect_timeout))
            .build();
        // A test fixture on this host has a certificate that nobody signed. Its
        // test says so with the variable that also turns verification off.
        let protects_secrets = options.verify_tls
            || (is_loopback(authority.host()) && std::env::var(TEST_FIXTURE).as_deref() == Ok("1"));
        Ok(Self {
            authority,
            agent: ureq::Agent::with_parts(
                config,
                ConnectionSetup::default(),
                NameSetup::default(),
            ),
            timeout: options.timeout,
            response_limit: options.response_limit,
            protects_secrets,
        })
    }

    /// The management authority.
    #[must_use]
    pub fn authority(&self) -> &Authority {
        &self.authority
    }

    /// True only if the certificate of the device is verified.
    #[must_use]
    pub fn protects_secrets(&self) -> bool {
        self.protects_secrets
    }

    /// The absolute URI of a request path on this origin.
    ///
    /// # Errors
    /// Returns an error unless the path is relative to the origin.
    pub fn origin_uri(&self, relative: &Uri) -> Result<Uri, Error> {
        let target = relative
            .path_and_query()
            .filter(|target| target.as_str().starts_with('/') && !target.as_str().starts_with("//"))
            .filter(|_| relative.authority().is_none() && relative.scheme().is_none())
            .ok_or_else(|| Error::request("an origin-relative request path is required"))?;
        Uri::builder()
            .scheme("https")
            .authority(self.authority.clone())
            .path_and_query(target.clone())
            .build()
            .map_err(Error::request)
    }

    /// Returns a paging link as a path on this origin.
    ///
    /// # Errors
    /// Returns an error if the link names a different origin.
    pub fn page_path(&self, link: &str) -> Result<String, Error> {
        page_path(link, Some(&self.authority))
    }

    /// Sends one request, with the headers that the caller set, one time.
    ///
    /// # Errors
    /// Returns an error if the request is not valid or the exchange fails.
    pub fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error> {
        self.send_within(request, None)
    }

    fn send_within(
        &self,
        mut request: Request<Vec<u8>>,
        longer: Option<Duration>,
    ) -> Result<Response<Vec<u8>>, Error> {
        *request.uri_mut() = self.origin_uri(request.uri())?;
        request.headers_mut().remove(HOST);
        let limit = if request.headers().contains_key("content-range") {
            self.response_limit.min(1024 * 1024)
        } else {
            self.response_limit
        };
        let timeout = self.timeout.map(|own| longer.map_or(own, |it| it.max(own)));
        let request = self
            .agent
            .configure_request(request)
            .timeout_global(timeout)
            .build();
        let response = self
            .agent
            .run(request)
            .map_err(|error| exchange_error(error, &self.authority))?;
        let (parts, mut body) = response.into_parts();
        let bytes = body
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(Error::Body)?;
        Ok(Response::from_parts(parts, bytes))
    }
}

impl HttpExchange for Https {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        call.check()?;
        let mut builder = Request::builder()
            .method(request.method.as_str())
            .uri(request.path.as_str());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let prepared = builder
            .body(request.body.clone())
            .map_err(|error| Error::request(error).problem())?;
        let reply = self
            .send_within(prepared, call.exchange_limit())
            .map_err(|error| error.problem())?;
        Ok(HttpReply {
            status: reply.status().as_u16(),
            headers: reply
                .headers()
                .iter()
                .map(|(name, value)| {
                    (
                        name.as_str().to_owned(),
                        value.as_bytes().iter().copied().map(char::from).collect(),
                    )
                })
                .collect(),
            body: reply.into_body(),
        })
    }

    fn page_path(&self, link: &str) -> Option<String> {
        Https::page_path(self, link).ok()
    }

    fn protects_secrets(&self) -> bool {
        self.protects_secrets
    }
}

/// Returns a paging link as a path. A link with an authority must name the
/// management origin, or `localhost`, which the device writes in some links.
///
/// # Errors
/// Returns an error if the link names a different origin.
pub fn page_path(link: &str, management: Option<&Authority>) -> Result<String, Error> {
    bigip_transport::page_path(link, management)
        .ok_or_else(|| Error::request("paging link did not name the management origin"))
}

/// Returns true for a name or address of this host.
fn is_loopback(host: &str) -> bool {
    let address = host.trim_start_matches('[').trim_end_matches(']');
    address.eq_ignore_ascii_case("localhost")
        || address
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

#[derive(Debug, Default)]
struct ConnectionSetup(DefaultConnector);

impl Connector for ConnectionSetup {
    type Out = <DefaultConnector as Connector>::Out;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        self.0.connect(details, chained).map_err(before_send)
    }
}

/// Resolves the name. The error of the system for a name that has no address
/// is the same type as the error of a lost connection.
#[derive(Debug, Default)]
struct NameSetup(DefaultResolver);

impl Resolver for NameSetup {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        self.0.resolve(uri, config, timeout).map_err(before_send)
    }
}

fn before_send(error: ureq::Error) -> ureq::Error {
    ureq::Error::Io(std::io::Error::other(BeforeSend(error)))
}

#[derive(Debug, thiserror::Error)]
#[error(transparent)]
struct BeforeSend(ureq::Error);

/// Why the certificate of the device was refused, if that is the error. The
/// check is before the first byte of the request.
fn certificate_reason(error: &ureq::Error) -> Option<String> {
    let tls = match error {
        ureq::Error::Rustls(tls) => tls,
        ureq::Error::Io(io) => {
            let inner = io.get_ref()?;
            if let Some(BeforeSend(error)) = inner.downcast_ref() {
                return certificate_reason(error);
            }
            inner.downcast_ref()?
        }
        _ => return None,
    };
    match tls {
        // A bad signature: an authority with the same name but another key.
        rustls::Error::InvalidCertificate(
            CertificateError::UnknownIssuer | CertificateError::BadSignature,
        ) => Some("no trusted certificate authority signed it".into()),
        rustls::Error::InvalidCertificate(reason) => Some(reason.to_string()),
        _ => None,
    }
}

fn exchange_error(error: ureq::Error, authority: &Authority) -> Error {
    if let Some(reason) = certificate_reason(&error) {
        return Error::Certificate {
            authority: authority.to_string(),
            reason,
        };
    }
    match error {
        ureq::Error::HostNotFound
        | ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => {
            Error::Connect(error)
        }
        ureq::Error::Io(io) => match io.downcast::<BeforeSend>() {
            Ok(BeforeSend(error)) => Error::Connect(error),
            Err(io) => Error::Exchange(ureq::Error::Io(io)),
        },
        error => Error::Exchange(error),
    }
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "a test runs on a host with a clock and threads"
)]
mod tests {
    use super::*;

    #[test]
    fn a_paging_link_must_name_this_origin() {
        let https = Https::new("bigip.example:443", &Options::default()).unwrap();
        assert_eq!(
            https
                .page_path("https://localhost/mgmt/tm/ltm/pool?$skip=10")
                .unwrap(),
            "/mgmt/tm/ltm/pool?$skip=10"
        );
        assert_eq!(
            https
                .page_path("https://bigip.example:443/mgmt/tm/ltm/pool")
                .unwrap(),
            "/mgmt/tm/ltm/pool"
        );
        assert!(
            https
                .page_path("https://other.example/mgmt/tm/ltm/pool")
                .is_err()
        );
        assert!(
            https
                .page_path("http://localhost/mgmt/tm/ltm/pool")
                .is_err()
        );
    }

    #[test]
    fn a_request_off_the_origin_is_not_sent() {
        let https = Https::new("bigip.example:443", &Options::default()).unwrap();
        let problem = https
            .exchange(
                &Call::new(),
                &HttpRequest::new("GET", "https://other.example/x"),
            )
            .unwrap_err();
        assert_eq!(problem.delivery, Delivery::NotSent);
        assert_eq!(problem.class, Class::Invalid);
        assert!(Https::new("user:pw@bigip.example", &Options::default()).is_err());
    }

    #[test]
    fn no_connection_is_not_sent() {
        let options = Options {
            connect_timeout: Duration::from_millis(200),
            ..Options::default()
        };
        // Port 9 of this host takes no connection, and no name ends in
        // `.invalid`.
        for (authority, refused) in [("127.0.0.1:9", true), ("bigip.invalid:443", false)] {
            let https = Https::new(authority, &options).unwrap();
            let problem = https
                .exchange(
                    &Call::new(),
                    &HttpRequest::new("GET", "/mgmt/tm/sys/version"),
                )
                .unwrap_err();
            assert_eq!(problem.class, Class::Unavailable, "{problem:?}");
            assert_eq!(problem.code, "bigip.transport.not-sent");
            assert!(!problem.message.contains("io: io:"), "{problem:?}");
            assert_eq!(problem.delivery, Delivery::NotSent);
            // A host with a proxy can give a timeout for the name.
            let os_error = problem.native.os_error.as_deref();
            assert_eq!(os_error == Some("ECONNREFUSED"), refused);
        }
    }

    #[test]
    fn a_call_makes_the_limit_of_one_exchange_longer() {
        // It takes the connection and never answers.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let options = Options {
            timeout: Some(Duration::from_millis(100)),
            ..Options::default()
        };
        let https = Https::new(&listener.local_addr().unwrap().to_string(), &options).unwrap();
        let time = |call: &Call| {
            let start = std::time::Instant::now();
            let request = HttpRequest::new("GET", "/mgmt/tm/sys/version");
            assert!(https.exchange(call, &request).is_err());
            start.elapsed()
        };
        let long = Duration::from_millis(600);
        assert!(time(&Call::new()) < long);
        assert!(time(&Call::new().long_exchange(long)) >= long);
        assert!(time(&Call::new().long_exchange(Duration::ZERO)) >= Duration::from_millis(100));
    }
}

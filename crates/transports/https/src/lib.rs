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
use std::time::Duration;

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use ureq::http::header::HOST;
use ureq::http::uri::{Authority, PathAndQuery};
use ureq::http::{Request, Response, Uri};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{ConnectionDetails, Connector, DefaultConnector};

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
    /// The limit of one exchange.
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
            timeout: Some(Duration::from_secs(30)),
            connect_timeout: Duration::from_secs(5),
            response_limit: 16 * 1024 * 1024,
        }
    }
}

/// The failure of one exchange.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The request is not valid, so it was not sent.
    #[error("invalid REST request")]
    Request(#[source] Box<dyn std::error::Error + Send + Sync>),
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
            Self::Connect(_) | Self::Request(_) => Delivery::NotSent,
            Self::Exchange(_) | Self::Body(_) => Delivery::MaybeDelivered,
        }
    }

    /// The problem of the taxonomy. The message has no request body.
    #[must_use]
    pub fn problem(&self) -> Problem {
        match self {
            Self::Request(_) => {
                Problem::new(Class::Invalid, "bigip.transport.request", self.to_string())
            }
            Self::Connect(_) => Problem::new(
                Class::Unavailable,
                "bigip.transport.not-sent",
                self.to_string(),
            ),
            Self::Exchange(_) | Self::Body(_) => Problem::new(
                Class::Unavailable,
                "bigip.transport.lost-reply",
                self.to_string(),
            )
            .delivered(Delivery::MaybeDelivered),
        }
    }
}

/// The HTTPS exchange to one management origin. One value can send many
/// requests, also from different threads at the same time.
pub struct Https {
    authority: Authority,
    agent: ureq::Agent,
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
    /// Returns an error if the authority is not valid or has credentials.
    pub fn new(authority: &str, options: &Options) -> Result<Self, Error> {
        if authority.contains('@') {
            return Err(Error::request("credentials are not part of the authority"));
        }
        let authority: Authority = authority
            .parse()
            .map_err(|_| Error::request(format!("invalid management authority {authority:?}")))?;
        let tls = ureq::tls::TlsConfig::builder()
            .disable_verification(!options.verify_tls)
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
                DefaultResolver::default(),
            ),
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
    pub fn send(&self, mut request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error> {
        *request.uri_mut() = self.origin_uri(request.uri())?;
        request.headers_mut().remove(HOST);
        let limit = if request.headers().contains_key("content-range") {
            self.response_limit.min(1024 * 1024)
        } else {
            self.response_limit
        };
        let response = self.agent.run(request).map_err(exchange_error)?;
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
        let reply = self.send(prepared).map_err(|error| error.problem())?;
        Ok(HttpReply {
            status: reply.status().as_u16(),
            headers: reply
                .headers()
                .iter()
                .map(|(name, value)| {
                    (
                        name.as_str().to_owned(),
                        String::from_utf8_lossy(value.as_bytes()).into_owned(),
                    )
                })
                .collect(),
            body: reply.into_body(),
        })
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
    let bad_link = || Error::request("paging link did not name the management origin");
    let uri: Uri = link.parse().map_err(|_| bad_link())?;
    if let Some(authority) = uri.authority() {
        let local = authority.as_str() == "localhost";
        if uri.scheme_str() != Some("https") || !(local || management == Some(authority)) {
            return Err(bad_link());
        }
    } else if uri.scheme().is_some() {
        return Err(bad_link());
    }
    uri.path_and_query()
        .map(PathAndQuery::as_str)
        .filter(|path| path.starts_with('/') && !path.starts_with("//"))
        .map(str::to_owned)
        .ok_or_else(bad_link)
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
        self.0
            .connect(details, chained)
            .map_err(|error| ureq::Error::Io(std::io::Error::other(BeforeSend(error))))
    }
}

#[derive(Debug, thiserror::Error)]
#[error(transparent)]
struct BeforeSend(ureq::Error);

fn exchange_error(error: ureq::Error) -> Error {
    let before_send = match &error {
        ureq::Error::HostNotFound
        | ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => true,
        ureq::Error::Io(io) => io
            .get_ref()
            .is_some_and(<dyn std::error::Error + Send + Sync>::is::<BeforeSend>),
        _ => false,
    };
    if before_send {
        Error::Connect(error)
    } else {
        Error::Exchange(error)
    }
}

#[cfg(test)]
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
        // Port 9 of this host takes no connection.
        let https = Https::new("127.0.0.1:9", &options).unwrap();
        let problem = https
            .exchange(
                &Call::new(),
                &HttpRequest::new("GET", "/mgmt/tm/sys/version"),
            )
            .unwrap_err();
        assert_eq!(problem.delivery, Delivery::NotSent, "{problem:?}");
    }
}

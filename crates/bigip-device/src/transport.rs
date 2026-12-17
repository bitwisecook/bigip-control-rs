// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! HTTPS transport for iControl REST, bound to one management origin.

use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub use bigip_model::observe::Delivery;
use serde::Deserialize;
use serde_json::{Value, json};

use base64::Engine as _;
use ureq::http::header::{AUTHORIZATION, HOST, HeaderName, HeaderValue};
use ureq::http::uri::Authority;
use ureq::http::{Method, Request, Response, Uri};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{ConnectionDetails, Connector, DefaultConnector};

use crate::{api::ReadOnlyPost, response::ApplianceError};

/// Sends HTTP requests relative to an origin. The status, headers and body of
/// the response do not change.
pub trait Transport {
    /// Sends one request, and does not try it again.
    ///
    /// # Errors
    /// Returns an error if the request is not valid or the exchange fails.
    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error>;

    /// Returns true only if no host between this one and the appliance can
    /// read a request, because the transport verifies the certificate of the
    /// appliance. A request with a secret is sent only through such a
    /// transport.
    ///
    /// The library cannot see the TLS of a transport of the caller, so the
    /// default is false. A transport that verifies the appliance says so.
    fn protects_secrets(&self) -> bool {
        false
    }

    /// Sends a POST that only reads. A transport can accept this and refuse
    /// other writes.
    ///
    /// # Errors
    /// Returns an error if the transport refuses the request or the exchange
    /// fails.
    fn send_read_only_post(&self, request: ReadOnlyPost) -> Result<Response<Vec<u8>>, Error> {
        self.send(request.into_request())
    }

    /// Gets a new token after the appliance rejects the current one.
    ///
    /// Returns false for basic authentication and for a token that the caller
    /// supplied.
    ///
    /// # Errors
    /// Returns an authentication or transport error.
    fn refresh_rejected_token(&self) -> Result<bool, Error> {
        Ok(false)
    }

    /// Returns a paging link as a path on the current management origin.
    ///
    /// # Errors
    /// Returns an error if the link names a different origin.
    fn page_path(&self, link: &str) -> Result<String, Error> {
        page_path(link, None)
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("invalid REST request")]
    Request(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("REST connection could not be established")]
    Connect(#[source] ureq::Error),
    #[error("REST exchange failed")]
    Exchange(#[source] ureq::Error),
    #[error(transparent)]
    Authentication(Box<ApplianceError>),
    #[error("live iControl REST mutation is disabled")]
    MutationDisabled,
    #[error("REST response body could not be read")]
    Body(#[source] ureq::Error),
    /// A [`Transport`] that is not from this package failed, and the appliance
    /// possibly got the request. Do not put the body of the request in the
    /// error, because it can have a secret.
    #[error("REST transport failed")]
    Other(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl Error {
    pub(crate) fn request(reason: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Request(reason.into())
    }

    #[must_use]
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::Connect(_) | Self::Request(_) | Self::MutationDisabled => Delivery::NotSent,
            Self::Exchange(_) | Self::Body(_) | Self::Other(_) => Delivery::MaybeDelivered,
            Self::Authentication(_) => Delivery::Answered,
        }
    }
}

/// Credentials that the caller supplies.
#[derive(Clone, Copy)]
pub enum Authentication<'a> {
    Anonymous,
    Basic {
        user: &'a str,
        password: &'a str,
    },
    Token(&'a str),
    ManagedToken {
        user: &'a str,
        password: &'a str,
        provider: &'a str,
    },
}

impl fmt::Debug for Authentication<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Anonymous => "Anonymous",
            Self::Basic { .. } => "Basic(..)",
            Self::Token(_) => "Token(..)",
            Self::ManagedToken { .. } => "ManagedToken(..)",
        })
    }
}

/// What a [`Client`] can do to the appliance.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Access {
    /// Refuses each request that can change the appliance, and does not send it.
    #[default]
    ReadOnly,
    /// Sends all requests. The role of the user on the appliance is then the
    /// only limit.
    ReadWrite,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub access: Access,
    pub verify_tls: bool,
    pub timeout: Option<Duration>,
    pub connect_timeout: Duration,
    pub response_limit: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            access: Access::ReadOnly,
            verify_tls: true,
            timeout: Some(Duration::from_secs(30)),
            connect_timeout: Duration::from_secs(5),
            response_limit: 16 * 1024 * 1024,
        }
    }
}

/// An HTTPS client for one management origin. One client can send many
/// requests, also from different threads at the same time.
///
/// It refuses a request that can change the appliance, unless the options give
/// [`Access::ReadWrite`].
pub struct Client {
    access: Access,
    authority: Authority,
    agent: ureq::Agent,
    session: Mutex<Session>,
    response_limit: u64,
    protects_secrets: bool,
}

impl fmt::Debug for Client {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Client")
            .field("authority", &self.authority)
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Returns a client for an HTTPS management authority, for example
    /// `bigip:443`.
    ///
    /// # Errors
    /// Returns an error if the authority or an authentication value is not
    /// valid.
    pub fn new(
        authority: &str,
        authentication: Authentication<'_>,
        options: &Options,
    ) -> Result<Self, Error> {
        if authority.contains('@') {
            return Err(Error::request("credentials are not part of the authority"));
        }
        let authority: Authority = authority
            .parse()
            .map_err(|_| Error::request(format!("invalid management authority {authority:?}")))?;
        let authentication = match authentication {
            Authentication::Anonymous => Session::Fixed(None),
            Authentication::Basic { user, password } => {
                let encoded =
                    base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
                Session::Fixed(Some((
                    AUTHORIZATION,
                    sensitive(&format!("Basic {encoded}"))?,
                )))
            }
            Authentication::Token(token) => Session::Fixed(Some((TOKEN_HEADER, sensitive(token)?))),
            Authentication::ManagedToken {
                user,
                password,
                provider,
            } => Session::Managed(ManagedSession {
                login: json!({"username": user, "password": password, "loginProviderName": provider}),
                token: None,
            }),
        };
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
            access: options.access,
            authority,
            agent: ureq::Agent::with_parts(
                config,
                ConnectionSetup::default(),
                DefaultResolver::default(),
            ),
            session: Mutex::new(authentication),
            response_limit: options.response_limit,
            protects_secrets,
        })
    }

    fn origin_uri(&self, relative: &Uri) -> Result<Uri, Error> {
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

    /// Revokes the managed token. Call this before you drop the client, because
    /// a drop does not revoke it.
    ///
    /// # Errors
    /// Returns an error if the appliance does not confirm that the token is
    /// revoked.
    pub fn close(&mut self) -> Result<(), Error> {
        let session = self.session.get_mut().map_err(|_| poisoned_session())?;
        let token = match session {
            Session::Managed(session) => session.token.clone(),
            _ => None,
        };
        if let Some(token) = token
            && Instant::now() < token.expires_at
        {
            self.revoke(&token)?;
        }
        *self.session.get_mut().map_err(|_| poisoned_session())? = Session::Closed;
        Ok(())
    }

    fn authenticate(&self, session: &mut ManagedSession) -> Result<HeaderValue, Error> {
        if let Some(token) = &session.token
            && Instant::now() < token.refresh_at
        {
            return Ok(token.header.clone());
        }
        // A request of another thread can still use the old token. It expires
        // soon, so the client does not revoke it.
        session.token = None;
        let request = Request::post(LOGIN)
            .header("content-type", "application/json")
            .body(session.login.to_string().into_bytes())
            .map_err(Error::request)?;
        let started = Instant::now();
        let response = self.exchange(request, None)?;
        let value = serde_json::from_slice::<Value>(response.body()).ok();
        let token = value
            .as_ref()
            .and_then(|body| LoginToken::deserialize(&body["token"]).ok());
        let Some(token) = token.filter(|token| {
            response.status().is_success()
                && token.kind == "shared:authz:tokens:authtokenitemstate"
                && token.timeout > 0
        }) else {
            let mut error =
                ApplianceError::from_response(Method::POST, LOGIN, &response, value.as_ref());
            if let Some(password) = session.login["password"].as_str()
                && !password.is_empty()
            {
                error.message = error.message.replace(password, "<password>");
            }
            return Err(Error::Authentication(Box::new(error)));
        };
        let header = sensitive(&token.token)?;
        let lifetime = Duration::from_secs(token.timeout.min(1200));
        session.token = Some(ManagedToken {
            header: header.clone(),
            refresh_at: started + lifetime.mul_f64(0.9),
            expires_at: started + lifetime,
        });
        Ok(header)
    }

    fn revoke(&self, token: &ManagedToken) -> Result<(), Error> {
        let value = token.header.to_str().map_err(Error::request)?;
        let path = crate::api::object_path(TOKENS, value);
        let request = Request::delete(path)
            .body(Vec::new())
            .map_err(Error::request)?;
        let response = self.exchange(request, Some((&TOKEN_HEADER, &token.header)))?;
        let detail = serde_json::from_slice::<Value>(response.body()).ok();
        if response.status().is_success()
            && detail.as_ref().is_some_and(|body| {
                body["kind"] == "shared:authz:tokens:authtokenitemstate"
                    && body["token"] == value
                    && body.get("apiError").is_none()
            })
        {
            return Ok(());
        }
        let mut error =
            ApplianceError::from_response(Method::DELETE, TOKENS, &response, detail.as_ref());
        error.message = error.message.replace(value, "<token>");
        Err(Error::Authentication(Box::new(error)))
    }

    fn exchange(
        &self,
        mut request: Request<Vec<u8>>,
        authentication: Option<(&HeaderName, &HeaderValue)>,
    ) -> Result<Response<Vec<u8>>, Error> {
        *request.uri_mut() = self.origin_uri(request.uri())?;
        request.headers_mut().remove(HOST);
        request.headers_mut().remove(AUTHORIZATION);
        request.headers_mut().remove(TOKEN_HEADER);
        if let Some((name, value)) = authentication {
            request.headers_mut().insert(name.clone(), value.clone());
        }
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

    fn send_authenticated(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error> {
        let header = self.authentication()?;
        self.exchange(request, header.as_ref().map(|(name, value)| (name, value)))
    }

    /// The lock protects only the token. If it stayed for the exchange, one slow
    /// request would stop the requests of all other threads.
    fn authentication(&self) -> Result<Option<(HeaderName, HeaderValue)>, Error> {
        match &mut *self.session.lock().map_err(|_| poisoned_session())? {
            Session::Fixed(header) => Ok(header.clone()),
            Session::Managed(session) => Ok(Some((TOKEN_HEADER, self.authenticate(session)?))),
            Session::Closed => Err(Error::request("REST client is closed")),
        }
    }
}

const LOGIN: &str = "/mgmt/shared/authn/login";
const TOKENS: &str = "/mgmt/shared/authz/tokens";
const TOKEN_HEADER: HeaderName = HeaderName::from_static("x-f5-auth-token");

enum Session {
    Fixed(Option<(HeaderName, HeaderValue)>),
    Managed(ManagedSession),
    Closed,
}

struct ManagedSession {
    login: Value,
    token: Option<ManagedToken>,
}

#[derive(Clone)]
struct ManagedToken {
    header: HeaderValue,
    refresh_at: Instant,
    expires_at: Instant,
}

#[derive(Deserialize)]
struct LoginToken {
    token: String,
    timeout: u64,
    kind: String,
}

fn sensitive(value: &str) -> Result<HeaderValue, Error> {
    let mut value = HeaderValue::from_str(value).map_err(Error::request)?;
    value.set_sensitive(true);
    Ok(value)
}

fn poisoned_session() -> Error {
    Error::request("REST authentication state is unavailable")
}

/// The variable that a test sets to use a fixture on this host without a
/// verified certificate.
pub const TEST_FIXTURE: &str = "BIGIP_REST_TEST_INSECURE";

/// Returns true for a name or address of this host.
fn is_loopback(host: &str) -> bool {
    let address = host.trim_start_matches('[').trim_end_matches(']');
    address.eq_ignore_ascii_case("localhost")
        || address
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

impl Transport for Client {
    fn protects_secrets(&self) -> bool {
        self.protects_secrets
    }

    fn page_path(&self, link: &str) -> Result<String, Error> {
        page_path(link, Some(&self.authority))
    }

    fn refresh_rejected_token(&self) -> Result<bool, Error> {
        let mut session = self.session.lock().map_err(|_| poisoned_session())?;
        let Session::Managed(session) = &mut *session else {
            return Ok(false);
        };
        session.token = None;
        self.authenticate(session)?;
        Ok(true)
    }

    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error> {
        self.origin_uri(request.uri())?;
        let reads = matches!(
            *request.method(),
            Method::GET | Method::HEAD | Method::OPTIONS
        );
        if !reads && self.access == Access::ReadOnly {
            return Err(Error::MutationDisabled);
        }
        self.send_authenticated(request)
    }

    fn send_read_only_post(&self, request: ReadOnlyPost) -> Result<Response<Vec<u8>>, Error> {
        self.send_authenticated(request.into_request())
    }
}

fn page_path(link: &str, management: Option<&Authority>) -> Result<String, Error> {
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
        .map(ureq::http::uri::PathAndQuery::as_str)
        .filter(|path| path.starts_with('/') && !path.starts_with("//"))
        .map(str::to_owned)
        .ok_or_else(bad_link)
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

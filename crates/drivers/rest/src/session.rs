// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The login of the iControl REST driver. A [`Session`] is an exchange that
//! adds the credentials of one account to each request.
//!
//! A managed token comes from a login, and is renewed before it expires. A
//! reply of 401 to a request with a managed token means that the device
//! dropped the token: the session logs in again and sends the request one
//! more time, because the device did not act on it.
//!
//! The session gives back each token of its logins: on its close, on its drop,
//! and when a new login replaces it. A device limits the number of tokens.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use bigip_call::clock::Instant;
use bigip_call::credential::CredentialSlot;
use bigip_call::{Call, Class, Delivery, Problem, clock};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value, json};

use crate::logout::{self, Close as _};
use crate::{native_error, rest_name};

/// The path of a login.
pub const LOGIN: &str = "/mgmt/shared/authn/login";
/// The collection of tokens.
pub const TOKENS: &str = "/mgmt/shared/authz/tokens";
/// The header of a token.
pub const TOKEN_HEADER: &str = "X-F5-Auth-Token";
/// The kind of a token in a reply.
const TOKEN_KIND: &str = "shared:authz:tokens:authtokenitemstate";
/// The longest life of a token that the session uses.
const LONGEST: Duration = Duration::from_mins(20);

/// The credentials of one account.
#[derive(Clone)]
pub enum Credentials {
    /// A user and a password in each request.
    Basic {
        /// The user.
        user: String,
        /// The password.
        password: String,
    },
    /// A token that the program got and renews itself.
    Token(String),
    /// A token from a login, which the session renews and revokes.
    Login {
        /// The user.
        user: String,
        /// The password.
        password: String,
        /// The login provider, such as `tmos`.
        provider: String,
    },
    /// A token from a login, as `Login`, with the password that the
    /// credentials provider of the slot gives at each login. The session
    /// never keeps the password.
    Provided {
        /// The user.
        user: String,
        /// The login provider, such as `tmos`.
        provider: String,
        /// The authority that the credentials provider gets.
        authority: String,
        /// The place of the credentials provider.
        slot: CredentialSlot,
    },
    /// A user and a password in each request, as `Basic`, with the password that
    /// the credentials provider of the slot gives for each request. There is no
    /// login and no token. The session never keeps the password.
    EachRequest {
        /// The user.
        user: String,
        /// The authority that the credentials provider gets.
        authority: String,
        /// The place of the credentials provider.
        slot: CredentialSlot,
    },
}

impl Credentials {
    /// A login of `user` on `authority` through the `tmos` login provider,
    /// with the password that the provider of the slot gives at each login.
    #[must_use]
    pub fn provided(user: &str, authority: &str, slot: CredentialSlot) -> Self {
        Self::Provided {
            user: user.into(),
            provider: "tmos".into(),
            authority: authority.into(),
            slot,
        }
    }

    /// The user, if the credentials have one.
    #[must_use]
    pub fn user(&self) -> Option<&str> {
        match self {
            Self::Basic { user, .. }
            | Self::Login { user, .. }
            | Self::Provided { user, .. }
            | Self::EachRequest { user, .. } => Some(user),
            Self::Token(_) => None,
        }
    }

    fn logs_in(&self) -> bool {
        matches!(self, Self::Login { .. } | Self::Provided { .. })
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Basic { .. } => "Basic(..)",
            Self::Token(_) => "Token(..)",
            Self::Login { .. } => "Login(..)",
            Self::Provided { .. } => "Provided(..)",
            Self::EachRequest { .. } => "EachRequest(..)",
        })
    }
}

#[derive(Clone)]
struct Token {
    value: String,
    renew_at: Instant,
    expires_at: Instant,
    /// The process of the login. A fork does not revoke the token of its
    /// parent.
    process: u32,
}

/// The requests that run now, and the tokens to revoke.
#[derive(Default)]
struct Used {
    requests: usize,
    /// The requests of these that log in or write. A close waits for them, and
    /// not for a read: a program can end while a read that it gave up runs.
    held: usize,
    /// The tokens that a login replaced. They go back when no request runs.
    retired: Vec<Token>,
    /// A close that waits.
    closed: Option<logout::Running>,
}

/// An exchange that adds the credentials of one account to each request. Its
/// drop is a [`Session::close`].
pub struct Session<E: HttpExchange + 'static> {
    exchange: Arc<E>,
    credentials: Credentials,
    tokens: Arc<Tokens<E>>,
}

/// The tokens of a session. The exit of the process can also close them.
struct Tokens<E> {
    exchange: Arc<E>,
    token: Mutex<Option<Token>>,
    used: Mutex<Used>,
}

impl<E: HttpExchange> fmt::Debug for Session<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Session")
            .field("credentials", &self.credentials)
            .finish_non_exhaustive()
    }
}

impl<E: HttpExchange + 'static> logout::Close for Tokens<E> {
    fn close(&self) {
        let mut used = lock(&self.used);
        used.closed.get_or_insert_with(logout::Running::new);
        self.revoke(used);
    }
}

impl<E: HttpExchange + 'static> Tokens<E> {
    /// Revokes the tokens that no request needs: the current one only after a
    /// close.
    fn revoke(&self, mut used: MutexGuard<'_, Used>) {
        if used.held > 0 || (used.requests > 0 && used.closed.is_none()) {
            return;
        }
        let mut tokens = std::mem::take(&mut used.retired);
        // `exit` counts it until the logouts below started.
        let closed = used.closed.take();
        if closed.is_some() {
            // Only a login holds this lock, and none runs.
            tokens.extend(lock(&self.token).take());
        }
        drop(used);
        let now = Instant::now();
        let tokens = tokens
            .into_iter()
            .filter(|token| now < token.expires_at && token.process == clock::process());
        logout::together(|| {
            for token in tokens {
                let exchange = Arc::clone(&self.exchange);
                logout::start(move || {
                    let request = HttpRequest {
                        method: "DELETE".into(),
                        path: format!("{TOKENS}/{}", rest_name(&token.value)),
                        headers: vec![(TOKEN_HEADER.into(), token.value)],
                        body: vec![],
                    };
                    let _ = exchange.exchange(&Call::within(logout::LIMIT), &request);
                });
            }
        });
    }
}

impl<E: HttpExchange> Session<E> {
    /// A session over an exchange.
    pub fn new(exchange: E, credentials: Credentials) -> Self {
        let exchange = Arc::new(exchange);
        Self {
            exchange: Arc::clone(&exchange),
            credentials,
            tokens: Arc::new(Tokens {
                exchange,
                token: Mutex::new(None),
                used: Mutex::default(),
            }),
        }
    }

    /// Gives back the token of the login, if it is still valid. While a login
    /// or a write runs, the last one to end does it. A later request logs in
    /// again. It waits for the device for at most [`logout::LIMIT`], and gives
    /// no error. A token that the program supplied stays as it is.
    pub fn close(&self) {
        self.tokens.close();
    }

    /// The header for a request. The lock holds only the token: a slow
    /// request does not stop the requests of other threads.
    fn header(&self, call: &Call, renew: bool) -> Result<(String, String), Problem> {
        match &self.credentials {
            Credentials::Basic { user, password } => Ok(basic(user, password)),
            Credentials::EachRequest {
                user,
                authority,
                slot,
            } => {
                let password = slot.resolve(call, authority, user)?;
                Ok(basic(user, password.reveal()))
            }
            Credentials::Token(token) => Ok((TOKEN_HEADER.into(), token.clone())),
            Credentials::Login {
                user,
                password,
                provider,
            } => self.token(call, renew, |call| {
                self.login(call, user, password, provider)
            }),
            Credentials::Provided {
                user,
                provider,
                authority,
                slot,
            } => self.token(call, renew, |call| {
                // The password lives only for this login.
                let password = slot.resolve(call, authority, user)?;
                self.login(call, user, password.reveal(), provider)
            }),
        }
    }

    /// The managed token, from a login when there is none or it must renew.
    fn token(
        &self,
        call: &Call,
        renew: bool,
        login: impl FnOnce(&Call) -> Result<Token, Problem>,
    ) -> Result<(String, String), Problem> {
        let mut token = lock(&self.tokens.token);
        if !renew
            && let Some(token) = token.as_ref()
            && Instant::now() < token.renew_at
        {
            return Ok((TOKEN_HEADER.into(), token.value.clone()));
        }
        // A request of another thread can still use the old token.
        lock(&self.tokens.used).retired.extend(token.take());
        logout::keep(&self.tokens);
        let fresh = login(call)?;
        let value = fresh.value.clone();
        *token = Some(fresh);
        Ok((TOKEN_HEADER.into(), value))
    }

    fn login(
        &self,
        call: &Call,
        user: &str,
        password: &str,
        provider: &str,
    ) -> Result<Token, Problem> {
        let body = json!({"username": user, "password": password, "loginProviderName": provider});
        let request = HttpRequest {
            method: "POST".into(),
            path: LOGIN.into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.to_string().into_bytes(),
        };
        let started = Instant::now();
        let reply = self.exchange.exchange(call, &request)?;
        let value = serde_json::from_slice::<Value>(&reply.body).ok();
        let token = value.as_ref().map(|value| &value["token"]);
        let text = token.and_then(|t| t["token"].as_str());
        let timeout = token.and_then(|t| t["timeout"].as_u64()).unwrap_or(0);
        let kind = token.and_then(|t| t["kind"].as_str());
        match text {
            Some(text)
                if (200..300).contains(&reply.status)
                    && kind == Some(TOKEN_KIND)
                    && timeout > 0 =>
            {
                let life = Duration::from_secs(timeout);
                Ok(Token {
                    value: text.to_owned(),
                    renew_at: started + life.min(LONGEST).mul_f64(0.9),
                    expires_at: started + life,
                    process: clock::process(),
                })
            }
            _ => {
                let mut problem =
                    native_error(reply.status, &reply.body, crate::steps::LOGIN.class);
                if let Some(limit) = token_limit(&problem) {
                    problem = limit;
                } else if problem.class != Class::Exhausted {
                    problem.class = Class::Unauthenticated;
                }
                // A reply that this driver does not know can still have a
                // token that works.
                let problem = hide(problem, text.unwrap_or_default(), "<token>");
                Err(hide(problem, password, "<password>"))
            }
        }
    }
}

/// The problem of a login that BIG-IP refused only because the account has too
/// many tokens. The user name and the password can be right.
fn token_limit(problem: &Problem) -> Option<Problem> {
    let text = problem.native.text.as_deref()?;
    text.contains("maximum active login tokens").then(|| {
        Problem::new(
            Class::Exhausted,
            "bigip.rest.token-limit",
            "the account has the maximum number of login tokens on the device. Close other \
             sessions of this account, or try again after their tokens end",
        )
        .step(crate::steps::LOGIN.class)
        .delivered(problem.delivery)
        .native((*problem.native).clone())
    })
}

fn basic(user: &str, password: &str) -> (String, String) {
    let pair = format!("{user}:{password}");
    let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
    ("Authorization".into(), format!("Basic {encoded}"))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Removes a secret from the text of a problem.
fn hide(mut problem: Problem, secret: &str, mark: &str) -> Problem {
    if !secret.is_empty() {
        if let Some(text) = problem.native.text.as_mut() {
            *text = text.replace(secret, mark);
        }
        problem.message = problem.message.replace(secret, mark);
    }
    problem
}

impl<E: HttpExchange> Drop for Session<E> {
    fn drop(&mut self) {
        self.close();
    }
}

/// A request that can use the tokens of the session.
struct InUse<'a>(&'a Mutex<Used>);

impl<'a> InUse<'a> {
    fn new(used: &'a Mutex<Used>) -> Self {
        lock(used).requests += 1;
        Self(used)
    }
}

impl Drop for InUse<'_> {
    fn drop(&mut self) {
        lock(self.0).requests -= 1;
    }
}

/// A login or a write.
struct Held<'a>(&'a Mutex<Used>);

impl<'a> Held<'a> {
    fn new(used: &'a Mutex<Used>) -> Self {
        lock(used).held += 1;
        Self(used)
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        lock(self.0).held -= 1;
    }
}

impl<E: HttpExchange> HttpExchange for Session<E> {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let in_use = InUse::new(&self.tokens.used);
        let send = |renew: bool| -> Result<HttpReply, Problem> {
            let held = Held::new(&self.tokens.used);
            let (name, value) = self.header(call, renew)?;
            let _write = if matches!(request.method.as_str(), "GET" | "HEAD" | "OPTIONS") {
                drop(held);
                None
            } else {
                Some(held)
            };
            let mut request = request.clone();
            request.headers.retain(|(header, _)| {
                !header.eq_ignore_ascii_case("authorization")
                    && !header.eq_ignore_ascii_case(TOKEN_HEADER)
            });
            request.headers.push((name, value));
            self.exchange.exchange(call, &request)
        };
        let mut reply = send(false);
        if self.credentials.logs_in() && reply.as_ref().is_ok_and(|reply| reply.status == 401) {
            // The device did not act on a request that it refused for its
            // token, so the session sends it again with a new one.
            reply = send(true).map_err(|problem| problem.delivered(Delivery::NotSent));
        }
        drop(in_use);
        let used = lock(&self.tokens.used);
        // After an error, the next request or the close gives back a token that
        // a login replaced.
        if reply.is_ok() || used.closed.is_some() {
            self.tokens.revoke(used);
        }
        reply
    }

    fn page_path(&self, link: &str) -> Option<String> {
        self.exchange.page_path(link)
    }

    fn protects_secrets(&self) -> bool {
        self.exchange.protects_secrets()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// A device that gives each token a number, and refuses the token that
    /// `dropped` names.
    #[derive(Default)]
    struct Device {
        seen: Mutex<Vec<HttpRequest>>,
        dropped: Mutex<Option<String>>,
        logins: Mutex<u32>,
    }

    impl HttpExchange for Device {
        fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            self.seen.lock().unwrap().push(request.clone());
            let reply = |status: u16, body: Value| HttpReply {
                status,
                headers: vec![],
                body: body.to_string().into_bytes(),
            };
            if request.path == LOGIN {
                let body: Value = serde_json::from_slice(&request.body).unwrap();
                if body["password"] != "right" {
                    return Ok(reply(
                        401,
                        json!({"code": 401, "message": "Authentication failed for user with password right-not"}),
                    ));
                }
                let mut logins = self.logins.lock().unwrap();
                *logins += 1;
                let token =
                    json!({"token": format!("t{logins}"), "timeout": 1200, "kind": TOKEN_KIND});
                return Ok(reply(200, json!({"token": token})));
            }
            let token = request
                .headers
                .iter()
                .find(|(name, _)| name == TOKEN_HEADER)
                .map(|(_, value)| value.clone());
            if let Some(path) = request.path.strip_prefix(&format!("{TOKENS}/")) {
                return Ok(reply(200, json!({"kind": TOKEN_KIND, "token": path})));
            }
            if token.is_some() && token == *self.dropped.lock().unwrap() {
                return Ok(reply(401, json!({"code": 401})));
            }
            Ok(reply(200, json!({"token": token})))
        }
    }

    fn get() -> HttpRequest {
        HttpRequest {
            method: "GET".into(),
            path: "/mgmt/tm/sys/version".into(),
            headers: vec![(TOKEN_HEADER.into(), "from-the-caller".into())],
            body: vec![],
        }
    }

    fn login(password: &str) -> Session<Device> {
        Session::new(
            Device::default(),
            Credentials::Login {
                user: "admin".into(),
                password: password.into(),
                provider: "tmos".into(),
            },
        )
    }

    fn token_of(reply: &HttpReply) -> Value {
        serde_json::from_slice::<Value>(&reply.body).unwrap()["token"].clone()
    }

    /// A device that answers each login with this status and text.
    struct Refusing(u16, &'static str);

    impl HttpExchange for Refusing {
        fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
            Ok(HttpReply {
                status: self.0,
                headers: vec![],
                body: json!({"code": self.0, "message": self.1})
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    #[test]
    fn a_login_over_a_limit_is_no_wrong_password() {
        let limit = "user admin has reached maximum active login tokens";
        for (status, text, class, code) in [
            (400, limit, Class::Exhausted, "bigip.rest.token-limit"),
            (429, "too many requests", Class::Exhausted, "bigip.rest.429"),
            (
                401,
                "Authentication failed",
                Class::Unauthenticated,
                "bigip.rest.401",
            ),
        ] {
            let credentials = Credentials::Login {
                user: "admin".into(),
                password: "right".into(),
                provider: "tmos".into(),
            };
            let session = Session::new(Refusing(status, text), credentials);
            let problem = session.exchange(&Call::new(), &get()).unwrap_err();
            assert_eq!((problem.class, &*problem.code), (class, code));
            assert_eq!(problem.native.text.as_deref(), Some(text));
        }
    }

    #[test]
    fn a_login_gives_one_token_for_many_requests_and_close_revokes_it() {
        let (session, call) = (login("right"), Call::new());
        assert_eq!(token_of(&session.exchange(&call, &get()).unwrap()), "t1");
        assert_eq!(token_of(&session.exchange(&call, &get()).unwrap()), "t1");
        assert_eq!(*session.exchange.logins.lock().unwrap(), 1);
        session.close();
        let seen = session.exchange.seen.lock().unwrap();
        let last = seen.last().unwrap();
        assert_eq!(
            (last.method.as_str(), last.path.as_str()),
            ("DELETE", "/mgmt/shared/authz/tokens/t1")
        );
        // The header of the caller never reaches the device.
        assert!(
            seen.iter()
                .all(|r| r.headers.iter().all(|(_, v)| v != "from-the-caller"))
        );
    }

    #[test]
    fn a_dropped_token_gives_a_new_login_and_one_more_send() {
        let (session, call) = (login("right"), Call::new());
        session.exchange(&call, &get()).unwrap();
        *session.exchange.dropped.lock().unwrap() = Some("t1".into());
        assert_eq!(token_of(&session.exchange(&call, &get()).unwrap()), "t2");
    }

    #[test]
    fn a_refused_login_is_unauthenticated_and_hides_the_password() {
        let error = login("right-not")
            .exchange(&Call::new(), &get())
            .unwrap_err();
        assert_eq!(error.class, Class::Unauthenticated);
        let text = format!("{error:?}");
        assert!(!text.contains("right-not"), "{text}");
    }

    /// A device whose login reply has no kind.
    struct Unknown;

    impl HttpExchange for Unknown {
        fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
            let token = json!({"token": "CANARYTOKEN", "timeout": 1200});
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: json!({"token": token}).to_string().into_bytes(),
            })
        }
    }

    #[test]
    fn an_unknown_login_reply_does_not_show_its_token() {
        let credentials = Credentials::Login {
            user: "admin".into(),
            password: "right".into(),
            provider: "tmos".into(),
        };
        let error = Session::new(Unknown, credentials)
            .exchange(&Call::new(), &get())
            .unwrap_err();
        assert_eq!(error.class, Class::Unauthenticated);
        let text = format!("{error:?}");
        assert!(
            text.contains("<token>") && !text.contains("CANARYTOKEN"),
            "{text}"
        );
    }

    fn provided(slot: CredentialSlot) -> Session<Device> {
        Session::new(
            Device::default(),
            Credentials::provided("admin", "bigip.example", slot),
        )
    }

    #[test]
    fn a_provided_login_asks_the_provider_at_each_login_only() {
        use bigip_call::credential::{CredentialProvider, Password};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU32, Ordering};

        let asked = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&asked);
        let provider: Arc<dyn CredentialProvider> =
            Arc::new(move |_: &Call, authority: &str, account: &str| {
                assert_eq!((authority, account), ("bigip.example", "admin"));
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(Password::new("right"))
            });
        let (session, call) = (provided(CredentialSlot::with(provider)), Call::new());
        assert_eq!(token_of(&session.exchange(&call, &get()).unwrap()), "t1");
        assert_eq!(token_of(&session.exchange(&call, &get()).unwrap()), "t1");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        // A dropped token is a new login, so the provider is asked again.
        *session.exchange.dropped.lock().unwrap() = Some("t1".into());
        assert_eq!(token_of(&session.exchange(&call, &get()).unwrap()), "t2");
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert!(!format!("{session:?}").contains("right"));
    }

    /// The login needs a password before the handshake, so each try asks for
    /// one.
    #[test]
    fn a_refused_certificate_asks_the_provider_once() {
        use bigip_call::credential::{CredentialProvider, Password};
        use std::sync::Arc;

        struct Stranger;
        impl HttpExchange for Stranger {
            fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
                Err(Problem::new(
                    Class::Integrity,
                    "bigip.transport.certificate",
                    "the certificate of bigip:443 is not trusted",
                )
                .delivered(Delivery::NotSent))
            }
        }

        let asked = Arc::new(Mutex::new(0));
        let count = Arc::clone(&asked);
        let provider: Arc<dyn CredentialProvider> = Arc::new(move |_: &Call, _: &str, _: &str| {
            *count.lock().unwrap() += 1;
            Ok(Password::new("right"))
        });
        let slot = CredentialSlot::with(provider);
        let session = Session::new(Stranger, Credentials::provided("admin", "bigip:443", slot));
        let error = crate::RestDriver::new(session)
            .get(&Call::new(), "/mgmt/tm/sys/version")
            .unwrap_err();
        assert_eq!(error.code, "bigip.transport.certificate");
        assert_eq!(*asked.lock().unwrap(), 1);
    }

    #[test]
    fn a_provided_login_without_a_provider_sends_nothing() {
        let session = provided(CredentialSlot::default());
        let error = session.exchange(&Call::new(), &get()).unwrap_err();
        assert_eq!(error.code, "bigip.credentials.none");
        assert_eq!(error.delivery, Delivery::NotSent);
        assert!(session.exchange.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn a_refused_provided_login_hides_the_password() {
        use bigip_call::credential::{CredentialProvider, Password};
        use std::sync::Arc;

        let provider: Arc<dyn CredentialProvider> =
            Arc::new(|_: &Call, _: &str, _: &str| Ok(Password::new("right-not")));
        let error = provided(CredentialSlot::with(provider))
            .exchange(&Call::new(), &get())
            .unwrap_err();
        assert_eq!(error.class, Class::Unauthenticated);
        assert!(!format!("{error:?}").contains("right-not"));
    }

    #[test]
    fn basic_credentials_go_in_each_request() {
        let session = Session::new(
            Device::default(),
            Credentials::Basic {
                user: "admin".into(),
                password: "pw".into(),
            },
        );
        session.exchange(&Call::new(), &get()).unwrap();
        let seen = session.exchange.seen.lock().unwrap();
        assert!(
            seen[0]
                .headers
                .contains(&("Authorization".into(), "Basic YWRtaW46cHc=".into()))
        );
    }

    #[test]
    fn an_account_in_each_request_makes_no_login_and_takes_each_new_password() {
        use bigip_call::credential::Password;

        let slot = CredentialSlot::default();
        let password = |value: &'static str| {
            move |_: &Call, authority: &str, account: &str| {
                assert_eq!((authority, account), ("bigip.example", "admin"));
                Ok(Password::from(value))
            }
        };
        let credentials = Credentials::EachRequest {
            user: "admin".into(),
            authority: "bigip.example".into(),
            slot: slot.clone(),
        };
        let (session, call) = (Session::new(Device::default(), credentials), Call::new());
        let none = session.exchange(&call, &get()).unwrap_err();
        assert_eq!(none.code, "bigip.credentials.none");
        slot.set(Arc::new(password("right")));
        session.exchange(&call, &get()).unwrap();
        slot.set(Arc::new(password("a:b")));
        session.exchange(&call, &get()).unwrap();
        session.close();
        let seen = session.exchange.seen.lock().unwrap();
        let headers: Vec<_> = seen.iter().map(|request| &request.headers).collect();
        let sent = |value: &str| vec![("Authorization".to_owned(), value.to_owned())];
        // No login, no token to give back, and no header of the caller.
        assert_eq!(
            headers,
            [&sent("Basic YWRtaW46cmlnaHQ="), &sent("Basic YWRtaW46YTpi")]
        );
    }
}

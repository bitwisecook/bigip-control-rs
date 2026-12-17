// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The login of the iControl REST driver. A [`Session`] is an exchange that
//! adds the credentials of one account to each request.
//!
//! A managed token comes from a login, and is renewed before it expires. A
//! reply of 401 to a request with a managed token means that the device
//! dropped the token: the session logs in again and sends the request one
//! more time, because the device did not act on it.

use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value, json};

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
}

impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Basic { .. } => "Basic(..)",
            Self::Token(_) => "Token(..)",
            Self::Login { .. } => "Login(..)",
        })
    }
}

#[derive(Clone)]
struct Token {
    value: String,
    renew_at: Instant,
    expires_at: Instant,
}

/// An exchange that adds the credentials of one account to each request.
pub struct Session<E> {
    exchange: E,
    credentials: Credentials,
    token: Mutex<Option<Token>>,
}

impl<E> fmt::Debug for Session<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Session")
            .field("credentials", &self.credentials)
            .finish_non_exhaustive()
    }
}

impl<E: HttpExchange> Session<E> {
    /// A session over an exchange.
    pub fn new(exchange: E, credentials: Credentials) -> Self {
        Self {
            exchange,
            credentials,
            token: Mutex::new(None),
        }
    }

    /// Revokes the managed token, if the session has one that is still valid.
    /// Call it before the program drops the session: a drop does not revoke
    /// the token.
    ///
    /// # Errors
    /// The problem of the exchange, or `unauthenticated` if the device does
    /// not confirm the revocation.
    pub fn close(&self, call: &Call) -> Result<(), Problem> {
        let token = self.lock().take();
        let Some(token) = token.filter(|token| Instant::now() < token.expires_at) else {
            return Ok(());
        };
        let path = format!("{TOKENS}/{}", rest_name(&token.value));
        let request = HttpRequest {
            method: "DELETE".into(),
            path,
            headers: vec![(TOKEN_HEADER.into(), token.value.clone())],
            body: vec![],
        };
        let reply = self.exchange.exchange(call, &request)?;
        let body = serde_json::from_slice::<Value>(&reply.body).ok();
        let revoked = (200..300).contains(&reply.status)
            && body.as_ref().is_some_and(|body| {
                body["kind"] == TOKEN_KIND
                    && body["token"] == token.value.as_str()
                    && body.get("apiError").is_none()
            });
        if revoked {
            return Ok(());
        }
        Err(hide(
            native_error(reply.status, &reply.body, bigip_call::RetryClass::Read),
            &token.value,
            "<token>",
        ))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Token>> {
        self.token
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The header for a request. The lock holds only the token: a slow
    /// request does not stop the requests of other threads.
    fn header(&self, call: &Call, renew: bool) -> Result<(String, String), Problem> {
        match &self.credentials {
            Credentials::Basic { user, password } => {
                let pair = format!("{user}:{password}");
                let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
                Ok(("Authorization".into(), format!("Basic {encoded}")))
            }
            Credentials::Token(token) => Ok((TOKEN_HEADER.into(), token.clone())),
            Credentials::Login {
                user,
                password,
                provider,
            } => {
                let mut token = self.lock();
                if !renew
                    && let Some(token) = token.as_ref()
                    && Instant::now() < token.renew_at
                {
                    return Ok((TOKEN_HEADER.into(), token.value.clone()));
                }
                // A request of another thread can still use the old token. It
                // expires soon, so the session does not revoke it.
                *token = None;
                let fresh = self.login(call, user, password, provider)?;
                let value = fresh.value.clone();
                *token = Some(fresh);
                Ok((TOKEN_HEADER.into(), value))
            }
        }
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
                let life = Duration::from_secs(timeout).min(LONGEST);
                Ok(Token {
                    value: text.to_owned(),
                    renew_at: started + life.mul_f64(0.9),
                    expires_at: started + life,
                })
            }
            _ => {
                let mut problem =
                    native_error(reply.status, &reply.body, bigip_call::RetryClass::Read);
                problem.class = Class::Unauthenticated;
                Err(hide(problem, password, "<password>"))
            }
        }
    }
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

impl<E: HttpExchange> HttpExchange for Session<E> {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        let send = |renew: bool| -> Result<HttpReply, Problem> {
            let (name, value) = self.header(call, renew)?;
            let mut request = request.clone();
            request.headers.retain(|(header, _)| {
                !header.eq_ignore_ascii_case("authorization")
                    && !header.eq_ignore_ascii_case(TOKEN_HEADER)
            });
            request.headers.push((name, value));
            self.exchange.exchange(call, &request)
        };
        let reply = send(false)?;
        if reply.status == 401 && matches!(self.credentials, Credentials::Login { .. }) {
            // The device did not act on a request that it refused for its
            // token, so the session sends it again with a new one.
            return send(true).map_err(|problem| problem.delivered(Delivery::NotSent));
        }
        Ok(reply)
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

    #[test]
    fn a_login_gives_one_token_for_many_requests_and_close_revokes_it() {
        let (session, call) = (login("right"), Call::new());
        assert_eq!(token_of(&session.exchange(&call, &get()).unwrap()), "t1");
        assert_eq!(token_of(&session.exchange(&call, &get()).unwrap()), "t1");
        assert_eq!(*session.exchange.logins.lock().unwrap(), 1);
        session.close(&call).unwrap();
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
}

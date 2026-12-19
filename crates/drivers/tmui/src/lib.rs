// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmui driver: the pages and forms of the Configuration utility, over any
//! [`HttpExchange`]. It logs in through the login form, keeps the session
//! cookies, gets a page, and posts a form. It returns each page with its
//! forms and messages as the page gives them. It has no semantic logic: the
//! tmui codec of the adaptor chooses the fields of a form.
//!
//! It follows no redirect. It sends a page read again after a failure, and a
//! post again only when the device did not get it, or when the device sent
//! it to the login page without acting on it.

use std::fmt;
use std::sync::Mutex;

use bigip_call::credential::CredentialSlot;
use bigip_call::{Call, Class, Delivery, Native, Problem, RetryClass};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};

pub mod html;

pub use html::{Choice, Field, Form, Tag};

/// The source of the problems of this driver.
pub const SOURCE: &str = "driver:tmui";
/// The login page.
pub const LOGIN_PAGE: &str = "/tmui/login.jsp";
/// The login form posts here.
pub const LOGIN: &str = "/tmui/logmein.html";
/// The pages, under this path.
pub const PAGES: &str = "/tmui/Control/jspmap/tmui/";
/// Every form posts here.
pub const FORM: &str = "/tmui/Control/form";
/// The cookies of a session.
pub const COOKIES: &[&str] = &["BIGIPAuthCookie", "BIGIPAuthUsernameCookie"];

/// The native steps of this layer, with their retry classes from the error
/// part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A login through the login form.
    pub const LOGIN: Step = Step::new("tmui:login", RetryClass::Once);
    /// A read of one page.
    pub const PAGE: Step = Step::new("tmui:page", RetryClass::Read);
    /// A post of one form.
    pub const POST: Step = Step::new("tmui:post", RetryClass::Once);

    /// Every step.
    pub const ALL: &[Step] = &[LOGIN, PAGE, POST];
}

/// The account of a session.
#[derive(Clone)]
pub struct Credentials {
    /// The user.
    pub user: String,
    /// The password.
    pub password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// One page, or the reply to one form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// The status.
    pub status: u16,
    /// The target of a redirect, as the device gave it.
    pub location: Option<String>,
    /// The text of the page.
    pub html: String,
    /// The forms of the page.
    pub forms: Vec<Form>,
    /// The messages of the page, such as a refusal of a form.
    pub messages: Vec<String>,
}

impl Page {
    fn of(reply: &HttpReply) -> Self {
        let html = String::from_utf8_lossy(&reply.body).into_owned();
        Self {
            status: reply.status,
            location: header(reply, "location").map(str::to_owned),
            forms: html::forms(&html),
            messages: html::messages(&html),
            html,
        }
    }

    /// The form with this name.
    #[must_use]
    pub fn form(&self, name: &str) -> Option<&Form> {
        self.forms.iter().find(|f| f.name == name)
    }
}

fn header<'r>(reply: &'r HttpReply, name: &str) -> Option<&'r str> {
    reply
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// The reply sends the browser to the login page: the session is not valid,
/// and the device did not act on the request.
fn to_login(reply: &HttpReply) -> bool {
    (300..400).contains(&reply.status)
        && header(reply, "location").is_some_and(|l| l.contains(LOGIN_PAGE))
}

/// The value of `a=b; ...` in a `Set-Cookie` header.
fn cookie(value: &str) -> Option<(String, String)> {
    let pair = value.split(';').next()?;
    let (name, value) = pair.split_once('=')?;
    Some((name.trim().to_owned(), value.trim().to_owned()))
}

/// Percent-encodes one name or value of a form.
#[must_use]
pub fn encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// The body of a form: each name and value, in order.
#[must_use]
pub fn body(fields: &[(String, String)]) -> String {
    fields
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The account of a driver, and where its password comes from.
enum Account {
    /// The password that the program gave.
    Password(Credentials),
    /// The password that the credentials provider of the slot gives at each
    /// login.
    Provided {
        user: String,
        authority: String,
        slot: CredentialSlot,
    },
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password(credentials) => credentials.fmt(f),
            Self::Provided {
                user,
                authority,
                slot,
            } => f
                .debug_struct("Provided")
                .field("user", user)
                .field("authority", authority)
                .field("slot", slot)
                .finish(),
        }
    }
}

/// The tmui driver over one exchange.
pub struct TmuiDriver<E> {
    exchange: E,
    credentials: Account,
    origin: String,
    session: Mutex<Option<Vec<(String, String)>>>,
}

impl<E> fmt::Debug for TmuiDriver<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TmuiDriver")
            .field("credentials", &self.credentials)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl<E: HttpExchange> TmuiDriver<E> {
    /// A driver over the exchange, for one account. The origin of the
    /// referrer is `https://localhost` until [`Self::with_origin`] sets it.
    pub fn new(exchange: E, credentials: Credentials) -> Self {
        Self::of(exchange, Account::Password(credentials))
    }

    /// A driver over the exchange, for `user` on `authority`. At each login
    /// it asks the credentials provider of the slot for the password, and
    /// keeps none.
    pub fn provided(exchange: E, user: &str, authority: &str, slot: CredentialSlot) -> Self {
        Self::of(
            exchange,
            Account::Provided {
                user: user.into(),
                authority: authority.into(),
                slot,
            },
        )
    }

    fn of(exchange: E, credentials: Account) -> Self {
        Self {
            exchange,
            credentials,
            origin: "https://localhost".into(),
            session: Mutex::new(None),
        }
    }

    /// The origin that the referrer of each request names, such as
    /// `https://device.example.net`. The login form refuses a login without
    /// a referrer of its own login page.
    #[must_use]
    pub fn with_origin(mut self, origin: impl Into<String>) -> Self {
        origin
            .into()
            .trim_end_matches('/')
            .clone_into(&mut self.origin);
        self
    }

    /// The exchange.
    pub fn exchange(&self) -> &E {
        &self.exchange
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Vec<(String, String)>>> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Logs in, and keeps the cookies of the session.
    ///
    /// # Errors
    /// `unauthenticated`: `bigip.tmui.login` when the device refuses the
    /// account, or `bigip.tmui.password-expired` when the account must change
    /// its password first. The driver never changes it. A problem of the
    /// exchange as it is.
    pub fn login(&self, call: &Call) -> Result<(), Problem> {
        let body = match &self.credentials {
            Account::Password(credentials) => body(&[
                ("username".into(), credentials.user.clone()),
                ("passwd".into(), credentials.password.clone()),
            ]),
            Account::Provided {
                user,
                authority,
                slot,
            } => {
                // The password lives only for this login.
                let password = slot
                    .resolve(call, authority, user)
                    .map_err(|p| p.source(SOURCE))?;
                body(&[
                    ("username".into(), user.clone()),
                    ("passwd".into(), password.reveal().to_owned()),
                ])
            }
        };
        let request = HttpRequest {
            method: "POST".into(),
            path: LOGIN.into(),
            headers: vec![
                (
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ),
                ("Referer".into(), format!("{}{LOGIN_PAGE}", self.origin)),
            ],
            body: body.into_bytes(),
        };
        let reply = self
            .exchange
            .exchange(call, &request)
            .map_err(|p| p.source(SOURCE))?;
        let cookies: Vec<(String, String)> = reply
            .headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case("set-cookie"))
            .filter_map(|(_, value)| cookie(value))
            .filter(|(name, _)| COOKIES.contains(&name.as_str()))
            .collect();
        let location = header(&reply, "location").unwrap_or_default();
        if location.contains("expired_password") {
            return Err(login_problem(
                &reply,
                Class::Unauthenticated,
                "bigip.tmui.password-expired",
                "the account must change its password before it can use the Configuration utility",
            ));
        }
        if (300..400).contains(&reply.status) && cookies.iter().any(|(n, _)| n == COOKIES[0]) {
            *self.lock() = Some(cookies);
            return Ok(());
        }
        Err(login_problem(
            &reply,
            Class::Unauthenticated,
            "bigip.tmui.login",
            "the Configuration utility refused the login",
        ))
    }

    fn cookies(&self, call: &Call) -> Result<String, Problem> {
        if self.lock().is_none() {
            self.login(call)?;
        }
        Ok(self.lock().as_ref().map_or_else(String::new, |c| {
            c.iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
                .join("; ")
        }))
    }

    /// Sends one request in the session. A reply that sends the browser to
    /// the login page means that the session ended before the device acted:
    /// the driver logs in again and sends the request one more time.
    fn send(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        // The device did not act on a request that it sent to the login
        // page, so the delivery of the second send is its own.
        for _ in 0..2 {
            let mut request = request.clone();
            request.headers.push(("Cookie".into(), self.cookies(call)?));
            let reply = self.exchange.exchange(call, &request)?;
            if !to_login(&reply) {
                return Ok(reply);
            }
            *self.lock() = None;
        }
        Err(Problem::new(
            Class::Unauthenticated,
            "bigip.tmui.session",
            "the Configuration utility ended the session again after a new login",
        )
        .delivered(Delivery::NotSent))
    }

    /// Gets one page, such as `system/sflow/type_settings.jsp?Name=http`,
    /// under [`PAGES`].
    ///
    /// # Errors
    /// The problem of the exchange, or `bigip.tmui.status` for a reply that is
    /// not a page.
    pub fn page(&self, call: &Call, page: &str) -> Result<Page, Problem> {
        let request = HttpRequest::new("GET", format!("{PAGES}{}", page.trim_start_matches('/')))
            .header("Referer", format!("{}{FORM}", self.origin));
        let mut tries = bigip_call::Retrying::new(call, steps::PAGE.class);
        loop {
            call.check()?;
            let problem = match self.send(call, &request) {
                Ok(reply) if reply.status == 200 => return Ok(Page::of(&reply)),
                Ok(reply) => status_problem(&reply, steps::PAGE.class),
                Err(problem) => problem,
            };
            if !tries.again(&problem, None) {
                return Err(tries.fail(problem).source(SOURCE));
            }
        }
    }

    /// Posts one form to [`FORM`], with the query that the submit of the GUI
    /// adds, such as `__handler=...&__source=...`, and each name and value
    /// in order. The device acts on it at most once: it goes again only when
    /// the device did not get it.
    ///
    /// # Errors
    /// The problem of the exchange, or `bigip.tmui.status` for a reply that is
    /// neither a page nor a redirect.
    pub fn post(
        &self,
        call: &Call,
        query: &str,
        fields: &[(String, String)],
    ) -> Result<Page, Problem> {
        let path = if query.is_empty() {
            FORM.to_owned()
        } else {
            format!("{FORM}?{query}")
        };
        let request = HttpRequest {
            method: "POST".into(),
            path,
            headers: vec![
                (
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ),
                ("Referer".into(), format!("{}{FORM}", self.origin)),
            ],
            body: body(fields).into_bytes(),
        };
        let mut tries = bigip_call::Retrying::new(call, steps::POST.class);
        loop {
            call.check()?;
            let problem = match self.send(call, &request) {
                Ok(reply) if reply.status == 200 || (300..400).contains(&reply.status) => {
                    return Ok(Page::of(&reply));
                }
                Ok(reply) => status_problem(&reply, steps::POST.class),
                Err(problem) => problem,
            };
            if !tries.again(&problem, None) {
                return Err(tries.fail(problem).source(SOURCE));
            }
        }
    }
}

fn login_problem(reply: &HttpReply, class: Class, code: &str, message: &str) -> Problem {
    Problem::new(class, code, message)
        .step(steps::LOGIN.class)
        .source(SOURCE)
        .native(Native {
            status: Some(reply.status),
            ..Native::default()
        })
}

/// The problem of a reply with a status that is not a page. The class comes
/// from the status.
fn status_problem(reply: &HttpReply, step: RetryClass) -> Problem {
    let class = match reply.status {
        401 => Class::Unauthenticated,
        403 => Class::Denied,
        404 => Class::NotFound,
        429 => Class::Exhausted,
        500..=599 => Class::Unavailable,
        _ => Class::Refused,
    };
    // A gateway error comes from the web front: the request may have reached
    // the server behind it.
    let delivery = if matches!(reply.status, 502..=504) {
        Delivery::MaybeDelivered
    } else {
        Delivery::Answered
    };
    Problem::new(
        class,
        "bigip.tmui.status",
        format!("the Configuration utility replied {}", reply.status),
    )
    .step(step)
    .delivered(delivery)
    .native(Native {
        status: Some(reply.status),
        ..Native::default()
    })
}

#[cfg(test)]
mod tests;

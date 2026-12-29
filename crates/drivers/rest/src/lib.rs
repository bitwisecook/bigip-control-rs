// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The iControl REST driver. It mirrors the native API: requests, replies,
//! transactions and their commands. It holds no semantic logic.
//!
//! The driver sends a read again, and an exchange that the transport reports
//! `NotSent`. It reports the delivery of every other exchange as it is. A
//! write through this driver is a raw write: it has no fence, journal,
//! preview or outcome.
//!
//! A body can hold a secret token in a field for a secret. Just before the
//! send, the driver gets the value from its resolver and puts it in place of
//! the token, only over a transport that protects secrets. No problem that it
//! gives contains the value.

use std::sync::Arc;

use bigip_call::{Call, Class, Delivery, DeviceIdentity, Native, Problem, RetryClass};
use bigip_secrets::SecretResolver;
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value, json};

#[cfg(not(target_family = "wasm"))]
pub mod broker;
pub mod logout;
pub mod routes;
mod session;

pub use session::{Credentials, Session};

/// Accepts or refuses the value of a secret before the send: the JSON pointer
/// of its field in the body, its token and its value. The problem must not
/// have the value in it.
pub type SecretCheck<'a> =
    &'a dyn Fn(&str, &bigip_call::secret::SecretToken, &str) -> Result<(), Problem>;

/// What the device says when the program that packs a UCS fails.
const SAVE_FAILED: &str = "UCS saving process failed";

/// The message of [`RestDriver::save_encrypted_ucs`] when the program that
/// packs the UCS failed on the device.
pub const LEFT_SOCKET: &str = "the encrypted UCS save did not succeed, and the device gives no cause. One known cause is a socket that an earlier encrypted save over tmsh left in the home folder of an account, such as /home/admin/.gnupg/S.gpg-agent. It stops each UCS save over REST. Remove it, or save over tmsh";

/// Removes each value of a secret from the text of a problem.
fn hide(mut problem: Problem, values: &[bigip_secrets::SecretValue]) -> Problem {
    for value in values {
        let Ok(text) = value.reveal_text() else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        if let Some(native) = problem.native.text.as_mut() {
            *native = native.replace(text, "<secret>");
        }
        problem.message = problem.message.replace(text, "<secret>");
    }
    problem
}

fn login_text(secret: &bigip_secrets::SecretValue) -> Result<&str, Problem> {
    secret.reveal_text().map_err(|_| {
        bigip_call::secret::problem("invalid_value", "the bootstrap password is not text")
    })
}

/// Collects each string of a protected document, with the names, longest first.
fn document_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) if !text.is_empty() => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| document_strings(item, out)),
        Value::Object(fields) => fields.values().for_each(|item| document_strings(item, out)),
        _ => {}
    }
    out.sort_by_key(|text| std::cmp::Reverse(text.len()));
}

/// The text without the strings of a protected document. A short input, such as `80`,
/// goes only where it is a word, because most text has its letters.
fn masked(text: &str, inputs: &[String]) -> String {
    const SHORT: usize = 4;
    let mut shown = text.to_owned();
    for input in inputs {
        // The device can write a character of a value with a backslash.
        let escaped: String = input
            .chars()
            .flat_map(|c| {
                (!c.is_alphanumeric())
                    .then_some('\\')
                    .into_iter()
                    .chain([c])
            })
            .collect();
        for form in [&escaped, input] {
            let mut out = String::new();
            let mut rest = &*shown;
            while let Some(at) = rest.find(&**form) {
                let (before, found) = rest.split_at(at);
                let after = &found[form.len()..];
                let is_word = !before.ends_with(char::is_alphanumeric)
                    && !after.starts_with(char::is_alphanumeric);
                out.push_str(before);
                out.push_str(if form.len() >= SHORT || is_word {
                    "<secret>"
                } else {
                    form
                });
                rest = after;
            }
            out.push_str(rest);
            shown = out;
        }
    }
    shown
}

/// Overwrites each string of a JSON value in memory.
fn zeroize_strings(value: &mut Value) {
    match value {
        Value::String(text) => zeroize::Zeroize::zeroize(text),
        Value::Array(items) => items.iter_mut().for_each(zeroize_strings),
        Value::Object(fields) => fields.values_mut().for_each(zeroize_strings),
        _ => {}
    }
}

/// The native steps of this layer, with their retry classes from the
/// error part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A read of a path.
    pub const READ: Step = Step::new("rest:read", RetryClass::Read);
    /// A login: a new token, with no effect on the configuration.
    pub const LOGIN: Step = Step::new("rest:login", RetryClass::Read);
    /// A part of a file at its place: the same write again.
    pub const UPLOAD_PART: Step = Step::new("rest:upload-part", RetryClass::Idempotent);
    /// A part of a file.
    pub const DOWNLOAD_PART: Step = Step::new("rest:download-part", RetryClass::Read);
    /// The start of a transaction. An orphan expires on the device.
    pub const BEGIN: Step = Step::new("rest:transaction-begin", RetryClass::Create);
    /// A request queued in a transaction.
    pub const STEP: Step = Step::new("rest:transaction-step", RetryClass::Session);
    /// The commit of a transaction.
    pub const COMMIT: Step = Step::new("rest:transaction-commit", RetryClass::Once);
    /// The delete of a transaction that was not committed.
    pub const DISCARD: Step = Step::new("rest:transaction-discard", RetryClass::Idempotent);

    /// Every step.
    pub const ALL: &[Step] = &[
        READ,
        LOGIN,
        UPLOAD_PART,
        DOWNLOAD_PART,
        BEGIN,
        STEP,
        COMMIT,
        DISCARD,
    ];
}

/// The header that queues a request in a transaction.
pub const COORDINATION: &str = "X-F5-REST-Coordination-Id";

/// The REST driver over one HTTP exchange.
pub struct RestDriver<E> {
    exchange: E,
    breaker: bigip_call::Breaker,
    classify: bigip_call::Classifier,
    secrets: Option<Arc<dyn SecretResolver>>,
    /// Set once a body held a secret. From then on, an error keeps its status
    /// and codes, and loses the text of the device, which can repeat a value.
    sent_secret: std::sync::atomic::AtomicBool,
}

/// A transaction as the device gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    /// Its ID.
    pub id: u64,
    /// Its state, such as `UPDATING`, `COMPLETED` or `FAILED`.
    pub state: String,
    /// The failure text of the device, if any.
    pub failure: Option<String>,
}

/// The reply of the device to one queued command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queued {
    /// The body that the device gave.
    pub reply: Value,
}

impl<E: std::fmt::Debug> std::fmt::Debug for RestDriver<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RestDriver")
            .field("exchange", &self.exchange)
            .field("secrets", &self.secrets.is_some())
            .field("sent_secret", &self.sent_secret)
            .finish_non_exhaustive()
    }
}

impl<E: HttpExchange> RestDriver<E> {
    /// A driver over the exchange. The [`bigip_call::RetryPolicy`] of each
    /// call sets its second tries.
    pub fn new(exchange: E) -> Self {
        Self {
            exchange,
            breaker: bigip_call::Breaker::default(),
            classify: bigip_call::unclassified,
            secrets: None,
            sent_secret: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The driver with a classifier of native message IDs.
    #[must_use]
    pub fn with_classifier(mut self, classify: bigip_call::Classifier) -> Self {
        self.classify = classify;
        self
    }

    /// The driver with the resolver for the secret tokens in its bodies.
    #[must_use]
    pub fn with_secrets(mut self, resolver: Arc<dyn SecretResolver>) -> Self {
        self.secrets = Some(resolver);
        self
    }

    /// The resolver for the secret tokens in its bodies, if it has one.
    #[must_use]
    pub fn secrets(&self) -> Option<Arc<dyn SecretResolver>> {
        self.secrets.clone()
    }

    /// The exchange.
    pub fn exchange(&self) -> &E {
        &self.exchange
    }

    /// Whether a body of this driver can hold a secret token: the exchange
    /// verifies the device, and the driver has a resolver.
    ///
    /// # Errors
    /// `bigip.secret.not-allowed` or `bigip.secret.no-resolver`, sent never.
    pub fn carries_secrets(&self) -> Result<(), Problem> {
        if !self.exchange.protects_secrets() {
            return Err(bigip_call::secret::problem(
                "not_allowed",
                "a secret goes only through a transport that verifies the device",
            )
            .delivered(Delivery::NotSent));
        }
        if self.secrets.is_none() {
            return Err(bigip_call::secret::problem(
                "no_resolver",
                "the driver has no secret resolver",
            )
            .delivered(Delivery::NotSent));
        }
        Ok(())
    }

    /// Makes one Basic-authenticated read of the version route before an
    /// iControl REST token session exists. The caller supplies the plain
    /// HTTP carrier so a session cannot replace the credentials or retry.
    /// # Errors
    /// A transport or resolver failure. The reply never enters native errors.
    pub fn probe_login<T>(
        &self,
        call: &Call,
        account: &str,
        token: &bigip_call::secret::SecretToken,
        classify: impl FnOnce(u16, &[u8]) -> T,
    ) -> Result<T, Problem> {
        use zeroize::Zeroizing;

        call.check()?;
        let secret = self.login_secret(token)?;
        let password = login_text(&secret)?;
        let request = HttpRequest::new("GET", "/mgmt/tm/sys/version");
        let reply = self.login_exchange(call, account, password, request)?;
        let body = Zeroizing::new(reply.body);
        Ok(classify(reply.status, &body))
    }

    /// Sends one protected password change after an authenticated probe and
    /// the caller's durable submission boundary. Returns only the HTTP status.
    /// # Errors
    /// A refused probe, failure to record submission, or redacted transport problem.
    pub fn change_expired_password(
        &self,
        call: &Call,
        account: &str,
        current: &bigip_call::secret::SecretToken,
        replacement: &bigip_call::secret::SecretToken,
        expired: impl FnOnce(u16, &[u8]) -> bool,
        before_send: impl FnOnce() -> Result<(), Problem>,
    ) -> Result<u16, Problem> {
        use zeroize::Zeroizing;

        #[derive(serde::Serialize)]
        struct Passwords<'a> {
            #[serde(rename = "oldPassword")]
            old: &'a str,
            password: &'a str,
        }

        call.check()?;
        if matches!(account, "" | "." | "..")
            || !account
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                "invalid password-change account",
            ));
        }
        let current = self.login_secret(current)?;
        let replacement = self.login_secret(replacement)?;
        let old = login_text(&current)?;
        let new = login_text(&replacement)?;
        if old == new {
            return Err(bigip_call::secret::problem(
                "invalid_value",
                "the replacement password equals the current password",
            ));
        }
        let probe = self
            .login_exchange(
                call,
                account,
                old,
                HttpRequest::new("GET", "/mgmt/tm/sys/version"),
            )
            .map_err(|error| error.delivered(Delivery::NotSent))?;
        let evidence = Zeroizing::new(probe.body);
        if !expired(probe.status, &evidence) {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the supplied credential no longer proves an expired password",
            ));
        }
        let body = serde_json::to_string(&Passwords { old, password: new })
            .map(Zeroizing::new)
            .map_err(|_| {
                bigip_call::secret::problem("invalid_value", "cannot encode the password change")
            })?;
        call.check()?;
        before_send()?;
        let request =
            HttpRequest::new("PATCH", format!("/mgmt/shared/authz/users/{account}")).json(&body);
        let reply = self.login_exchange(call, account, old, request)?;
        // Even a successful reply can echo encryptedPassword. Never parse it.
        let _body = Zeroizing::new(reply.body);
        Ok(reply.status)
    }

    fn login_secret(
        &self,
        token: &bigip_call::secret::SecretToken,
    ) -> Result<bigip_secrets::SecretValue, Problem> {
        self.carries_secrets()?;
        let resolver = self.secrets.as_deref().ok_or_else(|| {
            bigip_call::secret::problem("no_resolver", "the driver has no secret resolver")
        })?;
        bigip_secrets::resolve(resolver, token)
            .map_err(|error| bigip_call::secret::problem(error.reason(), error.to_string()))
    }

    fn login_exchange(
        &self,
        call: &Call,
        account: &str,
        password: &str,
        mut request: HttpRequest,
    ) -> Result<HttpReply, Problem> {
        use base64::Engine as _;
        use zeroize::{Zeroize as _, Zeroizing};

        if let Err(problem) = call.check() {
            request.body.zeroize();
            return Err(problem);
        }
        if account.is_empty()
            || account
                .bytes()
                .any(|byte| byte == b':' || byte.is_ascii_control())
        {
            request.body.zeroize();
            return Err(Problem::new(
                Class::Invalid,
                "bigip.key.invalid",
                "the selected account is not valid for HTTP Basic authentication",
            ));
        }
        let pair = Zeroizing::new(format!("{account}:{password}"));
        let encoded =
            Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(pair.as_bytes()));
        request.headers.push((
            "Authorization".into(),
            format!("Basic {}", encoded.as_str()),
        ));
        let response = self.exchange.exchange(call, &request);
        if let Some((_, mut auth)) = request.headers.pop() {
            auth.zeroize();
        }
        request.body.zeroize();
        response.map_err(|problem| {
            let mut redacted = Problem::new(
                Class::Unavailable,
                "bigip.transport.failed",
                "the bootstrap credential exchange did not get a reply",
            )
            .operation("baseline.first-contact")
            .delivered(problem.delivery);
            redacted.retry = bigip_call::Advice::Never;
            redacted
        })
    }

    /// Submits a protected JSON document from the secret resolver once. The
    /// codec checks and prepares the resolved document before the exchange.
    ///
    /// # Errors
    /// The resolver, validation or driver problem with its delivery.
    pub fn post_secret_document(
        &self,
        call: &Call,
        path: &str,
        token: &bigip_call::secret::SecretToken,
        prepare: impl FnOnce(&mut Value) -> Result<(), Problem>,
    ) -> Result<Value, Problem> {
        self.send_secret_document(call, "POST", path, token, prepare)
    }

    /// Patches a protected JSON document once after codec validation.
    ///
    /// # Errors
    /// The resolver, validation or driver problem with its delivery.
    pub fn patch_secret_document(
        &self,
        call: &Call,
        path: &str,
        token: &bigip_call::secret::SecretToken,
        prepare: impl FnOnce(&mut Value) -> Result<(), Problem>,
    ) -> Result<Value, Problem> {
        self.send_secret_document(call, "PATCH", path, token, prepare)
    }

    fn send_secret_document(
        &self,
        call: &Call,
        method: &str,
        path: &str,
        token: &bigip_call::secret::SecretToken,
        prepare: impl FnOnce(&mut Value) -> Result<(), Problem>,
    ) -> Result<Value, Problem> {
        call.check()?;
        self.carries_secrets()?;
        let resolver = self.secrets.as_deref().ok_or_else(|| {
            bigip_call::secret::problem("no_resolver", "the driver has no secret resolver")
        })?;
        let value = bigip_secrets::resolve(resolver, token)
            .map_err(|error| bigip_call::secret::problem(error.reason(), error.to_string()))?;
        let text = value.reveal_text().map_err(|_| {
            bigip_call::secret::problem("invalid_value", "the protected document is not text")
        })?;
        let mut document = serde_json::from_str(text).map_err(|_| {
            bigip_call::secret::problem("invalid_value", "the protected document is not JSON")
        })?;
        let mut inputs = zeroize::Zeroizing::new(Vec::new());
        document_strings(&document, &mut inputs);
        let validated = prepare(&mut document);
        let body = validated.map(|()| zeroize::Zeroizing::new(document.to_string()));
        zeroize_strings(&mut document);
        let mut request = HttpRequest::new(method, path).json(&body?);
        self.sent_secret
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let result = self.send_raw(call, &request, RetryClass::Once);
        zeroize::Zeroize::zeroize(&mut request.body);
        let reply = result.map_err(|problem| {
            let mut problem = hide(problem, &[value]);
            // The text is of this request, so only its own strings can be in it.
            let text = problem.native.text.as_mut();
            text.into_iter()
                .chain([&mut problem.message])
                .for_each(|text| *text = masked(text, &inputs));
            problem
        })?;
        json_reply(&reply.body)
    }

    /// The body of an encrypted UCS save, with the value of the passphrase.
    fn encrypted_save(
        &self,
        name: &str,
        token: &bigip_call::secret::SecretToken,
    ) -> Result<zeroize::Zeroizing<String>, Problem> {
        let refuse = |reason: &str, message: String| {
            bigip_call::secret::problem(reason, message).delivered(Delivery::NotSent)
        };
        self.carries_secrets()?;
        let resolver = self
            .secrets
            .as_deref()
            .ok_or_else(|| refuse("no_resolver", "the driver has no secret resolver".into()))?;
        let value = bigip_secrets::resolve(resolver, token)
            .map_err(|error| refuse(error.reason(), error.to_string()))?;
        let text = value.reveal_text().map_err(|_| {
            refuse(
                "invalid_value",
                format!("the value for {token} is not text"),
            )
        })?;
        let word = bigip_secrets::ucs_passphrase(text).ok_or_else(|| {
            let mut problem = Problem::new(
                Class::Invalid,
                "bigip.artefact.passphrase",
                bigip_secrets::UCS_PASSPHRASE,
            )
            .delivered(Delivery::NotSent);
            problem.retry = bigip_call::Advice::Never;
            problem
        })?;
        let mut body = json!({
            "command": "save", "name": name,
            "options": [{"passphrase": word.as_str()}],
        });
        let text = zeroize::Zeroizing::new(body.to_string());
        zeroize_strings(&mut body);
        Ok(text)
    }

    /// Requests one encrypted UCS save through verified iControl REST.
    ///
    /// The caller qualifies the save and verifies the resulting file. This
    /// method never resubmits after a possible delivery.
    /// # Errors
    /// An invalid name, a protected transport or resolver failure, a native
    /// refusal, or an acknowledgement that does not identify this save.
    pub fn save_encrypted_ucs(
        &self,
        call: &Call,
        name: &str,
        passphrase: &bigip_call::secret::SecretToken,
    ) -> Result<(), Problem> {
        let stem = name.strip_suffix(".ucs").unwrap_or_default();
        if stem.is_empty()
            || name.len() > 128
            || !stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
            || stem.starts_with(['.', '-'])
        {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.file.name",
                "supply a UCS file name",
            ));
        }
        call.check()?;
        let body = self.encrypted_save(name, passphrase)?;
        let mut request = HttpRequest::new("POST", "/mgmt/tm/sys/ucs").json(&body);
        let result = self.send_raw(call, &request, RetryClass::Once);
        zeroize::Zeroize::zeroize(&mut request.body);
        let mut raw = result.map_err(|problem| {
            // The device gives the passphrase back in its text, so no part of
            // the text goes on.
            let failed = problem.native.text.as_deref();
            let is_cut_short = failed.is_some_and(|text| text.contains(SAVE_FAILED));
            let mut safe = Problem::new(
                problem.class,
                &problem.code,
                if is_cut_short {
                    LEFT_SOCKET
                } else {
                    "the encrypted UCS save did not succeed"
                },
            )
            .step(RetryClass::Once)
            .delivered(problem.delivery);
            safe.native.status = problem.native.status;
            if problem.delivery != Delivery::MaybeDelivered {
                safe.retry = bigip_call::Advice::Never;
            }
            safe
        })?;
        let parsed = serde_json::from_slice::<Value>(&raw.body);
        zeroize::Zeroize::zeroize(&mut raw.body);
        let unconfirmed = || {
            Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                "the reply did not acknowledge the encrypted UCS save",
            )
            .delivered(Delivery::Answered)
            .step(RetryClass::Once)
        };
        let mut reply = parsed.map_err(|_| unconfirmed())?;
        let empty = |value: &Value| value.is_null() || value.as_str() == Some("");
        let acknowledged = reply["kind"] == "tm:sys:ucs:savestate"
            && reply["command"] == "save"
            && reply["name"] == name
            && empty(&reply["commandResult"])
            && reply
                .pointer("/apiRawValues/apiAnonymous")
                .is_none_or(empty);
        zeroize_strings(&mut reply);
        if acknowledged {
            Ok(())
        } else {
            Err(unconfirmed())
        }
    }

    /// Inspects a bound route, preserving any HTTP status, repeated headers
    /// and body bytes in the reply. Makes one request to the exchange.
    ///
    /// # Errors
    /// The call or transport problem. HTTP failure status remains a reply.
    pub fn inspect_endpoint(
        &self,
        call: &Call,
        endpoint: &routes::EndpointPath,
        method: routes::InspectMethod,
    ) -> Result<HttpReply, Problem> {
        call.check()?;
        let request = HttpRequest::new(method.as_str(), endpoint.as_str()).header("Accept", "*/*");
        self.exchange
            .exchange(call, &request)
            .map_err(|problem| problem.source(SOURCE))
    }

    /// Inspects a bound route and verifies the reviewed member and build before
    /// returning its response.
    /// # Errors
    /// A transport failure or an identity read or mismatch.
    pub fn inspect_pinned(
        &self,
        call: &Call,
        identity: &DeviceIdentity,
        endpoint: &routes::EndpointPath,
        method: routes::InspectMethod,
    ) -> Result<HttpReply, Problem> {
        let reply = self.inspect_endpoint(call, endpoint, method)?;
        self.verify_appliance(call, identity, endpoint.as_str())?;
        Ok(reply)
    }

    /// Sends one request with the retry class of its operation, and gives the
    /// JSON body of a reply with a success status.
    ///
    /// # Errors
    /// The problem of the transport with its delivery, or the native error of
    /// the device with its status and message ID.
    pub fn send(
        &self,
        call: &Call,
        request: &HttpRequest,
        class: RetryClass,
    ) -> Result<Value, Problem> {
        let reply = self
            .send_raw(call, request, class)
            .map_err(|problem| self.redact_native_error(problem))?;
        json_reply(&reply.body)
    }

    fn redact_native_error(&self, mut problem: Problem) -> Problem {
        if self.sent_secret.load(std::sync::atomic::Ordering::SeqCst) {
            problem.native.text = None;
        }
        problem
    }

    /// Sends one request with the retry class of its operation, and gives the
    /// reply with a success status as it is, for a body that is not JSON.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn send_raw(
        &self,
        call: &Call,
        request: &HttpRequest,
        class: RetryClass,
    ) -> Result<HttpReply, Problem> {
        self.send_accepting(call, request, class, |_| false)
    }

    /// Reads one bound object by name and native kind. An error document
    /// proves absence only when it describes the requested resource.
    /// # Errors
    /// The problem of the read or an unexpected status or response body.
    pub fn get_named(
        &self,
        call: &Call,
        endpoint: &routes::EndpointPath,
        native_kind: &str,
        name: &str,
    ) -> Result<Option<Value>, Problem> {
        let path = endpoint.as_str();
        let request = HttpRequest::new("GET", path).header("Accept", "application/json");
        let reply = self
            .send_accepting(call, &request, steps::READ.class, |reply| {
                object_absence(reply, path, name)
            })
            .map_err(|mut problem| {
                if problem.class == Class::NotFound && problem.native.status == Some(404) {
                    problem.class = Class::Unknown;
                }
                self.redact_native_error(problem)
            })?;
        if !(200..300).contains(&reply.status) {
            return Ok(None);
        }
        let body = json_reply(&reply.body)?;
        if body["kind"] != native_kind || body["fullPath"] != name {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                format!("the REST reply is not the requested {native_kind} {name}"),
            )
            .delivered(Delivery::Answered));
        }
        Ok(Some(body))
    }

    fn send_accepting(
        &self,
        call: &Call,
        request: &HttpRequest,
        class: RetryClass,
        accept: impl Fn(&HttpReply) -> bool,
    ) -> Result<HttpReply, Problem> {
        let mut tries = bigip_call::Retrying::new(call, class);
        self.breaker.check().map_err(|p| p.source(SOURCE))?;
        loop {
            call.check()?;
            let problem = match self.exchange.exchange(call, request) {
                Ok(reply) if (200..300).contains(&reply.status) || accept(&reply) => {
                    self.breaker.record(false);
                    return Ok(reply);
                }
                Ok(reply) => {
                    let mut problem = reply_error(&request.path, &reply, class);
                    (self.classify)(&mut problem);
                    self.breaker.record(problem.class == Class::Unavailable);
                    // A limit of requests: the device can say when to come again.
                    if reply.status == 429 {
                        if tries.again_limited(&problem, retry_after(&reply.headers)) {
                            continue;
                        }
                    } else if problem.class == Class::Unavailable
                        && tries.again(&problem, None)
                        && self.breaker.check().is_ok()
                    {
                        // A gateway error or a restart of the REST service:
                        // only a read goes again.
                        continue;
                    }
                    problem
                }
                Err(problem) => {
                    self.breaker.record(problem.class == Class::Unavailable);
                    // A pause that starts here does not hide the failure.
                    if tries.again(&problem, None) && self.breaker.check().is_ok() {
                        continue;
                    }
                    problem
                }
            };
            return Err(tries.fail(problem).source(SOURCE));
        }
    }

    /// Sends one part of a file to a file transfer route, such as
    /// `/mgmt/shared/file-transfer/uploads`. The part starts at `offset` of a
    /// file of `total` bytes. A part at the same place is the same write, so
    /// it can go again.
    ///
    /// # Errors
    /// As [`Self::send`]; `invalid` for an empty part or a part that does not
    /// fit in the file.
    pub fn upload_part(
        &self,
        call: &Call,
        route: &str,
        name: &str,
        offset: u64,
        total: u64,
        part: &[u8],
    ) -> Result<Value, Problem> {
        let end = offset + part.len() as u64;
        if part.is_empty() || end > total {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.file.part",
                "the part is empty, or it does not fit in the file",
            ));
        }
        let mut request = HttpRequest::new("POST", format!("{route}/{name}"));
        request.headers = vec![
            ("Content-Type".into(), "application/octet-stream".into()),
            (
                "Content-Range".into(),
                format!("{offset}-{}/{total}", end - 1),
            ),
        ];
        request.body = part.to_vec();
        self.send(call, &request, steps::UPLOAD_PART.class)
    }

    /// Gets one part of a file from a file transfer route, such as
    /// `/mgmt/shared/file-transfer/ucs-downloads`: at most `size` bytes from
    /// `offset`. Gives the bytes and the size of the whole file.
    ///
    /// # Errors
    /// As [`Self::send`]; `integrity` for a reply whose range is not the
    /// range that was asked for.
    pub fn download_part(
        &self,
        call: &Call,
        route: &str,
        name: &str,
        offset: u64,
        size: u64,
    ) -> Result<(Vec<u8>, u64), Problem> {
        let mut request = HttpRequest::new("GET", format!("{route}/{name}"));
        let last = offset + size.max(1) - 1;
        request.headers = vec![("Content-Range".into(), format!("{offset}-{last}/0"))];
        let reply = self.send_raw(call, &request, steps::DOWNLOAD_PART.class)?;
        let range = reply
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-range"))
            .map(|(_, value)| value.as_str());
        let total = match range.and_then(parse_range) {
            Some((start, _, total)) if start == offset => total,
            None if offset == 0 => reply.body.len() as u64,
            _ => {
                return Err(Problem::new(
                    Class::Integrity,
                    "bigip.file.range",
                    "the reply has another range of the file",
                )
                .delivered(Delivery::Answered));
            }
        };
        Ok((reply.body, total))
    }

    /// Reads one path.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn get(&self, call: &Call, path: &str) -> Result<Value, Problem> {
        self.send(call, &HttpRequest::new("GET", path), steps::READ.class)
    }

    /// Reads a path whose service can return an observation with an error
    /// status. The caller must positively identify that observation in the
    /// response. Other responses retain the ordinary GET error and retry policy.
    ///
    /// # Errors
    /// As [`Self::get`].
    pub fn get_accepting(
        &self,
        call: &Call,
        path: &str,
        accept: impl Fn(&HttpReply) -> bool,
    ) -> Result<Value, Problem> {
        let reply = self
            .send_accepting(
                call,
                &HttpRequest::new("GET", path),
                steps::READ.class,
                accept,
            )
            .map_err(|problem| self.redact_native_error(problem))?;
        json_reply(&reply.body)
    }

    /// Reads the local member and running build from this REST session.
    ///
    /// # Errors
    /// The reads must identify a single local device and a complete software version.
    pub fn appliance_identity(&self, call: &Call) -> Result<DeviceIdentity, Problem> {
        let version = self.get(call, "/mgmt/tm/sys/version")?;
        let (version, build) = software_version(&version).ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                "system version is missing",
            )
            .delivered(Delivery::Answered)
        })?;
        let devices = self.get(call, "/mgmt/tm/cm/device")?;
        let member = local_member(&devices).ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                "local HA member is missing or ambiguous",
            )
            .delivered(Delivery::Answered)
        })?;
        Ok(DeviceIdentity {
            member,
            version,
            build,
        })
    }

    /// Checks that the session still reaches the reviewed appliance and running build.
    ///
    /// # Errors
    /// The problem of the read or an integrity error if the identity changed.
    pub fn verify_appliance(
        &self,
        call: &Call,
        expected: &DeviceIdentity,
        subject: &str,
    ) -> Result<(), Problem> {
        if self.appliance_identity(call)? != *expected {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.device.identity-changed",
                format!("the snapshot belongs to another device or build: {subject}"),
            )
            .delivered(Delivery::Answered));
        }
        Ok(())
    }

    /// Reads paths in one exchange where the carrier can, such as one shell
    /// command. A failed batch goes again as a whole, because it only reads.
    ///
    /// # Errors
    /// The problem of the first path that failed.
    pub fn get_all(&self, call: &Call, paths: &[String]) -> Result<Vec<Value>, Problem> {
        let requests: Vec<HttpRequest> = paths.iter().map(|p| HttpRequest::new("GET", p)).collect();
        let mut tries = bigip_call::Retrying::new(call, steps::READ.class);
        self.breaker.check().map_err(|p| p.source(SOURCE))?;
        loop {
            call.check()?;
            match self.exchange.batch(call, &requests) {
                Ok(replies) => {
                    self.breaker.record(false);
                    let mut answered = paths.iter().zip(&replies);
                    if let Some((path, limited)) = answered.find(|(_, reply)| reply.status == 429) {
                        let mut problem = reply_error(path, limited, steps::READ.class);
                        (self.classify)(&mut problem);
                        if tries.again_limited(&problem, retry_after(&limited.headers)) {
                            continue;
                        }
                        return Err(tries.fail(problem).source(SOURCE));
                    }
                    return paths
                        .iter()
                        .zip(&replies)
                        .map(|(path, reply)| self.body(path, reply))
                        .collect();
                }
                Err(problem) => {
                    self.breaker.record(problem.class == Class::Unavailable);
                    if !tries.again(&problem, None) || self.breaker.check().is_err() {
                        return Err(tries.fail(problem).source(SOURCE));
                    }
                }
            }
        }
    }

    /// The JSON body of one reply of a batch, or its native error.
    fn body(&self, path: &str, reply: &HttpReply) -> Result<Value, Problem> {
        if !(200..300).contains(&reply.status) {
            let mut problem = reply_error(path, reply, steps::READ.class);
            (self.classify)(&mut problem);
            return Err(problem);
        }
        if reply.body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&reply.body).map_err(|e| {
            Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                format!("the reply is not JSON: {e}"),
            )
            .delivered(Delivery::Answered)
            .source(SOURCE)
        })
    }

    /// Every item of a collection, page by page with `$top` and `$skip`.
    ///
    /// # Errors
    /// As [`Self::send`], and `integrity` for pages that do not add up.
    pub fn collection(&self, call: &Call, path: &str) -> Result<Vec<Value>, Problem> {
        let join = if path.contains('?') { '&' } else { '?' };
        let mut items: Vec<Value> = vec![];
        let mut progress = CollectionProgress::default();
        loop {
            let mut page = self.get(
                call,
                &format!("{path}{join}%24top={PAGE}&%24skip={}", items.len()),
            )?;
            let found = page_items(&mut page, path)?;
            // A service that ignores `$skip` must not keep the read running.
            if found.first().is_some_and(|first| items.contains(first)) {
                return Err(unpaged(format!("{path}: the same page came again")));
            }
            let more = progress.advance(&page, found.len(), PAGE, path)?;
            items.extend(found);
            if !more {
                return Ok(items);
            }
        }
    }

    /// Follows a task until `done` says that it has a final state, or until
    /// `follow` ends. Gives the last state that the device showed. Each
    /// service shows a final state in its own way, so the caller gives the
    /// test.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn follow(
        &self,
        call: &Call,
        path: &str,
        follow: std::time::Duration,
        done: fn(&Value) -> bool,
    ) -> Result<Value, Problem> {
        let start = bigip_call::clock::Instant::now();
        loop {
            let task = self.get(call, path)?;
            if done(&task) || start.elapsed() >= follow {
                return Ok(task);
            }
            call.check()?;
            bigip_call::clock::sleep(std::time::Duration::from_millis(500))?;
        }
    }

    /// Starts a transaction.
    ///
    /// # Errors
    /// As [`Self::send`]. The create of a transaction is not sent again after a
    /// possible delivery: an orphan transaction expires on the device.
    pub fn begin(&self, call: &Call) -> Result<u64, Problem> {
        let reply = self.send(
            call,
            &HttpRequest::new("POST", "/mgmt/tm/transaction").json("{}"),
            steps::BEGIN.class,
        )?;
        reply["transId"].as_u64().ok_or_else(|| {
            Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                "the transaction has no ID",
            )
            .delivered(Delivery::Answered)
        })
    }

    /// Queues one request in a transaction.
    ///
    /// # Errors
    /// As [`Self::send`], with the retry class `session`.
    pub fn queue(
        &self,
        call: &Call,
        transaction: u64,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Result<Queued, Problem> {
        self.queue_checked(call, transaction, method, path, body, &|_, _, _| Ok(()))
    }

    /// Queues one request in a transaction, after `check` accepts the value of
    /// each secret token in its body.
    ///
    /// # Errors
    /// As [`Self::queue`], or the problem of `check`, with nothing queued.
    pub fn queue_checked(
        &self,
        call: &Call,
        transaction: u64,
        method: &str,
        path: &str,
        body: &Value,
        check: SecretCheck<'_>,
    ) -> Result<Queued, Problem> {
        let request = HttpRequest::new(method, path).header(COORDINATION, transaction.to_string());
        // A DELETE has no body.
        if body.is_null() {
            let reply = self.send(call, &request, steps::STEP.class)?;
            return Ok(Queued { reply });
        }
        let reply = self.send_filled(call, request, body, steps::STEP.class, check)?;
        Ok(Queued { reply })
    }

    /// Sends one JSON body with the value of each secret token in its place.
    /// The check gets the pointer, the token and the value of each secret before
    /// the send.
    ///
    /// # Errors
    /// As [`Self::send`], or a secret problem that is `not-sent` when the
    /// transport or the resolver cannot supply a token.
    pub fn send_filled(
        &self,
        call: &Call,
        request: HttpRequest,
        body: &Value,
        class: RetryClass,
        check: SecretCheck<'_>,
    ) -> Result<Value, Problem> {
        let (mut text, values) = self.filled(body, check)?;
        if !values.is_empty() {
            self.sent_secret
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let mut request = request.json(&text);
        let result = self.send(call, &request, class);
        zeroize::Zeroize::zeroize(&mut text);
        zeroize::Zeroize::zeroize(&mut request.body);
        result.map_err(|problem| hide(problem, &values))
    }

    /// Sends a document to a service that has its own form for a secret, one
    /// time. `fill` puts the values of the tokens in the copy that goes out.
    /// `accept` selects a reply with an error status that is an answer of the
    /// service. Such a reply can hold a secret.
    ///
    /// # Errors
    /// As [`Self::send_filled`]. The problem has no native text if the document
    /// has a secret.
    pub fn send_document(
        &self,
        call: &Call,
        request: HttpRequest,
        mut body: Value,
        tokens: &[bigip_call::secret::SecretToken],
        fill: impl FnOnce(&mut Value, &[bigip_secrets::SecretValue]) -> Result<(), Problem>,
        accept: impl Fn(&HttpReply) -> bool,
    ) -> Result<(u16, Value), Problem> {
        let refuse = |reason: &str, message: String| {
            bigip_call::secret::problem(reason, message).delivered(Delivery::NotSent)
        };
        let mut values = Vec::new();
        if !tokens.is_empty() {
            self.carries_secrets()?;
            let resolver = self
                .secrets
                .as_deref()
                .ok_or_else(|| refuse("no_resolver", "the driver has no secret resolver".into()))?;
            for token in tokens {
                let value = bigip_secrets::resolve(resolver, token)
                    .map_err(|error| refuse(error.reason(), error.to_string()))?;
                values.push(value);
            }
            self.sent_secret
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let filled = fill(&mut body, &values);
        let mut text = zeroize::Zeroizing::new(String::new());
        if filled.is_ok() {
            *text = body.to_string();
        }
        if !values.is_empty() {
            zeroize_strings(&mut body);
        }
        filled.map_err(|problem| problem.delivered(Delivery::NotSent))?;
        let mut request = request.json(&text);
        let result = self.send_accepting(call, &request, RetryClass::Once, accept);
        zeroize::Zeroize::zeroize(&mut request.body);
        let reply = result.map_err(|problem| self.redact_native_error(hide(problem, &values)))?;
        Ok((reply.status, json_reply(&reply.body)?))
    }

    /// The body as text, with the value of each secret token in its place,
    /// and the values, so a problem can hide them.
    fn filled(
        &self,
        body: &Value,
        check: SecretCheck<'_>,
    ) -> Result<(String, Vec<bigip_secrets::SecretValue>), Problem> {
        let refuse = |reason: &str, message: String| {
            bigip_call::secret::problem(reason, message).delivered(Delivery::NotSent)
        };
        let found = bigip_call::secret::tokens(body)
            .map_err(|error| refuse(error.reason(), error.to_string()))?;
        if found.is_empty() {
            return Ok((body.to_string(), vec![]));
        }
        self.carries_secrets()?;
        let resolver = self
            .secrets
            .as_deref()
            .ok_or_else(|| refuse("no_resolver", "the driver has no secret resolver".into()))?;
        let mut filled = body.clone();
        let mut values = Vec::new();
        for (pointer, token) in found {
            let value = bigip_secrets::resolve(resolver, &token)
                .map_err(|error| refuse(error.reason(), error.to_string()))?;
            let text = value.reveal_text().map_err(|_| {
                refuse(
                    "invalid_value",
                    format!("the value for {token} is not text"),
                )
            })?;
            check(&pointer, &token, text)?;
            if let Some(place) = filled.pointer_mut(&pointer) {
                *place = Value::String(text.to_owned());
            }
            values.push(value);
        }
        let text = filled.to_string();
        zeroize_strings(&mut filled);
        Ok((text, values))
    }

    /// Lists the commands of a transaction.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn commands(&self, call: &Call, transaction: u64) -> Result<Vec<Value>, Problem> {
        let reply = self.get(
            call,
            &format!("/mgmt/tm/transaction/{transaction}/commands"),
        )?;
        Ok(reply["items"].as_array().cloned().unwrap_or_default())
    }

    /// Asks the device to validate and commit a transaction. This is sent one
    /// time: after a possible delivery, read the transaction.
    ///
    /// # Errors
    /// As [`Self::send`], with the retry class `once`.
    pub fn commit(&self, call: &Call, transaction: u64) -> Result<Transaction, Problem> {
        let request = HttpRequest::new("PATCH", format!("/mgmt/tm/transaction/{transaction}"))
            .json(&json!({"state": "VALIDATING"}).to_string());
        let reply = self.send(call, &request, steps::COMMIT.class)?;
        Ok(transaction_of(transaction, &reply))
    }

    /// Reads a transaction.
    ///
    /// # Errors
    /// As [`Self::send`]. A transaction that the device no longer knows gives
    /// `not-found`, which is not proof that nothing changed.
    pub fn transaction(&self, call: &Call, transaction: u64) -> Result<Transaction, Problem> {
        let reply = self.get(call, &format!("/mgmt/tm/transaction/{transaction}"))?;
        Ok(transaction_of(transaction, &reply))
    }

    /// Runs `bash` through the utility endpoint, with the arguments as the
    /// device takes them, such as `-c "date"`, and gives the command result.
    /// The device gives no exit status, and omits an empty result.
    ///
    /// # Errors
    /// As [`Self::send`], with the retry class of the command.
    pub fn bash(&self, call: &Call, arguments: &str, class: RetryClass) -> Result<String, Problem> {
        let request = HttpRequest::new("POST", "/mgmt/tm/util/bash")
            .json(&json!({"command": "run", "utilCmdArgs": arguments}).to_string());
        let reply = self.send(call, &request, class)?;
        if reply["kind"] != "tm:util:bash:runstate" {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                "the reply is not the state of a bash run",
            )
            .delivered(Delivery::Answered));
        }
        Ok(reply["commandResult"]
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    /// Deletes a transaction that was not committed.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn discard(&self, call: &Call, transaction: u64) -> Result<(), Problem> {
        self.send(
            call,
            &HttpRequest::new("DELETE", format!("/mgmt/tm/transaction/{transaction}")),
            steps::DISCARD.class,
        )
        .map(drop)
    }
}

fn transaction_of(id: u64, reply: &Value) -> Transaction {
    Transaction {
        id,
        state: reply["state"].as_str().unwrap_or_default().into(),
        failure: reply["failureReason"].as_str().map(Into::into),
    }
}

/// The start, the end and the total of a `Content-Range` value, such as
/// `0-1023/4096`.
fn parse_range(value: &str) -> Option<(u64, u64, u64)> {
    let value = value.trim().trim_start_matches("bytes ").trim();
    let (range, total) = value.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    Some((start.parse().ok()?, end.parse().ok()?, total.parse().ok()?))
}

/// The source of a problem of this driver.
pub const SOURCE: &str = "driver:rest";

/// The size of a page of a collection. The web server has rate limits, so
/// the driver asks for large pages.
pub const PAGE: usize = 500;

/// Whether a reply has a link to other lists, such as the `blocking-settings` of
/// a WAF policy. Its kind is that of a collection, but it is no empty list.
#[must_use]
pub fn has_references(page: &Value) -> bool {
    let mut fields = page.as_object().into_iter().flatten();
    fields.any(|(name, value)| name.ends_with("Reference") && value["link"].is_string())
}

/// Takes the items of one page. The device leaves the list out of an empty
/// collection, and its kind then says that the reply is a collection.
///
/// # Errors
/// `integrity` for a reply that is not a page. It does not show that the
/// collection is empty.
pub fn page_items(page: &mut Value, path: &str) -> Result<Vec<Value>, Problem> {
    let is_collection = |page: &Value| {
        let kind = page["kind"].as_str();
        kind.is_some_and(|kind| kind.ends_with("collectionstate"))
    };
    match page.get_mut("items").map(Value::take) {
        Some(Value::Array(found)) => Ok(found),
        None if is_collection(page) && !has_references(page) => Ok(vec![]),
        _ => Err(unpaged(format!("{path}: a page has no list of items"))),
    }
}

/// Tracks completion evidence for one offset-based native collection read.
/// A stable item count does not establish a stable configuration revision.
#[derive(Debug, Default)]
pub struct CollectionProgress {
    received: usize,
    total: Option<u64>,
    expected_page: bool,
}

impl CollectionProgress {
    /// Validates a page and returns true when another offset must be read.
    /// A native link is evidence of another page. The caller constructs the
    /// next request from its original path and the number of items read so far.
    ///
    /// # Errors
    /// `integrity` for malformed or contradictory pagination evidence.
    pub fn advance(
        &mut self,
        page: &Value,
        count: usize,
        requested: usize,
        path: &str,
    ) -> Result<bool, Problem> {
        let fail = |reason| unpaged(format!("{path}: {reason}"));
        let advertised = page
            .get("totalItems")
            .map(|value| value.as_u64().ok_or_else(|| fail("invalid totalItems")))
            .transpose()?;
        if self
            .total
            .zip(advertised)
            .is_some_and(|(first, new)| first != new)
        {
            return Err(fail("totalItems changed between pages"));
        }
        let total = advertised.or(self.total);
        let linked = match page.get("nextLink") {
            None | Some(Value::Null) => false,
            Some(Value::String(link)) if !link.trim().is_empty() => true,
            Some(_) => return Err(fail("invalid nextLink")),
        };
        let received = self
            .received
            .checked_add(count)
            .ok_or_else(|| fail("item count overflow"))?;
        let remaining = match total {
            Some(total) if (received as u64) > total => {
                return Err(fail("items exceed totalItems"));
            }
            Some(total) => (received as u64) < total,
            None => count >= requested,
        };
        if linked && total == Some(received as u64) {
            return Err(fail("nextLink contradicts totalItems"));
        }
        if count == 0 && (self.expected_page || linked || remaining) {
            return Err(fail("the next page contains no items"));
        }
        self.received = received;
        self.total = total;
        self.expected_page = linked || (total.is_some() && remaining);
        Ok(linked || remaining)
    }
}

fn unpaged(message: String) -> Problem {
    Problem::new(Class::Integrity, "bigip.rest.pages", message)
        .delivered(Delivery::Answered)
        .source(SOURCE)
}

/// The bytes that a value of a query option keeps as they are: the
/// unreserved characters of RFC 3986.
const QUERY_VALUE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// Percent-encodes a value of a query option.
#[must_use]
pub fn encode(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, QUERY_VALUE).to_string()
}

/// The delay of a `Retry-After` header: a number of seconds, or an HTTP date.
/// The delay to a date is from the `Date` header of the same reply, which is
/// the clock of the device; without it, from the clock of this host.
fn retry_after(headers: &[(String, String)]) -> Option<std::time::Duration> {
    let header = |wanted: &str| {
        headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map(|(_, value)| value.trim())
    };
    let value = header("retry-after")?;
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(std::time::Duration::from_secs(seconds));
    }
    let at = httpdate::parse_http_date(value).ok()?;
    let now = match header("date").map(httpdate::parse_http_date) {
        Some(Ok(now)) => now,
        _ => bigip_call::clock::wall_time(),
    };
    Some(at.duration_since(now).unwrap_or_default())
}

fn json_reply(body: &[u8]) -> Result<Value, Problem> {
    if body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(body).map_err(|e| {
        Problem::new(
            Class::Integrity,
            "bigip.rest.reply",
            format!("the reply is not JSON: {e}"),
        )
        .delivered(Delivery::Answered)
        .source(SOURCE)
    })
}

/// A bare gateway 404 or a denial does not prove that a named object is absent.
fn object_absence(reply: &HttpReply, path: &str, name: &str) -> bool {
    if !matches!(reply.status, 400 | 404) {
        return false;
    }
    let Ok(body) = serde_json::from_slice::<Value>(&reply.body) else {
        return false;
    };
    if body["code"].as_u64() != Some(u64::from(reply.status)) {
        return false;
    }
    let Some(message) = body["message"].as_str() else {
        return false;
    };
    let mcpd = message.trim_start().starts_with("01020036:3:")
        && message.ends_with(&format!(" ({name}) was not found."));
    let route = path.split('?').next().unwrap_or_default();
    match (
        reply.status,
        body["kind"].as_str(),
        body["apiError"].as_u64(),
    ) {
        (404, None, Some(3)) | (400, Some(":resterrorresponse"), None) => mcpd,
        (404, None, Some(1)) => message.strip_prefix("Object not found - ") == Some(name),
        (404, Some(":resterrorresponse"), None) => {
            mcpd || route.strip_prefix("/mgmt/") == Some(message)
        }
        _ => false,
    }
}

/// Whether a failed read shows that the device has no such kind over REST: no
/// service has the path. A module that is not provisioned gives the same reply. For
/// a path that every device has, the service only starts, and this gives false.
#[must_use]
pub fn is_no_kind(problem: &Problem) -> bool {
    let unregistered = |text: &str| text.starts_with(UNREGISTERED) && !is_starting(text);
    problem.code == "bigip.rest.no-kind"
        || (problem.native.status == Some(404)
            && problem.native.text.as_deref().is_some_and(unregistered))
}

/// Whether the device says that the object is not there. A reply that no service
/// has the path says nothing about the object.
#[must_use]
pub fn is_absent(problem: &Problem) -> bool {
    problem.class == Class::NotFound && !is_no_kind(problem)
}

/// Whether a failed read of one object proves that it is absent. The device names
/// the object with a message ID. Without one, a 404 is proof only for a
/// `collection` that iControl REST has.
#[must_use]
pub fn proves_absence(problem: &Problem, collection: &str) -> bool {
    is_absent(problem) && (problem.native.message_id.is_some() || is_collection(collection))
}

#[cfg(not(target_family = "wasm"))]
fn is_collection(path: &str) -> bool {
    routes::RouteCatalogue::v21().endpoint(path).is_some()
}

/// A WebAssembly build does not have the route catalogue.
#[cfg(target_family = "wasm")]
fn is_collection(_: &str) -> bool {
    false
}

/// The native error of a reply to a request for this path. A 404 without a body
/// says that the REST service does not have the path. To a request with a
/// `Content-Type`, 21.1.0.4 says the same in a text, so the problem has that text.
fn reply_error(path: &str, reply: &HttpReply, step: RetryClass) -> Problem {
    if reply.status != 404 || !reply.body.trim_ascii().is_empty() {
        return native_error(reply.status, &reply.body, step);
    }
    let path = path.split('?').next().unwrap_or_default();
    let path = path.strip_prefix("/mgmt").unwrap_or(path);
    native_error(404, format!("{UNREGISTERED}: {path}").as_bytes(), step)
}

/// The native error of a reply with a failure status. A known role refusal
/// with HTTP 401 carries the appliance's explicit permission error envelope.
#[must_use]
pub fn native_error(status: u16, body: &[u8], step: RetryClass) -> Problem {
    let envelope = serde_json::from_slice::<Value>(body).ok();
    let text = envelope
        .as_ref()
        .and_then(|v| v["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
    let class = match status {
        401 if envelope
            .as_ref()
            .is_some_and(|v| v["code"] == 401 && v["apiError"] == 1)
            && text.contains("doesn't have access to") =>
        {
            Class::Denied
        }
        401 => Class::Unauthenticated,
        403 => Class::Denied,
        404 => Class::NotFound,
        409 => Class::Conflict,
        429 => Class::Exhausted,
        500..=599 => Class::Unavailable,
        _ => Class::Refused,
    };
    // While the REST service starts, a path gives this reply for each object.
    let starting = match status {
        // Without the path, this can be a service that starts or a missing module.
        404 if body.trim_ascii().is_empty() => true,
        400 | 404 => is_starting(&text),
        _ => false,
    };
    // On 21.1.0.4 the REST service answers a write that takes longer than about
    // 60 seconds with a 400 or a 500 that gives no reason, and the write goes on.
    // A read that waits for that write can get the same answer.
    let unexplained = matches!(status, 400 | 500) && !gives_reason(status, envelope.as_ref(), body);
    let class = if starting || unexplained {
        Class::Unavailable
    } else {
        class
    };
    let absent = status == 400 && is_absent_kind(&text);
    // A gateway error comes from the web front of the device, not from the
    // configuration: the request may have reached the service behind it.
    // On 21.1.0.4 a commit with a 502 reply took effect.
    let delivery = if unexplained && step != RetryClass::Read || matches!(status, 502..=504) {
        Delivery::MaybeDelivered
    } else {
        Delivery::Answered
    };
    let problem = if absent {
        Problem::new(
            Class::Unsupported,
            "bigip.rest.no-kind",
            "the device does not have this kind of object, because of its version or its modules",
        )
    } else {
        let message = if unexplained {
            format!("the device replied {status} without a reason; it can still work on a change")
        } else {
            format!("the device replied {status}")
        };
        Problem::new(class, &format!("bigip.rest.{status}"), message)
    };
    problem
        .step(step)
        .delivered(delivery)
        .source(SOURCE)
        .native(Native {
            status: Some(status),
            message_id: Native::message_id_in(&text),
            text: Some(text),
            ..Native::default()
        })
}

/// Whether a 400 or a 500 says why the device refused the request. The reply to
/// a slow write is a message with only the sender and the method, or, with a
/// 500, a page of the web server.
fn gives_reason(status: u16, envelope: Option<&Value>, body: &[u8]) -> bool {
    match envelope {
        Some(envelope) => envelope["message"].as_str().is_some_and(|message| {
            let message = message.trim();
            !message.is_empty() && !message.starts_with("remoteSender:")
        }),
        None => status == 400 && !body.trim_ascii().is_empty(),
    }
}

/// The start of the text about a path that the REST service does not have.
const UNREGISTERED: &str = "Public URI path not registered";

/// The paths that each device has. 21.1.0.4 has each known collection below them
/// with any set of modules that was seen, all with LTM.
const ALWAYS: [&str; 7] = [
    "/tm/sys",
    "/tm/transaction",
    "/tm/ltm",
    "/tm/net",
    "/tm/auth",
    "/tm/cm",
    "/tm/util",
];

/// Whether the text of a 400 or a 404 says that the REST service does not have
/// the path yet. Up to 14 s after a restart, 21.1.0.4 gives two texts. It gives
/// the second one also for a module that is not provisioned, so there the path
/// decides.
fn is_starting(text: &str) -> bool {
    let path = text.strip_prefix(UNREGISTERED);
    if let Some(path) = path.and_then(|rest| rest.strip_prefix(": ")) {
        let path = path.strip_prefix("/mgmt").unwrap_or(path);
        return ALWAYS.iter().any(|always| {
            path.strip_prefix(always)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']))
        });
    }
    text.starts_with("URI path ") && text.contains(" not registered")
}

/// Whether the text of a 400 says that no version or no module of this device
/// gives the kind. 21.1.0.4 gives both texts, to each role.
fn is_absent_kind(text: &str) -> bool {
    text.starts_with("Found unexpected URI tmapi_mapper/")
        || (text.starts_with("One of the following features must be licensed/provisioned")
            && text.contains(" for the URI "))
}

/// Decodes the software version and build from the system statistics reply.
#[must_use]
pub fn software_version(value: &Value) -> Option<(String, String)> {
    let entries = value.get("entries")?.as_object()?;
    let mut entries = entries.values();
    let data = entries.next()?.pointer("/nestedStats/entries")?;
    if entries.next().is_some() {
        return None;
    }
    let text = |name: &str| {
        let text = data[name]["description"].as_str()?;
        (!text.is_empty()).then(|| text.to_owned())
    };
    Some((text("Version")?, text("Build")?))
}

/// Decodes the unique local member from the device collection reply.
#[must_use]
pub fn local_member(value: &Value) -> Option<String> {
    let mut local = value
        .get("items")?
        .as_array()?
        .iter()
        .filter(|member| member["selfDevice"] == true || member["selfDevice"] == "true");
    let device = local.next()?;
    if local.next().is_some() {
        return None;
    }
    ["machineId", "baseMac"].into_iter().find_map(|field| {
        device
            .get(field)?
            .as_str()
            .filter(|id| !id.is_empty())
            .map(|id| format!("{field}:{id}"))
    })
}

/// The REST form of a full path: `/Common/web` is `~Common~web`.
#[must_use]
pub fn rest_name(path: &str) -> String {
    path.replace('/', "~")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use bigip_transport::{HttpReply, lost_reply, not_sent};

    use super::*;

    struct Faults(Mutex<Vec<Result<HttpReply, Problem>>>, Mutex<u32>);

    impl HttpExchange for Faults {
        fn exchange(&self, _: &Call, _: &HttpRequest) -> Result<HttpReply, Problem> {
            *self.1.lock().unwrap() += 1;
            self.0.lock().unwrap().remove(0)
        }
    }

    fn ok() -> HttpReply {
        HttpReply {
            status: 200,
            headers: vec![],
            body: br#"{"state":"COMPLETED"}"#.to_vec(),
        }
    }

    /// Gives the replies in order, and records each path.
    struct Script(Mutex<Vec<Result<HttpReply, Problem>>>, Mutex<Vec<String>>);

    impl HttpExchange for Script {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            self.1.lock().unwrap().push(request.path.clone());
            self.0.lock().unwrap().remove(0)
        }
    }

    fn script(replies: &[Value]) -> RestDriver<Script> {
        RestDriver::new(Script(
            Mutex::new(
                replies
                    .iter()
                    .map(|body| {
                        Ok(HttpReply {
                            status: 200,
                            headers: vec![],
                            body: serde_json::to_vec(body).unwrap(),
                        })
                    })
                    .collect(),
            ),
            Mutex::default(),
        ))
    }

    #[test]
    fn a_reply_without_a_list_is_empty_only_for_a_collection() {
        let items = |page: Value| page_items(&mut page.clone(), "/a").map_err(|p| p.code);
        let kind = "tm:asm:policies:urls:urlcollectionstate";
        assert_eq!(items(serde_json::json!({"kind": kind})), Ok(vec![]));
        assert_eq!(items(serde_json::json!({"items": [1]})), Ok(vec![1.into()]));
        assert!(items(serde_json::json!({})).is_err());
        let link = serde_json::json!({"link": "https://localhost/x", "isSubCollection": true});
        let settings = serde_json::json!({"kind": kind, "violationReference": link});
        assert!(items(settings).is_err());
        assert!(items(serde_json::json!({"kind": kind, "items": {}})).is_err());
    }

    #[test]
    fn a_collection_is_read_page_by_page() {
        let first: Vec<Value> = (0..PAGE).map(|n| json!({"id": n})).collect();
        let driver = script(&[json!({"items": first}), json!({"items": [{"id": "last"}]})]);
        let items = driver
            .collection(&Call::new(), "/mgmt/tm/asm/policies/a/urls")
            .unwrap();
        assert_eq!(items.len(), PAGE + 1);
        let paths = driver.exchange().1.lock().unwrap().clone();
        assert!(paths[1].ends_with(&format!("%24skip={PAGE}")));
    }

    #[test]
    fn a_page_that_comes_again_stops_the_collection() {
        let page: Vec<Value> = (0..PAGE).map(|n| json!({"id": n})).collect();
        let driver = script(&[json!({"items": page}), json!({"items": page})]);
        let problem = driver.collection(&Call::new(), "/x").unwrap_err();
        assert_eq!(problem.code, "bigip.rest.pages");
    }

    #[test]
    fn a_short_page_with_a_link_continues_on_the_original_path() {
        let driver = script(&[
            json!({"items": [1], "nextLink": "https://other.invalid/different?%24skip=900"}),
            json!({"items": [2], "totalItems": 2}),
        ]);
        let path = "/mgmt/tm/ltm/pool?expandSubcollections=true";
        assert_eq!(
            driver.collection(&Call::new(), path).unwrap(),
            vec![json!(1), json!(2)]
        );
        assert_eq!(
            *driver.exchange().1.lock().unwrap(),
            [
                format!("{path}&%24top={PAGE}&%24skip=0"),
                format!("{path}&%24top={PAGE}&%24skip=1"),
            ]
        );
    }

    #[test]
    fn incompatible_pagination_evidence_refuses_the_collection() {
        for replies in [
            vec![
                json!({"items": [1], "totalItems": 2}),
                json!({"items": [2], "totalItems": 3}),
            ],
            vec![json!({"items": [1], "totalItems": 0})],
            vec![json!({"items": [1], "totalItems": "1"})],
            vec![json!({"items": [1], "nextLink": 2})],
            vec![json!({"items": [1], "totalItems": 1, "nextLink": "/more"})],
            vec![
                json!({"items": [1], "nextLink": "/more"}),
                json!({"items": []}),
            ],
        ] {
            let problem = script(&replies).collection(&Call::new(), "/x").unwrap_err();
            assert_eq!(problem.code, "bigip.rest.pages", "{replies:?}");
            assert_eq!(problem.class, Class::Integrity);
        }
    }

    #[test]
    fn a_batch_gives_a_body_for_each_path_and_the_first_native_error() {
        let driver = script(&[json!({"a": 1}), json!({"b": 2})]);
        let bodies = driver
            .get_all(&Call::new(), &["/a".into(), "/b".into()])
            .unwrap();
        assert_eq!(bodies, vec![json!({"a": 1}), json!({"b": 2})]);
        let driver = RestDriver::new(Faults(
            Mutex::new(vec![Ok(HttpReply {
                status: 404,
                headers: vec![],
                body: br#"{"message":"Could not find the policy"}"#.to_vec(),
            })]),
            Mutex::new(0),
        ));
        let problem = driver.get_all(&Call::new(), &["/z".into()]).unwrap_err();
        assert_eq!(problem.class, Class::NotFound);
        assert_eq!(problem.native.status, Some(404));
    }

    #[test]
    fn a_service_that_starts_does_not_prove_that_an_object_is_absent() {
        let text = "URI path /tm/ltm/data-group/internal/~P~f not registered.";
        let body = json!({"code": 404, "message": text}).to_string();
        let problem = native_error(404, body.as_bytes(), steps::READ.class);
        assert_eq!(problem.class, Class::Unavailable);
        assert!(!proves_absence(
            &problem,
            "/mgmt/tm/ltm/data-group/internal"
        ));
        for (path, starts) in [
            ("/tm/sys/version", true),
            ("/tm/sys?$top=1", true),
            ("/tm/transaction/17", true),
            ("/tm/ltm/data-group/internal", true),
            ("/tm/util/bash", true),
            ("/tm/apm/policy/access-policy", false),
            ("/tm/ltm/pool/~P~x", true),
            ("/tm/ltm-other", false),
            ("/tm/gtm/pool/a/~P~x", false),
            ("/tm/system", false),
            ("/shared/appsvcs/info", false),
        ] {
            let text = format!("Public URI path not registered: {path}");
            let body = json!({"code": 404, "message": text}).to_string();
            let problem = native_error(404, body.as_bytes(), steps::READ.class);
            assert_eq!(problem.class == Class::Unavailable, starts, "{path}");
            assert_eq!(is_no_kind(&problem), !starts, "{path}");
            assert!(!is_absent(&problem), "{path}");

            // Without the text, the path of the request decides.
            let reply = HttpReply {
                status: 404,
                headers: vec![],
                body: vec![],
            };
            let problem = reply_error(&format!("/mgmt{path}"), &reply, steps::READ.class);
            assert_eq!(problem.class == Class::Unavailable, starts, "{path}");
            assert_eq!(is_no_kind(&problem), !starts, "{path}");
            assert!(!is_absent(&problem), "{path}");
        }
        for (body, class) in [
            ("", Class::Unavailable),
            ("\r\n", Class::Unavailable),
            ("{}", Class::NotFound),
        ] {
            let problem = native_error(404, body.as_bytes(), steps::READ.class);
            assert_eq!(problem.class, class, "{body:?}");
            assert!(!is_no_kind(&problem));
            assert_eq!(proves_absence(&problem, "/mgmt/tm/ltm/pool"), body == "{}");
        }
        let gone = json!({"code": 404, "message": "Task not found"}).to_string();
        let problem = native_error(404, gone.as_bytes(), steps::READ.class);
        assert_eq!(problem.class, Class::NotFound);
    }

    #[test]
    fn a_task_is_followed_until_the_test_of_the_caller_holds() {
        let driver = script(&[json!({"status": "RUNNING"}), json!({"status": "FINISHED"})]);
        let task = driver
            .follow(&Call::new(), "/t/1", Duration::from_secs(5), |t| {
                t["status"] == "FINISHED"
            })
            .unwrap();
        assert_eq!(task["status"], "FINISHED");
    }

    #[test]
    fn retry_after_is_seconds_or_an_http_date() {
        let headers = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect()
        };
        assert_eq!(
            retry_after(&headers(&[("Retry-After", " 7 ")])),
            Some(Duration::from_secs(7))
        );
        // The library reads the date form, which the driver ignored before.
        let dated = headers(&[
            ("Date", "Sat, 19 Dec 2026 10:00:00 GMT"),
            ("retry-after", "Sat, 19 Dec 2026 10:00:30 GMT"),
        ]);
        assert_eq!(retry_after(&dated), Some(Duration::from_secs(30)));
        let past = headers(&[
            ("Date", "Sat, 19 Dec 2026 10:00:00 GMT"),
            ("Retry-After", "Sat, 19 Dec 2026 09:00:00 GMT"),
        ]);
        assert_eq!(retry_after(&past), Some(Duration::ZERO));
        assert_eq!(retry_after(&headers(&[("Retry-After", "soon")])), None);
        assert_eq!(retry_after(&[]), None);
    }

    #[test]
    fn a_query_value_is_percent_encoded() {
        assert_eq!(
            encode("fullPath eq '/P/wp'"),
            "fullPath%20eq%20%27%2FP%2Fwp%27"
        );
    }

    #[test]
    fn a_read_goes_again_after_a_lost_reply() {
        let driver = RestDriver::new(Faults(
            Mutex::new(vec![Err(lost_reply("reset")), Ok(ok())]),
            Mutex::new(0),
        ));
        assert!(driver.get(&Call::new(), "/mgmt/tm/ltm/pool").is_ok());
        assert_eq!(*driver.exchange().1.lock().unwrap(), 2);
    }

    #[test]
    fn a_commit_is_never_sent_again_after_a_possible_delivery() {
        let driver = RestDriver::new(Faults(
            Mutex::new(vec![Err(lost_reply("reset")), Ok(ok())]),
            Mutex::new(0),
        ));
        let problem = driver.commit(&Call::new(), 7).unwrap_err();
        assert_eq!(problem.delivery, Delivery::MaybeDelivered);
        assert_eq!(*driver.exchange().1.lock().unwrap(), 1);
    }

    #[test]
    fn a_commit_goes_again_when_it_was_not_sent_only_when_the_policy_permits() {
        let faults = || {
            RestDriver::new(Faults(
                Mutex::new(vec![Err(not_sent("refused")), Ok(ok())]),
                Mutex::new(0),
            ))
        };
        // The default policy leaves out `once`.
        let problem = faults().commit(&Call::new(), 7).unwrap_err();
        assert_eq!(problem.delivery, Delivery::NotSent);
        assert_eq!(problem.native.attempts.len(), 1);
        let call = Call::new().retry(
            bigip_call::RetryPolicy::default()
                .delays(Duration::ZERO, 1.0, Duration::ZERO)
                .classes(&[RetryClass::Once]),
        );
        assert_eq!(faults().commit(&call, 7).unwrap().state, "COMPLETED");
    }

    #[test]
    fn a_limit_of_requests_waits_for_the_delay_of_the_device() {
        let limited = HttpReply {
            status: 429,
            headers: vec![("Retry-After".into(), "0".into())],
            body: br#"{"message":"too many"}"#.to_vec(),
        };
        let driver = RestDriver::new(Faults(
            Mutex::new(vec![Ok(limited.clone()), Ok(ok())]),
            Mutex::new(0),
        ));
        assert_eq!(
            driver.transaction(&Call::new(), 7).unwrap().state,
            "COMPLETED"
        );
        let replies = vec![Ok(ok()), Ok(limited.clone()), Ok(ok()), Ok(ok())];
        let driver = RestDriver::new(Faults(Mutex::new(replies), Mutex::new(0)));
        let paths = ["/mgmt/tm/a".to_owned(), "/mgmt/tm/b".to_owned()];
        assert_eq!(driver.get_all(&Call::new(), &paths).unwrap().len(), 2);
        assert_eq!(*driver.exchange().1.lock().unwrap(), 4);
        // No write goes again: the limit is its error.
        let driver = RestDriver::new(Faults(Mutex::new(vec![Ok(limited)]), Mutex::new(0)));
        let problem = driver.commit(&Call::new(), 7).unwrap_err();
        assert_eq!(problem.class, Class::Exhausted);
        assert_eq!(problem.native.source.as_deref(), Some(SOURCE));
    }

    #[test]
    fn failures_in_sequence_pause_the_session() {
        let lost = (0..12).map(|_| Err(lost_reply("reset"))).collect();
        let driver = RestDriver::new(Faults(Mutex::new(lost), Mutex::new(0)));
        let call = Call::new().retry(bigip_call::RetryPolicy::default().delays(
            Duration::ZERO,
            1.0,
            Duration::ZERO,
        ));
        // The second call starts the pause, and still gives its own failure.
        for tries in [3, 2] {
            let problem = driver.transaction(&call, 7).unwrap_err();
            assert_eq!(problem.message, "reset");
            assert_eq!(problem.delivery, Delivery::MaybeDelivered);
            assert_eq!(problem.native.attempts.len(), tries);
        }
        let paused = driver.transaction(&call, 7).unwrap_err();
        assert_eq!(paused.code, "bigip.session.unavailable");
        assert_eq!(paused.delivery, Delivery::NotSent);
        // Five tries went out; then the breaker sent nothing.
        assert_eq!(*driver.exchange().1.lock().unwrap(), 5);
    }

    #[test]
    fn a_gateway_error_is_possibly_delivered() {
        let problem = native_error(502, b"<html>Bad Gateway</html>", RetryClass::Once);
        assert_eq!(problem.delivery, Delivery::MaybeDelivered);
        assert!(!RetryClass::Once.driver_may_resend(problem.delivery));
        let refused = native_error(400, br#"{"message":"01070734:3: bad"}"#, RetryClass::Once);
        assert_eq!(refused.delivery, Delivery::Answered);
    }

    #[test]
    fn a_reply_without_a_reason_is_possibly_delivered() {
        let slow = br#"{"code":400,"message":"remoteSender:192.0.2.1, method:PATCH ","referer":"192.0.2.1","restOperationId":7342793,"kind":":resterrorresponse"}"#;
        let page = b"<html><head><title>Error 500 AsyncContext timeout</title></head></html>";
        for (status, body) in [
            (400, &slow[..]),
            (400, br#"{"code":400}"#),
            (400, b""),
            (500, page),
            (500, slow),
            (500, b""),
        ] {
            let problem = native_error(status, body, RetryClass::Once);
            assert_eq!(problem.delivery, Delivery::MaybeDelivered);
            assert_eq!(problem.class, Class::Unavailable);
            let read = native_error(status, body, RetryClass::Read);
            assert_eq!(read.delivery, Delivery::Answered);
            assert_eq!(read.class, Class::Unavailable);
            assert!(read.message.contains("without a reason"));
        }
        let waf = br#"{"code":500,"message":"Could not update the Policy Attributes","kind":":resterrorresponse"}"#;
        for (status, body) in [(400, &b"Bad Request"[..]), (500, waf)] {
            let refused = native_error(status, body, RetryClass::Once);
            assert_eq!(refused.delivery, Delivery::Answered);
        }
    }

    #[test]
    fn a_role_refusal_with_http_401_is_not_a_credential_failure() {
        let refusal = br#"{"code":401,"apiError":1,"message":"user doesn't have access to show sys app-service"}"#;
        let problem = native_error(401, refusal, RetryClass::Read);
        assert_eq!(problem.class, Class::Denied);
        assert_eq!(problem.native.status, Some(401));

        let login = br#"{"code":401,"message":"Authentication failed"}"#;
        assert_eq!(
            native_error(401, login, RetryClass::Read).class,
            Class::Unauthenticated
        );
    }

    #[test]
    fn a_kind_that_the_device_does_not_have_is_unsupported() {
        for (status, text, expected) in [
            (
                400,
                "Found unexpected URI tmapi_mapper/ltm/profile/mssql.",
                "bigip.rest.no-kind",
            ),
            (
                400,
                "One of the following features must be licensed/provisioned for the URI ltm/profile/ilx : ilx",
                "bigip.rest.no-kind",
            ),
            (400, "enter ramcache identifier", "bigip.rest.400"),
            (
                404,
                "Found unexpected URI tmapi_mapper/ltm/profile/mssql.",
                "bigip.rest.404",
            ),
        ] {
            let body = serde_json::json!({"code": status, "message": text}).to_string();
            let problem = native_error(status, body.as_bytes(), RetryClass::Read);
            assert_eq!(problem.code, expected, "{text}");
            assert_eq!(
                problem.class == Class::Unsupported,
                expected == "bigip.rest.no-kind"
            );
            assert_eq!(problem.native.text.as_deref(), Some(text));
        }
    }

    #[test]
    fn a_native_error_keeps_its_status_and_message_id() {
        let body = br#"{"code":409,"message":"transaction failed:01020066:3: The requested value list exists"}"#;
        let problem = native_error(409, body, RetryClass::Once);
        assert_eq!(problem.class, Class::Conflict);
        assert_eq!(problem.native.message_id.as_deref(), Some("01020066"));
    }
}

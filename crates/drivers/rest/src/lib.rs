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

use bigip_call::{Call, Class, Delivery, Native, Problem, RetryClass};
use bigip_secrets::SecretResolver;
use bigip_transport::{HttpExchange, HttpReply, HttpRequest};
use serde_json::{Value, json};

#[cfg(not(target_family = "wasm"))]
pub mod broker;
mod session;

pub use session::{Credentials, Session};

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
    /// Its state, such as `STARTED`, `COMPLETED` or `FAILED`.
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
        let reply = self.send_raw(call, request, class).map_err(|mut problem| {
            if self.sent_secret.load(std::sync::atomic::Ordering::SeqCst) {
                problem.native.text = None;
            }
            problem
        })?;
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
        let mut tries = bigip_call::Retrying::new(call, class);
        loop {
            call.check()?;
            self.breaker.check().map_err(|p| p.source(SOURCE))?;
            let problem = match self.exchange.exchange(call, request) {
                Ok(reply) if (200..300).contains(&reply.status) => {
                    self.breaker.record(false);
                    return Ok(reply);
                }
                Ok(reply) => {
                    let mut problem = native_error(reply.status, &reply.body, class);
                    (self.classify)(&mut problem);
                    self.breaker.record(problem.class == Class::Unavailable);
                    // A limit of requests: the device did not act on it, and
                    // it can say when to come again.
                    if reply.status == 429 {
                        if tries.again_not_acted(&problem, retry_after(&reply.headers)) {
                            continue;
                        }
                    } else if problem.class == Class::Unavailable && tries.again(&problem, None) {
                        // A gateway error or a restart of the REST service:
                        // only a read goes again.
                        continue;
                    }
                    problem
                }
                Err(problem) => {
                    self.breaker.record(problem.class == Class::Unavailable);
                    if tries.again(&problem, None) {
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
        let request = HttpRequest::new(method, path).header(COORDINATION, transaction.to_string());
        // A DELETE has no body.
        if body.is_null() {
            let reply = self.send(call, &request, steps::STEP.class)?;
            return Ok(Queued { reply });
        }
        let (mut text, values) = self.filled(body)?;
        if !values.is_empty() {
            self.sent_secret
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let result = self.send(call, &request.json(&text), steps::STEP.class);
        zeroize::Zeroize::zeroize(&mut text);
        let reply = result.map_err(|problem| hide(problem, &values))?;
        Ok(Queued { reply })
    }

    /// The body as text, with the value of each secret token in its place,
    /// and the values, so a problem can hide them.
    fn filled(&self, body: &Value) -> Result<(String, Vec<bigip_secrets::SecretValue>), Problem> {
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

/// The delay of a `Retry-After` header in seconds.
fn retry_after(headers: &[(String, String)]) -> Option<std::time::Duration> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
        .and_then(|(_, value)| value.trim().parse::<u64>().ok())
        .map(std::time::Duration::from_secs)
}

/// The native error of a reply with a failure status. The class comes from the
/// status, never from the text.
#[must_use]
pub fn native_error(status: u16, body: &[u8], step: RetryClass) -> Problem {
    let text = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
    let class = match status {
        401 => Class::Unauthenticated,
        403 => Class::Denied,
        404 => Class::NotFound,
        409 => Class::Conflict,
        429 => Class::Exhausted,
        500..=599 => Class::Unavailable,
        _ => Class::Refused,
    };
    // A gateway error comes from the web front of the device, not from the
    // configuration: the request may have reached the service behind it.
    // On 21.1.0.4 a commit with a 502 reply took effect.
    let delivery = if matches!(status, 502..=504) {
        Delivery::MaybeDelivered
    } else {
        Delivery::Answered
    };
    Problem::new(
        class,
        &format!("bigip.rest.{status}"),
        format!("the device replied {status}"),
    )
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
        // A commit is not in the default policy: the limit is its error.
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
        for _ in 0..2 {
            let _ = driver.transaction(&call, 7);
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
    fn a_native_error_keeps_its_status_and_message_id() {
        let body = br#"{"code":409,"message":"transaction failed:01020066:3: The requested value list exists"}"#;
        let problem = native_error(409, body, RetryClass::Once);
        assert_eq!(problem.class, Class::Conflict);
        assert_eq!(problem.native.message_id.as_deref(), Some("01020066"));
    }
}

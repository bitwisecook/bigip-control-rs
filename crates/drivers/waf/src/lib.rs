// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The WAF driver: the native requests of the WAF service, over any
//! [`WafExchange`]. The same routes go over iControl REST through HTTPS and
//! over a device shell. The driver has no semantic logic: it pages
//! collections, finds a policy by its full path, sends writes one time, and
//! follows tasks. It sends a read again after a failure, and any request
//! again that was not sent.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use bigip_call::{Call, Class, Delivery, Native, Problem, RetryClass};
use bigip_transport::{WafExchange, WafReply, WafRequest};
use serde_json::Value;

/// The route of the WAF policies.
pub const POLICIES: &str = "/mgmt/tm/asm/policies";

/// The size of a page of a collection. The web server has rate limits, so
/// the driver asks for large pages.
const PAGE: usize = 500;

/// The native steps of this layer, with their retry classes from the
/// error part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A read of the WAF service.
    pub const READ: Step = Step::new("waf:read", RetryClass::Read);

    /// Every step.
    pub const ALL: &[Step] = &[READ];
}

/// The WAF driver over one exchange.
#[derive(Debug)]
pub struct WafDriver<X> {
    exchange: X,
    breaker: bigip_call::Breaker,
    classify: bigip_call::Classifier,
}

impl<X: WafExchange> WafDriver<X> {
    /// A driver over the exchange.
    pub fn new(exchange: X) -> Self {
        Self {
            exchange,
            breaker: bigip_call::Breaker::default(),
            classify: bigip_call::unclassified,
        }
    }

    /// The driver with a classifier of native message IDs.
    #[must_use]
    pub fn with_classifier(mut self, classify: bigip_call::Classifier) -> Self {
        self.classify = classify;
        self
    }

    /// The exchange.
    pub fn exchange(&self) -> &X {
        &self.exchange
    }

    /// Sends one request with the retry class of its operation, and gives the
    /// JSON body of a reply with a success status.
    ///
    /// # Errors
    /// The problem of the exchange with its delivery, or the native error of
    /// the service with its status.
    pub fn send(
        &self,
        call: &Call,
        request: &WafRequest,
        class: RetryClass,
    ) -> Result<Value, Problem> {
        let mut tries = bigip_call::Retrying::new(call, class);
        loop {
            call.check()?;
            self.breaker.check().map_err(|p| p.source(SOURCE))?;
            let problem = match self
                .exchange
                .exchange(call, request)
                .and_then(|r| body(&r, class))
            {
                Ok(value) => {
                    self.breaker.record(false);
                    return Ok(value);
                }
                Err(mut problem) => {
                    if problem.native.status.is_some() {
                        (self.classify)(&mut problem);
                    }
                    problem
                }
            };
            self.breaker.record(problem.class == Class::Unavailable);
            // A limit of requests: the service did not act on it.
            let again = if problem.native.status == Some(429) {
                tries.again_not_acted(&problem, None)
            } else {
                tries.again(&problem, None)
            };
            if !again {
                return Err(tries.fail(problem).source(SOURCE));
            }
        }
    }

    /// Reads one route.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn get(&self, call: &Call, path: &str) -> Result<Value, Problem> {
        self.send(call, &WafRequest::new("GET", path), steps::READ.class)
    }

    /// Reads routes in one exchange where the carrier can, such as one shell
    /// command. A failed batch goes again as a whole, because it only reads.
    ///
    /// # Errors
    /// The problem of the first route that failed.
    pub fn get_all(&self, call: &Call, paths: &[String]) -> Result<Vec<Value>, Problem> {
        let requests: Vec<WafRequest> = paths.iter().map(|p| WafRequest::new("GET", p)).collect();
        let mut tries = bigip_call::Retrying::new(call, steps::READ.class);
        loop {
            call.check()?;
            self.breaker.check().map_err(|p| p.source(SOURCE))?;
            match self.exchange.batch(call, &requests) {
                Ok(replies) => {
                    self.breaker.record(false);
                    return replies
                        .iter()
                        .map(|reply| body(reply, steps::READ.class))
                        .collect();
                }
                Err(problem) => {
                    self.breaker.record(problem.class == Class::Unavailable);
                    if !tries.again(&problem, None) {
                        return Err(tries.fail(problem).source(SOURCE));
                    }
                }
            }
        }
    }

    /// Every item of a collection, page by page.
    ///
    /// # Errors
    /// As [`Self::send`], and `invalid` for pages that do not add up.
    pub fn collection(&self, call: &Call, path: &str) -> Result<Vec<Value>, Problem> {
        let join = if path.contains('?') { '&' } else { '?' };
        let mut items: Vec<Value> = vec![];
        loop {
            let page = self.get(
                call,
                &format!("{path}{join}%24top={PAGE}&%24skip={}", items.len()),
            )?;
            let count = add_page(&mut items, page, path)?;
            if count < PAGE {
                return Ok(items);
            }
        }
    }

    /// The identifier that the service gave the policy with the full path,
    /// or `None` when there is no such policy.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn policy_id(&self, call: &Call, full_path: &str) -> Result<Option<String>, Problem> {
        let filter = format!("fullPath eq '{full_path}'");
        let reply = self.get(
            call,
            &format!(
                "{POLICIES}?%24filter={}&%24select=id,fullPath",
                encode(&filter)
            ),
        )?;
        Ok(reply["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| item["fullPath"] == full_path)
            .and_then(|item| item["id"].as_str())
            .map(str::to_owned))
    }

    /// Follows a task until it has a final status, or until `follow` ends.
    /// Gives the last state that the service showed.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn follow(&self, call: &Call, path: &str, follow: Duration) -> Result<Value, Problem> {
        let start = Instant::now();
        loop {
            let task = self.get(call, path)?;
            if is_final(&task) || start.elapsed() >= follow {
                return Ok(task);
            }
            call.check()?;
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// True for a task that has a final status.
#[must_use]
pub fn is_final(task: &Value) -> bool {
    matches!(task["status"].as_str(), Some("COMPLETED" | "FAILURE"))
}

/// Adds the items of one page, and gives their number.
fn add_page(items: &mut Vec<Value>, mut page: Value, path: &str) -> Result<usize, Problem> {
    let found = match page.get_mut("items").map(Value::take) {
        Some(Value::Array(found)) => found,
        None => vec![],
        Some(_) => return Err(unreadable(format!("{path}: a page has no list of items"))),
    };
    // Without this test, a service that ignores `$skip` never stops.
    if found.first().is_some_and(|first| items.contains(first)) {
        return Err(unreadable(format!("{path}: the same page came again")));
    }
    let count = found.len();
    items.extend(found);
    Ok(count)
}

fn unreadable(message: String) -> Problem {
    Problem::new(Class::Invalid, "bigip.waf.reply", message).delivered(Delivery::Answered)
}

/// The JSON body of a reply with a success status, or its native error.
fn body(reply: &WafReply, class: RetryClass) -> Result<Value, Problem> {
    if !(200..300).contains(&reply.status) {
        return Err(native_error(reply.status, &reply.body, class));
    }
    if reply.body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&reply.body)
        .map_err(|e| unreadable(format!("the reply is not JSON: {e}")))
}

/// The source of a problem of this driver.
pub const SOURCE: &str = "driver:waf";

/// The native error of a reply with a failure status. The class comes from
/// the status, never from the text.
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
    // A gateway error comes from the web front, not from the service: the
    // request may have reached the service behind it.
    let delivery = if matches!(status, 502..=504) {
        Delivery::MaybeDelivered
    } else {
        Delivery::Answered
    };
    Problem::new(
        class,
        &format!("bigip.waf.{status}"),
        format!("the WAF service replied {status}"),
    )
    .step(step)
    .delivered(delivery)
    .native(Native {
        status: Some(status),
        message_id: Native::message_id_in(&text),
        text: Some(text),
        ..Native::default()
    })
}

/// Percent-encodes a value of a query option.
#[must_use]
pub fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests;

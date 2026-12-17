// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The interface of each transport. This package holds interfaces only.
//!
//! A driver takes any value that implements its interface. A transport
//! carries one prepared exchange, reports its [`Delivery`], and never sends it
//! again.

use bigip_call::{Call, Class, Delivery, Problem};

/// One HTTP request that a driver prepared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    /// The method, such as `GET`.
    pub method: String,
    /// The path and query, relative to the management origin.
    pub path: String,
    /// The headers, as pairs, so a repeated header stays.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl HttpRequest {
    /// A request without a body.
    #[must_use]
    pub fn new(method: &str, path: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            path: path.into(),
            headers: vec![],
            body: vec![],
        }
    }

    /// Adds a header.
    #[must_use]
    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Sets a JSON body.
    #[must_use]
    pub fn json(mut self, body: &str) -> Self {
        self.headers
            .push(("Content-Type".into(), "application/json".into()));
        self.body = body.as_bytes().to_vec();
        self
    }

    /// The first value of a header, case ignored.
    #[must_use]
    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// The reply to one HTTP request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpReply {
    /// The status.
    pub status: u16,
    /// The headers, as pairs.
    pub headers: Vec<(String, String)>,
    /// The body, within the limit of the transport.
    pub body: Vec<u8>,
}

/// Sends one prepared HTTP request, and gives the status, the headers and a
/// bounded body. It never sends a request again.
pub trait HttpExchange: Send + Sync {
    /// Sends the request one time.
    ///
    /// # Errors
    /// A problem with the delivery of the exchange: `NotSent` when the device
    /// did not get it, `MaybeDelivered` when no reply came after the send.
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem>;

    /// True only if the transport verifies the device, so no host between can
    /// read a request. A secret goes only through such a transport.
    fn protects_secrets(&self) -> bool {
        false
    }
}

impl<T: HttpExchange + ?Sized> HttpExchange for std::sync::Arc<T> {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        (**self).exchange(call, request)
    }

    fn protects_secrets(&self) -> bool {
        (**self).protects_secrets()
    }
}

/// One tmsh request that the tmsh driver prepared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TmshRequest {
    /// Commands for the exec form, which gives an exit status.
    pub command: Option<String>,
    /// Lines for the input form, which a transaction needs. Its exit status is
    /// always 0, so the driver reads the error output.
    pub input: Option<String>,
}

/// The complete output of one tmsh request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TmshReply {
    /// The output.
    pub stdout: String,
    /// The error output.
    pub stderr: String,
    /// The exit status, where the carrier gives one.
    pub exit: Option<i32>,
}

/// Runs one tmsh request. SSH with a tmsh login shell and any shell carrier
/// implement it, and must give the same replies.
pub trait TmshCarrier: Send + Sync {
    /// Runs the request one time.
    ///
    /// # Errors
    /// A problem with the delivery of the request.
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem>;
}

impl<T: TmshCarrier + ?Sized> TmshCarrier for std::sync::Arc<T> {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        (**self).run(call, request)
    }
}

/// Gives the bytes of one file, with a limit.
pub trait ByteSource: Send + Sync {
    /// Reads the whole file.
    ///
    /// # Errors
    /// `exhausted` when the file is larger than the limit.
    fn read_all(&self, call: &Call, limit: u64) -> Result<Vec<u8>, Problem>;

    /// A name for provenance, such as the file name.
    fn name(&self) -> &str;
}

/// Bytes in memory.
#[derive(Clone, Debug)]
pub struct Bytes {
    name: String,
    bytes: Vec<u8>,
}

impl Bytes {
    /// Bytes with a name for provenance.
    #[must_use]
    pub fn new(name: &str, bytes: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            bytes,
        }
    }
}

impl ByteSource for Bytes {
    fn read_all(&self, call: &Call, limit: u64) -> Result<Vec<u8>, Problem> {
        call.check()?;
        if self.bytes.len() as u64 > limit {
            return Err(Problem::new(
                Class::Exhausted,
                "bigip.transport.too-large",
                "the file is larger than the limit",
            ));
        }
        Ok(self.bytes.clone())
    }

    fn name(&self) -> &str {
        &self.name
    }
}

/// A problem of an exchange that the device possibly got.
#[must_use]
pub fn lost_reply(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.transport.lost-reply", message)
        .delivered(Delivery::MaybeDelivered)
}

/// A problem of an exchange that the device did not get.
#[must_use]
pub fn not_sent(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.transport.not-sent", message)
}

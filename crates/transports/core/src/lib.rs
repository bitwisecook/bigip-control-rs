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

impl<T: HttpExchange + ?Sized> HttpExchange for &T {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        (**self).exchange(call, request)
    }

    fn protects_secrets(&self) -> bool {
        (**self).protects_secrets()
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
    /// The input holds a secret. A carrier that would put the input in a
    /// command line, which the process list of the device shows, refuses the
    /// request before it sends it.
    pub secret: bool,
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

/// One command line for the shell of the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellRequest {
    /// The command line, for `bash -c`.
    pub command: String,
    /// The standard input, if any. A secret goes only here, never in the
    /// command line, which the process list of the device shows.
    pub input: Option<Vec<u8>>,
    /// The input holds a secret. A carrier that would put the input in a
    /// command line refuses the request before it sends it.
    pub secret: bool,
}

impl ShellRequest {
    /// A command without input.
    #[must_use]
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            input: None,
            secret: false,
        }
    }

    /// Adds the standard input.
    #[must_use]
    pub fn input(mut self, input: impl Into<Vec<u8>>) -> Self {
        self.input = Some(input.into());
        self
    }

    /// Marks the input as a secret.
    #[must_use]
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
}

/// The complete output of one shell command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellReply {
    /// The output.
    pub stdout: Vec<u8>,
    /// The error output. A carrier that joins the two streams leaves this
    /// empty.
    pub stderr: Vec<u8>,
    /// The exit status, where the carrier gives one.
    pub exit: Option<i32>,
}

/// Runs one command line in the shell of the device: SSH with a bash login,
/// SSH with a tmsh login through `run util bash -c`, or shell over REST.
pub trait ShellCarrier: Send + Sync {
    /// Runs the command one time.
    ///
    /// # Errors
    /// A problem with the delivery of the command.
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem>;
}

impl<T: ShellCarrier + ?Sized> ShellCarrier for std::sync::Arc<T> {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        (**self).run(call, request)
    }
}

/// One request of the WAF service, as the WAF driver prepared it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WafRequest {
    /// The method, such as `GET`.
    pub method: String,
    /// The path of the service, such as `/mgmt/tm/asm/policies`.
    pub path: String,
    /// The JSON body, if any.
    pub body: Option<String>,
    /// The options of the service, as pairs.
    pub options: Vec<(String, String)>,
}

impl WafRequest {
    /// A request without a body or options.
    #[must_use]
    pub fn new(method: &str, path: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            path: path.into(),
            body: None,
            options: vec![],
        }
    }

    /// Sets the JSON body.
    #[must_use]
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }
}

/// The reply of the WAF service to one request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WafReply {
    /// The status.
    pub status: u16,
    /// The body.
    pub body: Vec<u8>,
}

/// Sends prepared requests to the WAF service: through iControl REST over
/// HTTPS, or through a device shell.
pub trait WafExchange: Send + Sync {
    /// Sends the request one time.
    ///
    /// # Errors
    /// A problem with the delivery of the request.
    fn exchange(&self, call: &Call, request: &WafRequest) -> Result<WafReply, Problem>;

    /// Sends the requests in order, one time each. A carrier that can send a
    /// batch in one exchange does so. The replies are in the order of the
    /// requests, and stop at the first problem.
    ///
    /// # Errors
    /// The problem of the first request that failed, with its delivery.
    fn batch(&self, call: &Call, requests: &[WafRequest]) -> Result<Vec<WafReply>, Problem> {
        requests
            .iter()
            .map(|request| self.exchange(call, request))
            .collect()
    }
}

impl<T: WafExchange + ?Sized> WafExchange for std::sync::Arc<T> {
    fn exchange(&self, call: &Call, request: &WafRequest) -> Result<WafReply, Problem> {
        (**self).exchange(call, request)
    }

    fn batch(&self, call: &Call, requests: &[WafRequest]) -> Result<Vec<WafReply>, Problem> {
        (**self).batch(call, requests)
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

/// Copies whole files to and from a folder of the device, such as SFTP does.
/// A path is absolute. It never sends a request again.
pub trait FileCarrier: Send + Sync {
    /// Writes the file, and replaces a file at the path.
    ///
    /// # Errors
    /// A problem with the delivery, or the refusal of the device.
    fn put(&self, call: &Call, path: &str, bytes: &[u8]) -> Result<(), Problem>;

    /// Reads the file, at most `limit` bytes.
    ///
    /// # Errors
    /// `not-found` for no file; `invalid` for a file larger than the limit.
    fn get(&self, call: &Call, path: &str, limit: u64) -> Result<Vec<u8>, Problem>;

    /// Removes the file. A file that is not there is not a failure.
    ///
    /// # Errors
    /// A problem with the delivery, or the refusal of the device.
    fn remove(&self, call: &Call, path: &str) -> Result<(), Problem>;
}

impl<T: FileCarrier + ?Sized> FileCarrier for std::sync::Arc<T> {
    fn put(&self, call: &Call, path: &str, bytes: &[u8]) -> Result<(), Problem> {
        (**self).put(call, path, bytes)
    }

    fn get(&self, call: &Call, path: &str, limit: u64) -> Result<Vec<u8>, Problem> {
        (**self).get(call, path, limit)
    }

    fn remove(&self, call: &Call, path: &str) -> Result<(), Problem> {
        (**self).remove(call, path)
    }
}

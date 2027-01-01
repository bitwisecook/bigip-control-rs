// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The interface of each transport. This package holds interfaces only.
//!
//! A driver takes any value that implements its interface. A transport
//! carries one prepared exchange, reports its [`Delivery`], and never sends it
//! again.

use std::fmt;

use bigip_call::{Call, Class, Delivery, Problem};

pub mod http_probe;
pub mod tmsh_over_shell;

/// One HTTP request that a driver prepared.
#[derive(Clone, PartialEq, Eq)]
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

impl fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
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
#[derive(Clone, PartialEq, Eq)]
pub struct HttpReply {
    /// The status.
    pub status: u16,
    /// Repeated header pairs. Each value character represents one byte (ISO 8859-1).
    pub headers: Vec<(String, String)>,
    /// The body, within the limit of the transport.
    pub body: Vec<u8>,
}

impl fmt::Debug for HttpReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpReply")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// Returns the origin-relative target of a management link. A BIG-IP can
/// describe its own resources with either its management authority or localhost.
#[must_use]
pub fn page_path(link: &str, management: Option<&http::uri::Authority>) -> Option<String> {
    let uri: http::Uri = link.parse().ok()?;
    match uri.authority() {
        Some(authority)
            if uri.scheme_str() == Some("https")
                && (authority.as_str() == "localhost" || management == Some(authority)) => {}
        None if uri.scheme().is_none() => {}
        _ => return None,
    }
    uri.path_and_query()
        .map(http::uri::PathAndQuery::as_str)
        .filter(|path| path.starts_with('/') && !path.starts_with("//"))
        .map(str::to_owned)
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

    /// Validates a returned link against the management origin of the exchange.
    fn page_path(&self, link: &str) -> Option<String> {
        page_path(link, None)
    }

    /// True only if the transport verifies the device, so no host between can
    /// read a request. A secret goes only through such a transport.
    fn protects_secrets(&self) -> bool {
        false
    }

    /// Sends the requests in order, one time each. A carrier that can send a
    /// batch in one exchange does so, such as one shell command for the
    /// routes of the WAF service. The replies are in the order of the
    /// requests, and stop at the first problem.
    ///
    /// # Errors
    /// The problem of the first request that failed, with its delivery.
    fn batch(&self, call: &Call, requests: &[HttpRequest]) -> Result<Vec<HttpReply>, Problem> {
        requests
            .iter()
            .map(|request| self.exchange(call, request))
            .collect()
    }
}

impl<T: HttpExchange + ?Sized> HttpExchange for &T {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        (**self).exchange(call, request)
    }

    fn page_path(&self, link: &str) -> Option<String> {
        (**self).page_path(link)
    }

    fn protects_secrets(&self) -> bool {
        (**self).protects_secrets()
    }

    fn batch(&self, call: &Call, requests: &[HttpRequest]) -> Result<Vec<HttpReply>, Problem> {
        (**self).batch(call, requests)
    }
}

impl<T: HttpExchange + ?Sized> HttpExchange for std::sync::Arc<T> {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        (**self).exchange(call, request)
    }

    fn page_path(&self, link: &str) -> Option<String> {
        (**self).page_path(link)
    }

    fn protects_secrets(&self) -> bool {
        (**self).protects_secrets()
    }

    fn batch(&self, call: &Call, requests: &[HttpRequest]) -> Result<Vec<HttpReply>, Problem> {
        (**self).batch(call, requests)
    }
}

/// One tmsh request that the tmsh driver prepared.
#[derive(Clone, PartialEq, Eq)]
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

/// Shows no input that holds a secret.
impl fmt::Debug for TmshRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let input = if self.secret {
            self.input.as_ref().map(|_| "<secret>")
        } else {
            self.input.as_deref()
        };
        formatter
            .debug_struct("TmshRequest")
            .field("command", &self.command)
            .field("input", &input)
            .field("secret", &self.secret)
            .finish()
    }
}

/// The complete output of one tmsh request.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TmshReply {
    /// The output.
    pub stdout: String,
    /// The error output.
    pub stderr: String,
    /// The exit status, where the carrier gives one.
    pub exit: Option<i32>,
}

impl TmshReply {
    /// The reply, if it has an exit status. Without one the exchange ended
    /// early, such as in a cut connection: the output is not complete and the
    /// command possibly ran.
    ///
    /// # Errors
    /// `bigip.transport.lost-reply`, maybe delivered.
    pub fn finished(self) -> Result<Self, Problem> {
        if self.exit.is_none() {
            return Err(lost_reply("the exchange ended without an exit status"));
        }
        Ok(self)
    }
}

impl fmt::Debug for TmshReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TmshReply")
            .field("exit", &self.exit)
            .finish_non_exhaustive()
    }
}

/// Runs one tmsh request. SSH with a tmsh login shell and any shell carrier
/// implement it, and must give the same replies.
pub trait TmshCarrier: Send + Sync {
    /// Runs the request one time.
    ///
    /// # Errors
    /// A problem with the delivery of the request.
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem>;

    /// Carries a prepared read. The default uses the same path as a possible
    /// effect. Carriers may retain a login only for a recognised read.
    ///
    /// # Errors
    ///
    /// As [`Self::run`].
    fn run_read(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        self.run(call, request)
    }

    /// Names the only writer that reboots the device, for the exact reviewed
    /// boot instance and native command. It must exclude outside software
    /// changes and other reboots until the boot has settled. The name must be
    /// nonsecret, and must change if the exclusion changes.
    ///
    /// Without a name a reboot is refused. Built-in carriers have none: the
    /// program gives it to its connection.
    fn software_boot_scope(&self, _boot_id: &str, _command: &str) -> Option<String> {
        None
    }

    /// Whether replies that carry protected data can travel over this carrier.
    fn protects_replies(&self) -> bool {
        false
    }

    /// Whether the input form can hold a secret: the carrier verifies the
    /// device, and the input reaches tmsh only as its standard input, never
    /// in a command line that the process list of the device shows.
    fn protects_input(&self) -> bool {
        false
    }
}

impl<T: TmshCarrier + ?Sized> TmshCarrier for std::sync::Arc<T> {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        (**self).run(call, request)
    }

    fn run_read(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        (**self).run_read(call, request)
    }

    fn protects_replies(&self) -> bool {
        (**self).protects_replies()
    }

    fn protects_input(&self) -> bool {
        (**self).protects_input()
    }

    fn software_boot_scope(&self, boot_id: &str, command: &str) -> Option<String> {
        (**self).software_boot_scope(boot_id, command)
    }
}

/// Runs a prepared tmsh read with a distinct form for each login shell.
pub trait TmshReadCarrier: Send + Sync {
    /// Sends the appropriate form and captures the exit status and output.
    /// # Errors
    /// The problem of sending the command or receiving a complete reply.
    fn read_tmsh(
        &self,
        call: &Call,
        shell_command: &str,
        tmsh_command: &str,
    ) -> Result<TmshReply, Problem>;
}

/// One command line for the shell of the device.
#[derive(Clone, PartialEq, Eq)]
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

impl fmt::Debug for ShellRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ShellRequest")
            .field("command", &self.command)
            .field("secret", &self.secret)
            .finish_non_exhaustive()
    }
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

impl ShellReply {
    /// The reply, if it has an exit status. Without one the exchange ended
    /// early, such as in a cut connection: the output is not complete and the
    /// command possibly ran.
    ///
    /// # Errors
    /// `bigip.transport.lost-reply`, maybe delivered.
    pub fn finished(self) -> Result<Self, Problem> {
        if self.exit.is_none() {
            return Err(lost_reply("the exchange ended without an exit status"));
        }
        Ok(self)
    }
}

/// The part of a file for any [`ShellCarrier`]. Through REST, the shell carries
/// its input as base64 in a script of at most 120 KiB.
pub const SHELL_PART: usize = 48 * 1024;

/// Runs one command line in the shell of the device: SSH with a bash login,
/// SSH with a tmsh login through `run util bash -c`, or shell over REST.
pub trait ShellCarrier: Send + Sync {
    /// Runs the command one time.
    ///
    /// # Errors
    /// A problem with the delivery of the command.
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem>;

    /// Runs a command that changes nothing on the device, one time. A carrier
    /// can use one login for several of them.
    ///
    /// # Errors
    /// As [`Self::run`].
    fn read(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.run(call, request)
    }

    /// Whether a protected input reaches the verified device only as stdin.
    fn protects_stdin(&self) -> bool {
        false
    }

    /// Whether replies that carry protected data can travel over this shell.
    fn protects_shell_replies(&self) -> bool {
        false
    }

    /// The most bytes of a file that one command should carry, as its input or
    /// its output.
    fn part_size(&self) -> usize {
        SHELL_PART
    }
}

impl<T: ShellCarrier + ?Sized> ShellCarrier for std::sync::Arc<T> {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        (**self).run(call, request)
    }

    fn read(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        (**self).read(call, request)
    }

    fn protects_stdin(&self) -> bool {
        (**self).protects_stdin()
    }

    fn protects_shell_replies(&self) -> bool {
        (**self).protects_shell_replies()
    }

    fn part_size(&self) -> usize {
        (**self).part_size()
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

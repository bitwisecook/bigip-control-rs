// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed tmsh reads. The query compiles each command and interprets the
//! native response independently of the connection that runs it.

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_transport::{TmshReadCarrier, TmshReply};

mod compiled;
mod component;
mod output;
mod words;

pub use compiled::Query;
pub use component::{Component, ComponentError};
pub use output::{Entry, Output};
pub use words::Argument;

// Used by the legacy commands while they share the compiler of a read.
#[doc(hidden)]
pub mod write {
    pub use super::compiled::{SAVE_TO_FILE, in_folder, write_name, write_pattern, writes_a_file};
    pub use super::words::{input_line, quoted, shell_command};

    /// Joins tmsh input lines for the exec form of a tmsh login shell.
    #[must_use]
    pub fn login_command(input: &str) -> String {
        input
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// A prepared read in the forms accepted by bash and by a tmsh login shell.
#[derive(Debug)]
pub struct ReadCommand {
    command: String,
    input: String,
}

impl ReadCommand {
    /// The full shell command, including the tmsh executable.
    #[must_use]
    pub fn shell_command(&self) -> &str {
        &self.command
    }

    /// The command with no shell wrapper for an account whose login shell is tmsh.
    #[must_use]
    pub fn tmsh_command(&self) -> String {
        write::login_command(&self.input)
    }
}

/// A complete reply, or the native text of a refusal. Transport and
/// incomplete-reply errors are returned separately by the carrier.
pub type ReadReply = Result<String, String>;

/// A failure preparing a query or processing a complete reply from tmsh.
#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    /// A query or its output was invalid.
    #[error("invalid {subject}: {reason}")]
    Invalid {
        /// The part of the read that was invalid.
        subject: &'static str,
        /// The constraint that was violated.
        reason: &'static str,
    },
    /// tmsh ran and refused the read.
    #[error("tmsh refused the command: {0}")]
    Refused(String),
}

impl QueryError {
    fn invalid(subject: &'static str, reason: &'static str) -> Self {
        Self::Invalid { subject, reason }
    }
}

impl From<QueryError> for Problem {
    fn from(error: QueryError) -> Self {
        match error {
            QueryError::Invalid { .. } => {
                Problem::new(Class::Invalid, "bigip.transport.request", error.to_string())
            }
            QueryError::Refused(message) => crate::native_error(
                &TmshReply {
                    stderr: message,
                    ..TmshReply::default()
                },
                crate::steps::LIST.class,
            ),
        }
    }
}

impl Query {
    /// Runs this query through a native tmsh carrier.
    /// # Errors
    /// The problem of preparing, sending or interpreting the read.
    pub fn run(&self, call: &Call, carrier: &impl TmshReadCarrier) -> Result<Output, Problem> {
        self.read(|command| {
            call.check()?;
            let reply =
                carrier.read_tmsh(call, command.shell_command(), &command.tmsh_command())?;
            let Some(status) = reply.exit else {
                return Err(Problem::new(
                    Class::Unavailable,
                    "bigip.transport.failed",
                    "the tmsh read has no exit status",
                )
                .delivered(Delivery::MaybeDelivered));
            };
            let warnings = reply
                .stderr
                .lines()
                .all(|line| line.is_empty() || line.starts_with(WARNING));
            if status != 0 || !warnings {
                let message = if reply.stderr.trim().is_empty() {
                    reply.stdout
                } else {
                    reply.stderr
                };
                return Ok(Err(message.trim().chars().take(512).collect()));
            }
            if reply.stderr.is_empty() {
                return Ok(Ok(reply.stdout));
            }
            let separator = if reply.stderr.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            Ok(Ok(reply.stderr + separator + &reply.stdout))
        })
    }
}

const WARNING: &str = "[api-status-warning] ";
const MAX_OUTPUT: usize = 8 * 1024 * 1024;

struct Answer {
    text: String,
    warnings: Vec<String>,
}

fn read<E: From<QueryError>>(
    carrier: &impl Fn(&ReadCommand) -> Result<ReadReply, E>,
    command: &ReadCommand,
) -> Result<Result<Answer, String>, E> {
    match carrier(command)? {
        Ok(text) => {
            let (text, warnings) = split_output(text)?;
            Ok(Ok(Answer { text, warnings }))
        }
        Err(message) => Ok(Err(message)),
    }
}

/// Splits native warnings from the text and checks the output bound.
/// # Errors
/// A reply larger than the configured tmsh read bound.
#[doc(hidden)]
pub fn split_output(mut text: String) -> Result<(String, Vec<String>), QueryError> {
    if text.len() > MAX_OUTPUT {
        return Err(QueryError::invalid(
            "tmsh output",
            "it is larger than 8 MiB",
        ));
    }
    let mut warnings = Vec::new();
    if text.contains(WARNING) {
        let (found, rest): (Vec<_>, Vec<_>) = text
            .split_inclusive('\n')
            .partition(|line| line.starts_with(WARNING));
        warnings = found
            .into_iter()
            .filter_map(|line| line.strip_prefix(WARNING))
            .map(|warning| warning.trim_end().to_owned())
            .collect();
        text = rest.concat();
    }
    Ok((text, warnings))
}

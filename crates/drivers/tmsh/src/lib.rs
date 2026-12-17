// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmsh driver. It mirrors tmsh: `list`, `show` and commands, and a `cli
//! transaction` as input. It returns native text and holds no semantic logic.
//! It does not know which carrier it has, so SSH and shell over REST give the
//! same replies.

use bigip_call::{Call, Class, Delivery, Native, Problem, RetryClass};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

/// The tmsh driver over one carrier.
#[derive(Debug)]
pub struct TmshDriver<C> {
    carrier: C,
    attempts: u32,
}

impl<C: TmshCarrier> TmshDriver<C> {
    /// A driver over the carrier.
    pub fn new(carrier: C) -> Self {
        Self {
            carrier,
            attempts: 3,
        }
    }

    /// The carrier.
    pub fn carrier(&self) -> &C {
        &self.carrier
    }

    /// Runs `list` of one component, from the root folder, with full paths.
    ///
    /// # Errors
    /// The problem of the carrier, or the native error output.
    pub fn list(
        &self,
        call: &Call,
        component: &str,
        name: Option<&str>,
    ) -> Result<String, Problem> {
        let mut command = format!("cd / ; list {component}");
        if let Some(name) = name {
            command.push(' ');
            command.push_str(&quote(name));
        }
        command.push_str(" all-properties");
        self.run(
            call,
            &TmshRequest {
                command: Some(command),
                input: None,
                secret: false,
            },
            RetryClass::Read,
        )
        .map(|reply| reply.stdout)
    }

    /// Runs commands as one `cli transaction`, sent as input. The lines before
    /// `submit` are lost if the session closes first; after `submit` reaches
    /// tmsh, it commits.
    ///
    /// # Errors
    /// The problem of the carrier with its delivery, or the error output as a
    /// refusal. The input form always exits 0.
    pub fn transaction(&self, call: &Call, lines: &[String]) -> Result<TmshReply, Problem> {
        let mut input = String::from("cd /\ncreate cli transaction\n");
        for line in lines {
            input.push_str(line);
            input.push('\n');
        }
        input.push_str("submit cli transaction\n");
        self.run(
            call,
            &TmshRequest {
                command: None,
                input: Some(input),
                secret: false,
            },
            RetryClass::Once,
        )
    }

    /// Runs one request with the retry class of its operation.
    ///
    /// # Errors
    /// As [`Self::list`].
    pub fn run(
        &self,
        call: &Call,
        request: &TmshRequest,
        class: RetryClass,
    ) -> Result<TmshReply, Problem> {
        let mut tries = 0;
        loop {
            tries += 1;
            call.check()?;
            match self.carrier.run(call, request) {
                Ok(reply)
                    if reply.exit.is_some_and(|code| code != 0)
                        || !reply.stderr.trim().is_empty() =>
                {
                    return Err(native_error(&reply, class));
                }
                Ok(reply) => return Ok(reply),
                Err(problem) => {
                    let problem = problem.step(class);
                    if tries < self.attempts && class.driver_may_resend(problem.delivery) {
                        continue;
                    }
                    return Err(problem);
                }
            }
        }
    }
}

/// The native error of tmsh output. A syntax error gives `invalid` here; the
/// adaptor reclassifies it by role and provisioning.
#[must_use]
pub fn native_error(reply: &TmshReply, step: RetryClass) -> Problem {
    let text = if reply.stderr.trim().is_empty() {
        &reply.stdout
    } else {
        &reply.stderr
    };
    let id = Native::message_id_in(text);
    let class = if text.contains("was not found") && id.is_some() {
        Class::NotFound
    } else {
        Class::Refused
    };
    Problem::new(class, "bigip.tmsh.error", "tmsh refused the request")
        .step(step)
        .delivered(Delivery::Answered)
        .native(Native {
            status: None,
            message_id: id,
            text: Some(text.trim().into()),
        })
}

/// Quotes a word for tmsh when it needs quotes.
#[must_use]
pub fn quote(word: &str) -> String {
    if word
        .chars()
        .any(|c| c.is_whitespace() || "{}\";".contains(c))
    {
        format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        word.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_only_when_needed() {
        assert_eq!(quote("/Common/web"), "/Common/web");
        assert_eq!(quote("a b"), "\"a b\"");
    }

    #[test]
    fn error_output_is_a_refusal_with_its_id() {
        let reply = TmshReply {
            stderr: "01020066:3: The requested value list (/P/x) already exists in partition P."
                .into(),
            ..TmshReply::default()
        };
        let problem = native_error(&reply, RetryClass::Once);
        assert_eq!(problem.class, Class::Refused);
        assert_eq!(problem.native.message_id.as_deref(), Some("01020066"));
    }
}

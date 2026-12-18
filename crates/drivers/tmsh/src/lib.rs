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

    /// Runs `list` of one component, from the root folder. tmsh then writes
    /// each name relative to `/`, such as `Tenant/pool`.
    ///
    /// `name` is tmsh text: put the quotes of tmsh around it first, with the
    /// one implementation in the text reader.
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
        match name {
            Some(name) => {
                command.push(' ');
                command.push_str(name);
            }
            // In the root folder, `list` without a name gives only the
            // objects of the root folder, which has none: `recursive` gives
            // the objects of every folder.
            None => command.push_str(" recursive"),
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

    /// Runs commands as one `cli transaction`, sent as input, in a folder.
    /// tmsh refuses a create, a modify or a delete in a transaction in the
    /// root folder, so the folder is a partition or a folder in one. The lines
    /// before `submit` are lost if the session closes first; after `submit`
    /// reaches tmsh, it commits.
    ///
    /// # Errors
    /// The problem of the carrier with its delivery, or the error output as a
    /// refusal. The input form always exits 0 and writes a failed `submit` to
    /// the standard output.
    pub fn transaction(
        &self,
        call: &Call,
        folder: &str,
        lines: &[String],
    ) -> Result<TmshReply, Problem> {
        let mut input = format!("cd {folder}\ncreate cli transaction\n");
        for line in lines {
            input.push_str(line);
            input.push('\n');
        }
        input.push_str("submit cli transaction\n");
        let reply = self.run(
            call,
            &TmshRequest {
                command: None,
                input: Some(input),
                secret: false,
            },
            RetryClass::Once,
        )?;
        if failed(&reply.stdout) {
            return Err(native_error(
                &TmshReply {
                    stderr: reply.stdout.clone(),
                    ..reply
                },
                RetryClass::Once,
            ));
        }
        Ok(reply)
    }

    /// Merges configuration text through tmsh input, with
    /// `load sys config merge from-terminal`. The text names each object by
    /// its full path. The merge is sent once and never again.
    ///
    /// # Errors
    /// The problem of the carrier, or the refusal of tmsh.
    pub fn merge(&self, call: &Call, stanza: &str) -> Result<TmshReply, Problem> {
        let mut input = String::from("cd /\nload sys config merge from-terminal\n");
        input.push_str(stanza);
        if !stanza.ends_with('\n') {
            input.push('\n');
        }
        self.input(call, input, false, RetryClass::Once)
    }

    /// Runs tmsh input, such as a command with a secret, which goes only in
    /// the input. tmsh input always exits 0, so a refusal is in the output
    /// or the error output.
    ///
    /// # Errors
    /// The problem of the carrier, or the refusal of tmsh.
    pub fn input(
        &self,
        call: &Call,
        input: String,
        secret: bool,
        class: RetryClass,
    ) -> Result<TmshReply, Problem> {
        let reply = self.run(
            call,
            &TmshRequest {
                command: None,
                input: Some(input),
                secret,
            },
            class,
        )?;
        if failed(&reply.stdout) {
            return Err(native_error(
                &TmshReply {
                    stderr: reply.stdout.clone(),
                    ..reply
                },
                class,
            ));
        }
        Ok(reply)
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

/// Whether the standard output of a transaction shows that tmsh refused it:
/// a failed `submit`, or a line with a message ID or a syntax error.
fn failed(stdout: &str) -> bool {
    stdout.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("transaction failed")
            || line.starts_with("Syntax Error")
            || Native::message_id_in(line).is_some_and(|id| line.starts_with(&id))
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_submit_on_the_output_is_a_refusal() {
        assert!(failed(
            "Command added to the current transaction\ntransaction failed: 01071473:3: not valid\n"
        ));
        assert!(!failed("Command added to the current transaction\n"));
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

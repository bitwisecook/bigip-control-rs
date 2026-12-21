// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmsh driver. It mirrors tmsh: `list`, `show` and commands, and a `cli
//! transaction` as input. It returns native text and holds no semantic logic.
//! It does not know which carrier it has, so SSH and shell over REST give the
//! same replies.

use bigip_call::{Call, Class, Delivery, Native, Problem, RetryClass};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

/// Raw commands, transactions and merges.
pub mod change;
pub mod query;

/// The native steps of this layer, with their retry classes from the
/// error part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A `list` or `show`.
    pub const LIST: Step = Step::new("tmsh:list", RetryClass::Read);
    /// A transaction with its `submit`.
    pub const TRANSACTION: Step = Step::new("tmsh:transaction", RetryClass::Once);
    /// A merge of configuration text.
    pub const MERGE: Step = Step::new("tmsh:merge", RetryClass::Once);

    /// Every step.
    pub const ALL: &[Step] = &[LIST, TRANSACTION, MERGE];
}

/// The tmsh driver over one carrier.
#[derive(Debug)]
pub struct TmshDriver<C> {
    carrier: C,
    breaker: bigip_call::Breaker,
    classify: bigip_call::Classifier,
}

impl<C: TmshCarrier> TmshDriver<C> {
    /// A driver over the carrier.
    pub fn new(carrier: C) -> Self {
        Self {
            carrier,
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
            steps::LIST.class,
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
            steps::TRANSACTION.class,
        )?;
        if failed(&reply.stdout) {
            return Err(native_error(
                &TmshReply {
                    stderr: reply.stdout.clone(),
                    ..reply
                },
                steps::TRANSACTION.class,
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
        self.input(call, input, false, steps::MERGE.class)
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
        let mut tries = bigip_call::Retrying::new(call, class);
        loop {
            call.check()?;
            self.breaker.check().map_err(|p| p.source(SOURCE))?;
            match self.carrier.run(call, request) {
                Ok(reply)
                    if reply.exit.is_some_and(|code| code != 0)
                        || !reply.stderr.trim().is_empty() =>
                {
                    self.breaker.record(false);
                    let mut problem = native_error(&reply, class).source(SOURCE);
                    (self.classify)(&mut problem);
                    return Err(problem);
                }
                Ok(reply) => {
                    self.breaker.record(false);
                    return Ok(reply);
                }
                Err(problem) => {
                    self.breaker
                        .record(problem.class == bigip_call::Class::Unavailable);
                    // A new session sends the full input again: the folder,
                    // and a transaction whose submit was not sent.
                    if !tries.again(&problem, None) {
                        return Err(tries.fail(problem).source(SOURCE));
                    }
                }
            }
        }
    }
}

/// The source of a problem of this driver.
pub const SOURCE: &str = "driver:tmsh";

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
            ..Native::default()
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
        let problem = native_error(&reply, steps::TRANSACTION.class);
        assert_eq!(problem.class, Class::Refused);
        assert_eq!(problem.native.message_id.as_deref(), Some("01020066"));
    }
}

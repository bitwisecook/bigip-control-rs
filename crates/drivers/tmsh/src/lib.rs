// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmsh driver. It mirrors tmsh: `list`, `show` and commands, and a `cli
//! transaction` as input. It returns native text and holds no semantic logic.
//! It does not know which carrier it has, so SSH and shell over REST give the
//! same replies.

use bigip_call::{Call, Class, Delivery, Native, Problem, RetryClass};
use bigip_secrets::zeroize::Zeroizing;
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

    /// Runs `list` of one object, from the folder of [`list_folder`]. tmsh then
    /// writes each name relative to that folder, such as `Tenant/pool`. An empty
    /// name is for the one object of a kind without names, such as `sys dns`.
    ///
    /// `name` is tmsh text: put the quotes of tmsh around it first, with the
    /// one implementation in the text reader.
    ///
    /// Some components take `all-properties` as the name of an object. For these,
    /// the driver sends the command again without that word.
    ///
    /// # Errors
    /// The problem of the carrier, or the native error output.
    pub fn list(&self, call: &Call, component: &str, name: &str) -> Result<String, Problem> {
        let space = if name.is_empty() { "" } else { " " };
        let folder = list_folder(component);
        let command = format!("cd {folder} ; list {component}{space}{name}");
        let options = options(component);
        match self.list_text(call, format!("{command}{options}")) {
            Err(problem)
                if !options.is_empty()
                    && refusal(&problem).is_some_and(query::refuses_all_properties) =>
            {
                self.list_text(call, command)
            }
            listed => listed,
        }
    }

    /// Runs `list` of every object of a component, in all folders.
    ///
    /// In the root folder, `list` gives only the objects of that folder, so the
    /// command has `recursive`. Some components take that word as the name of an
    /// object (`cm cert`, `ltm data-group internal`). For these, the driver
    /// sends one command for each level of folders, so a change between two
    /// commands is possible.
    ///
    /// # Errors
    /// As [`Self::list`].
    pub fn list_all(&self, call: &Call, component: &str) -> Result<Listing, Problem> {
        let folder = list_folder(component);
        if folder != "/" {
            let text = self.list(call, component, "")?;
            return Ok(Listing {
                text,
                folder: folder.into(),
            });
        }
        let recursive = self.list_text(
            call,
            format!("cd / ; list {component} recursive{}", options(component)),
        );
        let refused = match &recursive {
            Ok(text) => query::recursive_as_name(text),
            Err(problem) => refusal(problem).is_some_and(query::refuses_an_option),
        };
        let (true, Ok(component)) = (refused, component.parse()) else {
            return recursive.map(Listing::from);
        };
        let query = query::Query::list(component).by_level();
        query
            .read_with_folder(
                |command| match self.list_text(call, command.tmsh_command()) {
                    Ok(text) => Ok(Ok(text)),
                    Err(problem) => match refusal(&problem) {
                        Some(text) if query::is_about_command(text) => Ok(Err(text.into())),
                        _ => Err(problem),
                    },
                },
            )
            .map(|(output, folder)| Listing {
                text: output.text,
                folder: folder.into(),
            })
            .map_err(|mut problem| {
                if problem.native.source.is_none() {
                    problem = problem.source(SOURCE);
                    (self.classify)(&mut problem);
                }
                problem
            })
    }

    fn list_text(&self, call: &Call, command: String) -> Result<String, Problem> {
        let request = TmshRequest {
            command: Some(command),
            input: None,
            secret: false,
        };
        self.run(call, &request, steps::LIST.class)
            .map(|reply| reply.stdout)
    }

    /// Runs commands as one `cli transaction`, sent as input, in a folder:
    /// [`Self::rehearse`], then [`Self::commit`]. tmsh refuses a create, a
    /// modify or a delete in a transaction in the root folder, so the folder
    /// is a partition or a folder in one.
    ///
    /// # Errors
    /// As [`Self::rehearse`] and [`Self::commit`].
    pub fn transaction(
        &self,
        call: &Call,
        folder: &str,
        lines: &[String],
    ) -> Result<TmshReply, Problem> {
        self.commit(call, self.rehearse(call, folder, lines, false)?)
    }

    /// As [`Self::transaction`], when a line holds a secret.
    ///
    /// # Errors
    /// As [`Self::transaction`].
    pub fn secret_transaction(
        &self,
        call: &Call,
        folder: &str,
        lines: &[String],
    ) -> Result<(), Problem> {
        self.commit(call, self.rehearse(call, folder, lines, true)?)
            .map(drop)
    }

    /// Sends the lines of a transaction without the `submit`, in a session
    /// that then ends, so tmsh drops them. tmsh goes on after a line that it
    /// does not take, and a `submit` then commits the other lines. The input
    /// is one piece on each carrier, so nothing can hold the `submit` back in
    /// the same session.
    ///
    /// When a line holds a secret, the carrier must protect the input, and a
    /// problem has no text of the device: tmsh can repeat a value in another
    /// form than the one it got.
    ///
    /// # Errors
    /// `bigip.secret.not-allowed` before any send, the refusal of a line, or
    /// the problem of the carrier. Nothing changed.
    pub fn rehearse(
        &self,
        call: &Call,
        folder: &str,
        lines: &[String],
        secret: bool,
    ) -> Result<Rehearsed, Problem> {
        if secret {
            self.protects_input()?;
        }
        let input = Zeroizing::new(transaction_input(folder, lines));
        let unsent = input[..input.len() - SUBMIT.len()].to_owned();
        let reply = self.input(call, unsent, secret, RetryClass::Session);
        reply
            .and_then(|reply| {
                if reply.stdout.matches(TAKEN).count() == lines.len() {
                    return Ok(());
                }
                Err(native_error(&reply, RetryClass::Session))
            })
            .map_err(|mut problem| {
                if problem.delivery != Delivery::Answered {
                    problem.delivery = Delivery::NotSent;
                }
                if secret {
                    without_text(problem)
                } else {
                    problem
                }
            })?;
        Ok(Rehearsed {
            input,
            lines: lines.len(),
            secret,
        })
    }

    /// Sends a transaction with its `submit`, once. After `submit` reaches
    /// tmsh, it commits.
    ///
    /// # Errors
    /// The problem of the carrier with its delivery, or the refusal of tmsh.
    /// The `submit` was sent, so read the device before you trust a refusal.
    /// The delivery is [`Delivery::MaybeDelivered`] when tmsh did not take a
    /// line that it took in the rehearsal: the others possibly committed.
    pub fn commit(&self, call: &Call, rehearsed: Rehearsed) -> Result<TmshReply, Problem> {
        let Rehearsed {
            input,
            lines,
            secret,
        } = rehearsed;
        self.input(
            call,
            String::clone(&input),
            secret,
            steps::TRANSACTION.class,
        )
        .and_then(|reply| {
            if reply.stdout.matches(TAKEN).count() == lines {
                return Ok(reply);
            }
            Err(native_error(&reply, steps::TRANSACTION.class).delivered(Delivery::MaybeDelivered))
        })
        .map_err(|mut problem| {
            let text = problem.native.text.as_deref().unwrap_or_default();
            if text.contains(SYNTAX) && !text.contains(FAILED) {
                problem.delivery = Delivery::MaybeDelivered;
            }
            if secret {
                without_text(problem)
            } else {
                problem
            }
        })
    }

    /// Whether the input of this driver can hold a secret. No I/O.
    ///
    /// # Errors
    /// `bigip.secret.not-allowed` for a carrier that does not protect it.
    pub fn protects_input(&self) -> Result<(), Problem> {
        if self.carrier.protects_input() {
            return Ok(());
        }
        Err(bigip_call::secret::problem(
            "not_allowed",
            "a secret goes to tmsh only as input over SSH, never in a command line",
        )
        .delivered(Delivery::NotSent))
    }

    /// Merges configuration text through tmsh input, with
    /// `load sys config merge from-terminal`. The text names each object by
    /// its full path. The merge is sent once and never again.
    ///
    /// # Errors
    /// `bigip.tmsh.unescaped-variable` for a database variable whose value has
    /// no escapes, the problem of the carrier, or the refusal of tmsh.
    pub fn merge(&self, call: &Call, stanza: &str) -> Result<TmshReply, Problem> {
        check_variables(stanza)?;
        let mut input = String::from("cd /\nload sys config merge from-terminal\n");
        input.push_str(stanza);
        if !stanza.ends_with('\n') {
            input.push('\n');
        }
        self.input(call, input, false, steps::MERGE.class)
    }

    /// Runs tmsh input, such as a command with a secret, which goes only in
    /// the input. tmsh input always exits 0, so a refusal is in the output
    /// or the error output. The driver clears its copy of a secret input after
    /// the send.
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
        self.input_with(call, input, secret, class, true)
    }

    /// As [`Self::input`], for a command that calls other programs of the
    /// device, such as `tar`. Text of theirs on the error output is not a
    /// refusal, so the reply has it. The caller proves the effect of the
    /// command in another way.
    ///
    /// # Errors
    /// As [`Self::input`].
    pub fn input_of_programs(
        &self,
        call: &Call,
        input: String,
        secret: bool,
        class: RetryClass,
    ) -> Result<TmshReply, Problem> {
        self.input_with(call, input, secret, class, false)
    }

    fn input_with(
        &self,
        call: &Call,
        input: String,
        secret: bool,
        class: RetryClass,
        strict: bool,
    ) -> Result<TmshReply, Problem> {
        let mut request = TmshRequest {
            command: None,
            input: Some(input),
            secret,
        };
        let reply = self.run_with(call, &request, class, strict);
        if secret {
            bigip_secrets::zeroize::Zeroize::zeroize(&mut request.input);
        }
        let reply = reply?;
        let refusal = [&reply.stdout, &reply.stderr]
            .into_iter()
            .find(|text| failed(text))
            .cloned();
        if let Some(text) = refusal {
            return Err(native_error(
                &TmshReply {
                    stderr: text,
                    ..reply
                },
                class,
            ));
        }
        Ok(reply)
    }

    /// Runs one request with the retry class of its operation. A reply without
    /// an exit status is a lost reply, not a success. A status warning on the
    /// error output, such as for a deprecated property, is not a refusal.
    ///
    /// # Errors
    /// As [`Self::list`].
    pub fn run(
        &self,
        call: &Call,
        request: &TmshRequest,
        class: RetryClass,
    ) -> Result<TmshReply, Problem> {
        self.run_with(call, request, class, true)
    }

    fn run_with(
        &self,
        call: &Call,
        request: &TmshRequest,
        class: RetryClass,
        strict: bool,
    ) -> Result<TmshReply, Problem> {
        let mut tries = bigip_call::Retrying::new(call, class);
        self.breaker.check().map_err(|p| p.source(SOURCE))?;
        loop {
            call.check()?;
            let reply = if class == RetryClass::Read {
                self.carrier.run_read(call, request)
            } else {
                self.carrier.run(call, request)
            };
            match reply.and_then(TmshReply::finished) {
                Ok(reply)
                    if reply.exit.is_some_and(|code| code != 0)
                        || (strict && !only_warnings(&reply.stderr)) =>
                {
                    self.breaker.record(false);
                    let mut problem = native_error(&reply, class).source(SOURCE);
                    let command = request.command.as_deref();
                    if absent_route(command, &problem) || absent_policy(command, &problem) {
                        problem.class = Class::NotFound;
                    } else if problem.class == Class::NotFound && names_another(command, &problem) {
                        problem.class = Class::Refused;
                    }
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
                    if !tries.again(&problem, None) || self.breaker.check().is_err() {
                        return Err(tries.fail(problem).source(SOURCE));
                    }
                }
            }
        }
    }
}

/// A transaction whose lines tmsh took in a session without a `submit`.
pub struct Rehearsed {
    input: Zeroizing<String>,
    lines: usize,
    secret: bool,
}

/// A line can hold a secret, so this does not show it.
impl std::fmt::Debug for Rehearsed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Rehearsed")
            .field("lines", &self.lines)
            .field("secret", &self.secret)
            .finish_non_exhaustive()
    }
}

/// The objects of one component.
#[derive(Clone, PartialEq, Eq)]
pub struct Listing {
    /// The configuration text.
    pub text: String,
    /// The folder that a short name in the text is relative to.
    pub folder: String,
}

/// The text of a command in the root folder.
impl From<String> for Listing {
    fn from(text: String) -> Self {
        Self {
            text,
            folder: "/".into(),
        }
    }
}

/// Configuration can contain secrets, so this does not show it.
impl std::fmt::Debug for Listing {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Listing")
            .field("bytes", &self.text.len())
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

/// The text of a refusal that tmsh gave.
fn refusal(problem: &Problem) -> Option<&str> {
    (problem.code == "bigip.tmsh.error")
        .then_some(problem.native.text.as_deref())
        .flatten()
}

const SUBMIT: &str = "submit cli transaction\n";
const SYNTAX: &str = "Syntax Error";
const FAILED: &str = "transaction failed";
/// What tmsh writes for each line that it takes into a transaction.
const TAKEN: &str = "added to the current transaction";
const ADDED: &str = "Command added to the current transaction";
/// What tmsh writes when the input ends in an open transaction.
const LEFT_OPEN: &str = "Batch mode transaction is active, it will be lost, quit anyway? (y/n)";

/// The input of one `cli transaction` in a folder.
fn transaction_input(folder: &str, lines: &[String]) -> String {
    const START: &str = "create cli transaction\n";
    // One allocation: a growth would leave a copy of a secret in memory.
    let size = lines.iter().map(|line| line.len() + 1).sum::<usize>();
    let mut input = String::with_capacity(folder.len() + 4 + START.len() + size + SUBMIT.len());
    input.push_str("cd ");
    input.push_str(folder);
    input.push('\n');
    input.push_str(START);
    for line in lines {
        input.push_str(line);
        input.push('\n');
    }
    input.push_str(SUBMIT);
    input
}

/// The problem of an exchange that held a secret, without the text of the
/// device or of the carrier.
fn without_text(problem: Problem) -> Problem {
    let mut hidden = Problem::new(
        problem.class,
        &problem.code,
        "the tmsh transaction did not succeed; its text is not shown, because a line has a secret",
    )
    .delivered(problem.delivery);
    hidden.retry = problem.retry;
    hidden.retry_class = problem.retry_class;
    hidden.native.message_id = problem.native.message_id;
    hidden.native.source = problem.native.source;
    hidden.native.attempts = problem.native.attempts;
    hidden.native.os_error = problem.native.os_error;
    hidden
}

/// The source of a problem of this driver.
pub const SOURCE: &str = "driver:tmsh";

/// Whether a text of tmsh has no line other than a status warning.
#[must_use]
pub fn only_warnings(text: &str) -> bool {
    text.lines()
        .all(|line| line.trim().is_empty() || line.starts_with(query::WARNING))
}

/// Whether the standard output of a transaction shows that tmsh refused it:
/// a failed `submit`, or a line with a message ID or a syntax error.
fn failed(stdout: &str) -> bool {
    stdout.lines().any(|line| {
        let line = line.trim_start();
        [FAILED, SYNTAX, "Unexpected Error", "Data Input Error"]
            .iter()
            .any(|start| line.starts_with(start))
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
            text: Some(without_progress(text)),
            ..Native::default()
        })
}

/// The text without what tmsh writes for each line that it takes and at the
/// end of the input. The REST shell joins these with the text of the error.
fn without_progress(text: &str) -> String {
    let lines: Vec<_> = text
        .lines()
        .filter(|line| line.trim() != ADDED)
        .map(|line| line.strip_prefix(LEFT_OPEN).map_or(line, str::trim_start))
        .collect();
    let kept = lines.join("\n");
    let kept = kept.trim();
    if kept.is_empty() { text.trim() } else { kept }.into()
}

/// The folder where `list` gives all of a component. In the root folder,
/// 21.1.0.4 shows `none` for the communities, traps, users and disk monitors of
/// `sys snmp`, which are in `/Common`.
#[must_use]
pub fn list_folder(component: &str) -> &'static str {
    match component {
        "sys snmp" => "/Common",
        _ => "/",
    }
}

/// The option that makes `list` give each setting. With it, tmsh does not find a WAF
/// policy outside `/Common` (WB-077), so a WAF policy is listed without it.
fn options(component: &str) -> &'static str {
    match component {
        "asm policy" => "",
        _ => " all-properties",
    }
}

/// Whether tmsh says that the one WAF policy of a `list` is not there. This reply
/// has no message ID. With an option, tmsh says it of a policy outside `/Common`
/// that is there, so that reply does not count.
fn absent_policy(command: Option<&str>, problem: &Problem) -> bool {
    let Some(command) = command.and_then(|text| text.rsplit(';').next()) else {
        return false;
    };
    let words = bigip_conf_tree::tmsh::words(command);
    let [list, module, kind, name] = words.as_slice() else {
        return false;
    };
    let text = problem.native.text.as_deref().unwrap_or_default();
    let found = text
        .strip_prefix("The requested ASM policy (")
        .and_then(|text| text.split_once(") was not found"));
    let plain = |name: &str| name.trim_start_matches('/').to_owned();
    (&**list, &**module, &**kind) == ("list", "asm", "policy")
        && !name.contains(['*', '?', '[', '@'])
        && found.is_some_and(|(found, _)| plain(found) == plain(name))
}

/// Whether tmsh says that the one route of a `list` is not there. This reply
/// has no message ID, so only the exact text for the requested name counts.
fn absent_route(command: Option<&str>, problem: &Problem) -> bool {
    let Some(command) = command.and_then(|text| text.rsplit(';').next()) else {
        return false;
    };
    let words = bigip_conf_tree::tmsh::words(command);
    let [list, module, kind, name, ..] = words.as_slice() else {
        return false;
    };
    let plain = |name: &str| name.trim_start_matches('/').to_owned();
    let found = problem
        .native
        .text
        .as_deref()
        .and_then(|text| text.strip_prefix("route not found: "));
    list == "list"
        && plain(module) == "net"
        && kind == "route"
        && !name.contains(['*', '?', '[', '@'])
        && found.is_some_and(|found| plain(found) == plain(name))
}

/// Whether the `not found` of a `list` names an object that the command does not
/// name, so it says nothing about the requested one. A folder that would hold the
/// requested object counts as its name. A pattern can match any name.
fn names_another(command: Option<&str>, problem: &Problem) -> bool {
    let Some(command) = command.and_then(|text| text.rsplit(';').next()) else {
        return false;
    };
    let text = problem.native.text.as_deref().unwrap_or_default();
    let Some((before, _)) = text.split_once(") was not found") else {
        return false;
    };
    let Some((_, found)) = before.rsplit_once('(') else {
        return false;
    };
    let plain = |name: &str| {
        let name = name.trim_start_matches('/');
        name.strip_prefix("Common/").unwrap_or(name).to_owned()
    };
    // A GTM pool has its record type before its name.
    let found = [found, found.rsplit(' ').next().unwrap_or(found)].map(plain);
    let words = bigip_conf_tree::tmsh::words(command);
    // Each component has a module and at least one more word.
    let [list, _, _, asked @ ..] = words.as_slice() else {
        return false;
    };
    let is_named = |word: &str| {
        if word.contains('*') {
            return true;
        }
        let word = plain(bigip_conf_tree::tmsh::unquote(word));
        found.iter().any(|found| {
            let folder = word.strip_prefix(&**found);
            word == *found
                || found.ends_with(&format!("/{word}"))
                || folder.is_some_and(|rest| rest.starts_with('/'))
        })
    };
    let options = ["all-properties", "recursive", "one-line"];
    list == "list"
        && !asked
            .iter()
            .filter(|word| !options.contains(&&***word))
            .any(|word| is_named(word))
}

/// Refuses text in which the value of a database variable has a quotation mark
/// or a backslash without an escape. An SCF and `tmsh list` write it like that,
/// and a merge of it succeeds but gives the variable another value. A value
/// that has only pairs of backslashes reads as escaped.
pub(crate) fn check_variables(text: &str) -> Result<(), Problem> {
    let mut variable = None;
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("sys db ") {
            variable = header.split_whitespace().next();
        } else if line.starts_with('}') {
            variable = None;
        }
        let Some(name) = variable else { continue };
        let value = line
            .trim()
            .strip_prefix("value \"")
            .and_then(|rest| rest.strip_suffix('"'));
        if value.is_some_and(|value| !is_escaped(value)) {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.tmsh.unescaped-variable",
                format!(
                    "the value of the database variable {name} has a quotation mark or a backslash without an escape, so a merge gives it another value; write a backslash before each"
                ),
            )
            .delivered(Delivery::NotSent));
        }
    }
    Ok(())
}

fn is_escaped(value: &str) -> bool {
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '"' || (c == '\\' && !matches!(chars.next(), Some('"' | '\\'))) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_not_found_is_only_about_the_object_that_it_names() {
        let another = |command: &str, name: &str| {
            let text = format!("01020036:3: The requested object {name}was not found.");
            let problem = Problem::new(Class::NotFound, "bigip.tmsh.error", "refused");
            let problem = problem.native(Native {
                text: Some(text),
                ..Native::default()
            });
            names_another(Some(command), &problem)
        };
        let pool = "cd / ; list ltm pool /P/web all-properties";
        for name in ["(/P/web) ", "(P/web) ", "(/P) ", ""] {
            assert!(!another(pool, name), "{name}");
        }
        for name in ["(/Common/all-properties) ", "(/P/web2) ", "(/P/we) "] {
            assert!(another(pool, name), "{name}");
        }
        assert!(!another("cd / ; list gtm pool a /P/web", "(A /P/web) "));
        assert!(!another("cd / ; list auth user ann", "(/Common/ann) "));
        assert!(!another("cd / ; list /ltm pool web", "(/P/web) "));
        assert!(!another("cd / ; list ltm pool \"/P/a b\"", "(/P/a b) "));
        assert!(!another("cd / ; list ltm pool /P/a_*", "(/P/b) "));
        assert!(!another("delete ltm pool /P/web", "(/P/other) "));
    }

    #[test]
    fn a_policy_is_absent_only_after_a_list_without_an_option() {
        let problem = Problem::new(Class::Refused, "bigip.tmsh.error", "refused").native(Native {
            text: Some("The requested ASM policy (/P/a) was not found".into()),
            ..Native::default()
        });
        let absent = |command: &str| absent_policy(Some(command), &problem);
        assert!(absent("cd / ; list asm policy /P/a"));
        assert!(absent("cd / ; list asm policy P/a"));
        assert!(!absent("cd / ; list asm policy /P/a all-properties"));
        assert!(!absent("cd / ; list asm policy /P/b"));
        assert_eq!(options("asm policy"), "");
    }

    #[test]
    fn a_failed_submit_on_the_output_is_a_refusal() {
        assert!(failed(
            "Command added to the current transaction\ntransaction failed: 01071473:3: not valid\n"
        ));
        assert!(!failed("Command added to the current transaction\n"));
    }

    #[test]
    fn a_status_warning_is_a_refusal_only_with_an_error() {
        const WARNING: &str =
            "[api-status-warning] cm/remove-from-trust, properties : deprecated : ca-device\n";
        for (stderr, exit, accepted) in [
            (WARNING.to_owned(), 0, true),
            (WARNING.to_owned(), 1, false),
            (format!("{WARNING}01070734:3: not valid\n"), 0, false),
        ] {
            let reply = TmshReply {
                stderr,
                exit: Some(exit),
                ..taken()
            };
            assert_eq!(send(true, Ok(reply)).0.is_ok(), accepted);
        }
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

    #[test]
    fn a_refusal_over_the_rest_shell_shows_only_the_error() {
        // The texts are from 21.1.0.4.
        let error = "transaction failed: 01020066:3: The requested Pool (/P/p) already exists.";
        let text = |stdout: String| {
            let reply = TmshReply {
                stdout,
                ..TmshReply::default()
            };
            native_error(&reply, steps::TRANSACTION.class).native.text
        };
        for joined in [
            format!("{ADDED}\n{ADDED}\n{error}\n{LEFT_OPEN} \n"),
            format!("{ADDED}\n{LEFT_OPEN} {error}"),
        ] {
            assert_eq!(text(joined).as_deref(), Some(error));
        }
        // Without an error, the text stays: it is all that the reader has.
        assert_eq!(text(format!("{ADDED}\n")).as_deref(), Some(ADDED));
    }

    /// Gives one reply, and keeps the requests as their debug text.
    struct Carrier {
        protects: bool,
        /// The reply to an input with a `submit`.
        reply: Result<TmshReply, Problem>,
        sent: std::sync::Mutex<Vec<String>>,
    }

    impl TmshCarrier for Carrier {
        fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
            assert!(request.secret && request.command.is_none());
            assert!(request.input.as_deref().unwrap().contains("dummy-one"));
            let input = request.input.as_deref().unwrap();
            self.sent.lock().unwrap().push(format!("{request:?}"));
            if input.ends_with(SUBMIT) {
                self.reply.clone()
            } else {
                Ok(taken())
            }
        }

        fn protects_input(&self) -> bool {
            self.protects
        }
    }

    fn taken() -> TmshReply {
        TmshReply {
            stdout: "Command added to the current transaction\n".into(),
            exit: Some(0),
            ..TmshReply::default()
        }
    }

    fn send(protects: bool, reply: Result<TmshReply, Problem>) -> (Result<(), Problem>, usize) {
        let driver = TmshDriver::new(Carrier {
            protects,
            reply,
            sent: std::sync::Mutex::default(),
        });
        let line = "modify ltm monitor http /P/x { password dummy-one }".to_owned();
        let result = driver.secret_transaction(&Call::new(), "/P", &[line]);
        let sent = driver.carrier.sent.lock().unwrap();
        assert!(!format!("{result:?} {sent:?}").contains("dummy-one"));
        (result, sent.len())
    }

    #[test]
    fn a_secret_transaction_shows_no_text_and_keeps_the_facts() {
        let done = taken();
        let (result, sent) = send(true, Ok(done.clone()));
        assert_eq!((result, sent), (Ok(()), 2));

        let (result, sent) = send(true, Ok(TmshReply::default()));
        let problem = result.unwrap_err();
        assert_eq!((problem.delivery, sent), (Delivery::MaybeDelivered, 2));

        let refusal = TmshReply {
            stdout: "transaction failed: 01070734:3: bad password (dummy-one)\n".into(),
            ..done
        };
        let problem = send(true, Ok(refusal)).0.unwrap_err();
        assert_eq!(problem.class, Class::Refused);
        assert_eq!(problem.delivery, Delivery::Answered);
        assert_eq!(problem.native.message_id.as_deref(), Some("01070734"));
        assert_eq!(problem.native.text, None);

        // The line was good in the rehearsal, so a `submit` was sent and
        // possibly committed the others.
        let refusal = TmshReply {
            stderr: "Syntax Error: \"dummy-one\" unknown property\n".into(),
            ..taken()
        };
        let problem = send(true, Ok(refusal)).0.unwrap_err();
        assert_eq!(problem.delivery, Delivery::MaybeDelivered);

        let lost = bigip_transport::lost_reply("closed after dummy-one");
        let problem = send(true, Err(lost)).0.unwrap_err();
        assert_eq!(problem.delivery, Delivery::MaybeDelivered);
        assert_eq!(problem.code, "bigip.transport.lost-reply");
    }

    #[test]
    fn a_carrier_that_does_not_protect_the_input_gets_no_secret() {
        let (result, sent) = send(false, Ok(TmshReply::default()));
        let problem = result.unwrap_err();
        assert_eq!(problem.code, "bigip.secret.not-allowed");
        assert_eq!((problem.delivery, sent), (Delivery::NotSent, 0));
    }
}

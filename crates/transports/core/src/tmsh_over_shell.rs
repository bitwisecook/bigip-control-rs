// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Carries prepared tmsh operations over a supplied device shell.

use bigip_call::{Call, Class, Delivery, Problem};

use crate::{
    ShellCarrier, ShellReply, ShellRequest, TmshCarrier, TmshReadCarrier, TmshReply, TmshRequest,
};

/// A tmsh carrier that uses one supplied device shell. It creates no login and
/// does not start a local process. The caller chooses and qualifies the shell.
#[derive(Clone, Debug)]
pub struct TmshOverShell<C>(C);

const COMMAND_LIMIT: usize = 120 * 1024;
const STREAM_LIMIT: usize = 8 * 1024 * 1024;

impl<C> TmshOverShell<C> {
    /// Wraps an existing shell carrier.
    #[must_use]
    pub const fn new(shell: C) -> Self {
        Self(shell)
    }
}

fn request_problem(class: Class, message: &'static str) -> Problem {
    Problem::new(class, "bigip.transport.tmsh-over-shell", message)
}

fn check_command(command: &str) -> Result<(), Problem> {
    if command.is_empty() || command.contains('\0') || command.len() > COMMAND_LIMIT {
        return Err(request_problem(
            Class::Invalid,
            "the tmsh command is empty, invalid or too large",
        ));
    }
    Ok(())
}

fn text(bytes: Vec<u8>) -> Result<String, Problem> {
    String::from_utf8(bytes).map_err(|_| {
        request_problem(Class::Integrity, "the tmsh reply is not UTF-8")
            .delivered(Delivery::Answered)
    })
}

fn reply(shell: ShellReply) -> Result<TmshReply, Problem> {
    let ShellReply {
        stdout,
        stderr,
        exit,
    } = shell.finished()?;
    if stdout.len().saturating_add(stderr.len()) > STREAM_LIMIT {
        return Err(
            request_problem(Class::Exhausted, "the tmsh reply exceeds the output limit")
                .delivered(Delivery::Answered),
        );
    }
    Ok(TmshReply {
        stdout: text(stdout)?,
        stderr: text(stderr)?,
        exit,
    })
}

fn shell_word(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

fn exec_request(command: &str) -> Result<ShellRequest, Problem> {
    check_command(command)?;
    let shell = format!("tmsh -q -c {}", shell_word(command));
    check_command(&shell)?;
    Ok(ShellRequest::new(shell))
}

fn read_commands(command: &str) -> bool {
    command
        .split(';')
        .all(|line| matches!(line.split_whitespace().next(), Some("cd" | "list" | "show")))
}

fn unquote_tmsh_command(command: &str) -> Option<String> {
    let arguments = command.strip_prefix("tmsh -q ")?;
    let mut quoted = false;
    let mut chars = arguments.chars();
    let mut word = String::new();
    let mut words = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            '\'' => quoted = !quoted,
            c if c.is_control() => return None,
            c if quoted => word.push(c),
            '\\' if chars.next() == Some('\'') => word.push('\''),
            ' ' if !word.is_empty() => words.push(std::mem::take(&mut word)),
            ' ' => {}
            c if c.is_ascii_alphanumeric() || "_-./:%,+=@".contains(c) => word.push(c),
            _ => return None,
        }
    }
    if quoted || word.is_empty() {
        return None;
    }
    words.push(word);
    match words.as_slice() {
        [option, code] if option == "-c" => Some(code.clone()),
        [first, ..] if !first.starts_with('-') => Some(words.join(" ")),
        _ => None,
    }
}

impl<C: ShellCarrier> TmshCarrier for TmshOverShell<C> {
    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        call.check()?;
        let shell = match (&request.command, &request.input) {
            (Some(command), None) if !request.secret => exec_request(command)?,
            (None, Some(input)) => {
                if input.is_empty() || input.contains('\0') || input.len() > STREAM_LIMIT {
                    return Err(request_problem(
                        Class::Invalid,
                        "the tmsh input is empty, invalid or too large",
                    ));
                }
                if request.secret && !self.protects_input() {
                    return Err(request_problem(
                        Class::Unsupported,
                        "this shell cannot carry protected tmsh input",
                    ));
                }
                ShellRequest {
                    command: "tmsh -q".into(),
                    input: Some(input.as_bytes().into()),
                    secret: request.secret,
                }
            }
            _ => {
                return Err(request_problem(
                    Class::Invalid,
                    "provide one tmsh command or input; a secret requires input",
                ));
            }
        };
        reply(self.0.run(call, &shell)?)
    }

    fn run_read(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        if let (Some(command), None, false) = (&request.command, &request.input, request.secret)
            && read_commands(command)
        {
            call.check()?;
            return reply(self.0.read(call, &exec_request(command)?)?);
        }
        self.run(call, request)
    }

    fn protects_replies(&self) -> bool {
        self.0.protects_shell_replies()
    }

    fn protects_input(&self) -> bool {
        self.0.protects_stdin()
    }
}

impl<C: ShellCarrier> TmshReadCarrier for TmshOverShell<C> {
    fn read_tmsh(
        &self,
        call: &Call,
        shell_command: &str,
        tmsh_command: &str,
    ) -> Result<TmshReply, Problem> {
        call.check()?;
        check_command(shell_command)?;
        if !read_commands(tmsh_command)
            || unquote_tmsh_command(shell_command).as_deref() != Some(tmsh_command)
        {
            return Err(request_problem(
                Class::Invalid,
                "the read needs a prepared tmsh command",
            ));
        }
        reply(self.0.read(call, &ShellRequest::new(shell_command))?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct Fixture {
        protected: bool,
        exchanges: Mutex<Vec<(bool, ShellRequest)>>,
        reply: Option<ShellReply>,
    }

    impl Fixture {
        fn new(protected: bool) -> Self {
            Self {
                protected,
                exchanges: Mutex::default(),
                reply: Some(ShellReply {
                    stdout: b"out\n".to_vec(),
                    stderr: b"warning\n".to_vec(),
                    exit: Some(3),
                }),
            }
        }

        fn record(&self, read: bool, request: &ShellRequest) -> Result<ShellReply, Problem> {
            self.exchanges.lock().unwrap().push((read, request.clone()));
            self.reply
                .clone()
                .ok_or_else(|| crate::lost_reply("fixture lost reply"))
        }
    }

    impl ShellCarrier for Fixture {
        fn run(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
            self.record(false, request)
        }

        fn read(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
            self.record(true, request)
        }

        fn protects_stdin(&self) -> bool {
            self.protected
        }

        fn protects_shell_replies(&self) -> bool {
            self.protected
        }
    }

    fn command(text: &str) -> TmshRequest {
        TmshRequest {
            command: Some(text.into()),
            input: None,
            secret: false,
        }
    }

    fn input(text: &str) -> TmshRequest {
        TmshRequest {
            command: None,
            input: Some(text.into()),
            secret: true,
        }
    }

    #[test]
    fn exact_exec_word_and_distinct_native_reply() {
        let tmsh = TmshOverShell::new(Fixture::new(true));
        let result = tmsh
            .run(&Call::new(), &command("list ltm pool 'p'"))
            .unwrap();
        assert_eq!(
            (result.stdout.as_str(), result.stderr.as_str(), result.exit),
            ("out\n", "warning\n", Some(3))
        );
        let commands = tmsh.0.exchanges.lock().unwrap();
        assert_eq!(
            commands.as_slice(),
            &[(
                false,
                ShellRequest::new("tmsh -q -c 'list ltm pool '\\''p'\\'''")
            )]
        );
    }

    #[test]
    fn protected_input_stays_out_of_the_command_and_diagnostics() {
        let tmsh = TmshOverShell::new(Fixture::new(true));
        let protected = "synthetic input";
        tmsh.run(&Call::new(), &input(protected)).unwrap();
        let requests = tmsh.0.exchanges.lock().unwrap();
        assert_eq!(
            requests.as_slice(),
            &[(
                false,
                ShellRequest::new("tmsh -q").input(protected).secret()
            )]
        );
        assert!(!format!("{requests:?}").contains(protected));
        assert!(tmsh.protects_input());
        assert!(tmsh.protects_replies());
    }

    #[test]
    fn invalid_secret_and_unbounded_forms_never_send() {
        let tmsh = TmshOverShell::new(Fixture::new(false));
        let call = Call::new();
        let refusal = tmsh.run(&call, &input("synthetic input")).unwrap_err();
        assert_eq!(
            (refusal.class, refusal.delivery),
            (Class::Unsupported, Delivery::NotSent)
        );
        for request in [
            command(""),
            command("list\0"),
            command(&"x".repeat(COMMAND_LIMIT + 1)),
            TmshRequest {
                secret: true,
                ..command("marked secret")
            },
            TmshRequest {
                input: Some("two ways".into()),
                ..command("list")
            },
        ] {
            assert_eq!(
                tmsh.run(&call, &request).unwrap_err().delivery,
                Delivery::NotSent
            );
        }
        assert!(tmsh.0.exchanges.lock().unwrap().is_empty());
    }

    #[test]
    fn read_admission_is_separate_and_checks_both_prepared_forms() {
        let tmsh = TmshOverShell::new(Fixture::new(true));
        let call = Call::new();
        tmsh.run_read(&call, &command("cd /; list ltm pool"))
            .unwrap();
        tmsh.run_read(&call, &command("modify ltm pool p")).unwrap();
        tmsh.read_tmsh(
            &call,
            "tmsh -q list ltm pool '\"a b\"'",
            "list ltm pool \"a b\"",
        )
        .unwrap();
        tmsh.read_tmsh(
            &call,
            "tmsh -q -c 'cd /Common; list ltm pool'",
            "cd /Common; list ltm pool",
        )
        .unwrap();
        for shell in [
            "tmsh -q list; other",
            "tmsh -q list x$(other)",
            "tmsh -q -c 'delete p'",
        ] {
            let refusal = tmsh.read_tmsh(&call, shell, "list").unwrap_err();
            assert_eq!(refusal.delivery, Delivery::NotSent);
        }
        let sent = tmsh
            .0
            .exchanges
            .lock()
            .unwrap()
            .iter()
            .map(|(read, _)| *read)
            .collect::<Vec<_>>();
        assert_eq!(sent, [true, false, true, true]);
    }

    #[test]
    fn a_lost_status_remains_maybe_delivered_without_retry() {
        let tmsh = TmshOverShell::new(Fixture {
            reply: Some(ShellReply::default()),
            ..Fixture::new(true)
        });
        let result = tmsh
            .run(&Call::new(), &command("modify ltm pool p"))
            .unwrap_err();
        assert_eq!(result.delivery, Delivery::MaybeDelivered);
        assert_eq!(tmsh.0.exchanges.lock().unwrap().len(), 1);
    }
}

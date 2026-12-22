// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The device shell through the utility endpoint of the iControl REST driver.
//!
//! The endpoint gives no exit status, so the script adds the status as the
//! last line of its output, and a reply without that line is incomplete. The
//! endpoint joins the output and the error output. The command line is in the
//! process list of the device, so a request with a secret is refused before
//! it is sent: use SSH for it.

use base64::Engine as _;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_rest::RestDriver;

/// The native steps of this layer, with their retry classes from the error
/// part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A command of the device shell: sent one time.
    pub const COMMAND: Step = Step::new("shell-over-rest:command", RetryClass::Once);

    /// Every step.
    pub const ALL: &[Step] = &[COMMAND];
}
use bigip_transport::{
    HttpExchange, ShellCarrier, ShellReply, ShellRequest, TmshCarrier, TmshReadCarrier, TmshReply,
    TmshRequest,
};

const TRAILER: &str = "__bigip_shell_status=";

/// The longest script that the endpoint takes.
pub const MAX_SCRIPT: usize = 120 * 1024;

/// The shell and tmsh through the REST driver.
#[derive(Debug)]
pub struct ShellOverRest<E> {
    driver: RestDriver<E>,
}

impl<E: HttpExchange> ShellOverRest<E> {
    /// A carrier over the REST driver.
    pub fn new(driver: RestDriver<E>) -> Self {
        Self { driver }
    }

    /// The REST driver.
    pub fn driver(&self) -> &RestDriver<E> {
        &self.driver
    }
}

/// The script, with the input as base64 in the script, and the status as the
/// last line. The command runs in a subshell, so that `exit` in it does not
/// stop the status line.
#[must_use]
pub fn script(command: &str, input: Option<&[u8]>) -> String {
    let command = match input {
        None => command.to_owned(),
        Some(input) => {
            let input = base64::engine::general_purpose::STANDARD.encode(input);
            format!("printf %s '{input}' | base64 -d | {command}")
        }
    };
    format!("( {command} ) 2>&1; printf '\\n{TRAILER}%s\\n' \"$?\"")
}

/// The script with the escapes of the double quotes of the utility.
#[must_use]
pub fn quoted(script: &str) -> String {
    script.replace('\\', r"\\").replace('"', r#"\""#)
}

/// The arguments of the utility, with the script in its double quotes.
fn arguments(script: &str) -> String {
    format!("-c \"{}\"", quoted(script))
}

/// Separates the output from the status. Without the status, the reply is
/// incomplete and the command possibly ran.
///
/// # Errors
/// `unavailable` with the delivery `maybe-delivered` when the status is
/// missing.
pub fn finished(result: &str) -> Result<(String, i32), Problem> {
    let incomplete = || {
        Problem::new(
            Class::Unavailable,
            "bigip.transport.shell-over-rest",
            "the reply has no exit status, so it is incomplete",
        )
        .delivered(Delivery::MaybeDelivered)
    };
    let (output, status) = result
        .rsplit_once(&format!("\n{TRAILER}"))
        .ok_or_else(incomplete)?;
    let status = status.trim_end().parse().map_err(|_| incomplete())?;
    Ok((output.to_owned(), status))
}

fn refused(message: &str) -> Problem {
    Problem::new(
        Class::Unsupported,
        "bigip.transport.shell-over-rest",
        message,
    )
}

impl<E: HttpExchange> ShellCarrier for ShellOverRest<E> {
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        if request.secret {
            return Err(refused(
                "the input has a secret, which the process list of the device would show; use SSH",
            ));
        }
        let script = script(&request.command, request.input.as_deref());
        if script.len() > MAX_SCRIPT {
            return Err(refused(
                "the script is too large for the REST utility; use SSH",
            ));
        }
        // The shell carrier does not classify the command, so it never
        // sends it again after possible delivery.
        let result = self
            .driver
            .bash(call, &arguments(&script), steps::COMMAND.class)?;
        let (stdout, exit) = finished(&result)?;
        Ok(ShellReply {
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
            exit: Some(exit),
        })
    }
}
/// tmsh in the shell: the exec form as `tmsh -q -c`, and the input form as
/// the input of `tmsh -q`. The shell joins the error output, so a warning line
/// is in the output.
impl<E: HttpExchange> TmshCarrier for ShellOverRest<E> {
    fn protects_replies(&self) -> bool {
        self.driver.exchange().protects_secrets()
    }

    fn run(&self, call: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let shell = match (&request.command, &request.input) {
            (Some(command), _) => ShellRequest::new(format!("tmsh -q -c {}", shell_quote(command))),
            (None, Some(input)) => ShellRequest::new("tmsh -q").input(input.as_bytes()),
            (None, None) => {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.transport.shell-over-rest",
                    "the request has no command and no input",
                ));
            }
        };
        let shell = ShellRequest {
            secret: request.secret,
            ..shell
        };
        let reply = ShellCarrier::run(self, call, &shell)?;
        Ok(TmshReply {
            stdout: String::from_utf8_lossy(&reply.stdout).into_owned(),
            stderr: String::new(),
            exit: reply.exit,
        })
    }
}

impl<E: HttpExchange> TmshReadCarrier for ShellOverRest<E> {
    fn read_tmsh(&self, call: &Call, shell_command: &str, _: &str) -> Result<TmshReply, Problem> {
        let reply = ShellCarrier::run(self, call, &ShellRequest::new(shell_command))?;
        Ok(TmshReply {
            stdout: String::from_utf8_lossy(&reply.stdout).into_owned(),
            stderr: String::new(),
            exit: reply.exit,
        })
    }
}

fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use bigip_transport::{HttpReply, HttpRequest};
    use serde_json::{Value, json};

    use super::*;

    /// Runs the script of the request with the local `bash`, as the device
    /// would, and gives the reply of the endpoint.
    #[derive(Default)]
    struct LocalBash(Mutex<Vec<String>>);

    impl HttpExchange for LocalBash {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let arguments = body["utilCmdArgs"].as_str().unwrap().to_owned();
            self.0.lock().unwrap().push(arguments.clone());
            // The device reads the double quotes as a shell would.
            let script = arguments
                .strip_prefix("-c \"")
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap()
                .replace(r#"\""#, "\"")
                .replace(r"\\", "\\");
            let output = std::process::Command::new("bash")
                .args(["-c", &script])
                .output()
                .unwrap();
            let result = String::from_utf8(output.stdout).unwrap();
            Ok(HttpReply {
                status: 200,
                headers: vec![],
                body: json!({"kind": "tm:util:bash:runstate", "command": "run", "commandResult": result})
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    fn carrier() -> ShellOverRest<LocalBash> {
        ShellOverRest::new(RestDriver::new(LocalBash::default()))
    }

    #[test]
    fn the_status_and_the_input_come_through_the_endpoint() {
        let shell = carrier();
        let call = Call::new();
        let reply =
            ShellCarrier::run(&shell, &call, &ShellRequest::new("echo \"a b\"; exit 3")).unwrap();
        assert_eq!(
            (reply.stdout.as_slice(), reply.exit),
            (&b"a b\n"[..], Some(3))
        );
        let reply = ShellCarrier::run(
            &shell,
            &call,
            &ShellRequest::new("tr a-z A-Z").input("it's \"quoted\"\n"),
        )
        .unwrap();
        assert_eq!(reply.stdout, b"IT'S \"QUOTED\"\n");
        assert_eq!(reply.exit, Some(0));
    }

    #[test]
    fn a_secret_and_a_large_script_are_not_sent() {
        let shell = carrier();
        let call = Call::new();
        let secret = ShellRequest::new("cat").input("password").secret();
        let problem = ShellCarrier::run(&shell, &call, &secret).unwrap_err();
        assert_eq!(
            (problem.class, problem.delivery),
            (Class::Unsupported, Delivery::NotSent)
        );
        let large = ShellRequest::new("cat").input(vec![b'a'; MAX_SCRIPT]);
        assert!(ShellCarrier::run(&shell, &call, &large).is_err());
        // The endpoint puts the input in the command line of the device.
        assert!(!shell.protects_input());
        assert!(shell.driver().exchange().0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_reply_without_the_status_is_in_doubt() {
        let problem = finished("partial output").unwrap_err();
        assert_eq!(problem.delivery, Delivery::MaybeDelivered);
        assert_eq!(
            finished("out\n__bigip_shell_status=0\n").unwrap(),
            ("out".into(), 0)
        );
    }

    #[test]
    fn tmsh_goes_to_tmsh_in_the_shell() {
        let shell = carrier();
        let request = TmshRequest {
            command: Some("list ltm pool 'x'".into()),
            input: None,
            secret: false,
        };
        // The local host has no tmsh, so only the command line is checked.
        let _ = TmshCarrier::run(&shell, &Call::new(), &request);
        let sent = shell.driver().exchange().0.lock().unwrap().clone();
        assert!(
            sent[0].starts_with(r#"-c "( tmsh -q -c 'list ltm pool '\\''x'\\'''"#),
            "{}",
            sent[0]
        );
    }
}

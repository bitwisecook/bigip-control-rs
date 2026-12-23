// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Messages about tmsh: a read of any component, and a change of the device.

use std::{collections::BTreeMap, fmt, sync::Arc, time::Duration};

use bigip_control::{
    Call, Class, Delivery, DeviceIdentity, Problem, Report, RetryClass,
    driver::rest::RestDriver,
    driver::tmsh::{
        change::{Change, ChangeError, ChangeTransport, Command, Mode, Verb, Writer},
        native_error,
        query::{Argument, Output, Query},
    },
    secret::{ResolverError, SecretLookup, SecretToken, SecretValue},
    transport::{
        HttpExchange, ShellCarrier, ShellReply, ShellRequest, TmshReply,
        shell_over_rest::ShellOverRest,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Code, Failure, adaptor::operations::rest_read_failure, refused_input};

/// The time is not more than zero, or it is too long.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("a timeout must be more than zero seconds and finite")]
pub struct TimeoutError;

/// Returns the time for a number of seconds from a host language.
///
/// # Errors
/// Returns an error if the number is not more than zero, or is too large.
pub fn timeout_from_seconds(seconds: f64) -> Result<Duration, TimeoutError> {
    Duration::try_from_secs_f64(seconds)
        .ok()
        .filter(|timeout| !timeout.is_zero())
        .ok_or(TimeoutError)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    query: Query,
}

pub(crate) fn read_message(input: Value, transport: impl HttpExchange) -> Result<Value, Failure> {
    let ReadInput { query } = serde_json::from_value(input)?;
    Ok(output(&query_shell(transport, &query)?))
}

fn query_shell(wire: impl HttpExchange, query: &Query) -> Result<Output, Failure> {
    let call = Call::new();
    let driver = RestDriver::new(wire);
    let identity = driver
        .appliance_identity(&call)
        .map_err(rest_read_failure)?;
    let carrier = ShellOverRest::new(driver);
    let output = query.run(&call, &carrier).map_err(read_failure)?;
    carrier
        .driver()
        .verify_appliance(&call, &identity, "tmsh query")
        .map_err(rest_read_failure)?;
    Ok(output)
}

pub(crate) fn describe_read_failure(mut problem: Problem) -> Problem {
    if problem.code == "bigip.tmsh.error"
        && let Some(message) = problem.native.text.as_deref()
    {
        problem.message = format!("tmsh refused the command: {message}");
    }
    problem
}

pub(crate) fn read_failure(problem: Problem) -> Failure {
    rest_read_failure(describe_read_failure(problem))
}

/// Returns the output with the settings of each object, because only Rust can
/// separate them.
fn output(output: &Output) -> Value {
    let entries = output.entries.as_ref().map(|entries| {
        entries
            .iter()
            .map(|entry| {
                let settings: Vec<_> = entry.settings().collect();
                json!({
                    "header": entry.header, "name": entry.name, "body": entry.body,
                    "settings": settings,
                })
            })
            .collect::<Vec<_>>()
    });
    json!({
        "text": output.text, "warnings": output.warnings, "options": output.options,
        "entries": entries,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeInput {
    change: ChangeRequest,
    limit_seconds: Option<f64>,
    /// The values that the caller resolved for the tokens in the commands.
    #[serde(default)]
    secrets: Vec<ResolvedSecret>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum ChangeRequest {
    Run {
        command: Box<CommandInput>,
    },
    Transaction {
        commands: Vec<CommandInput>,
        mode: Mode,
    },
    Merge {
        configuration: String,
        mode: Mode,
    },
}

/// A [`Command`]. `query` and `file` are only for the verb `save-to-file`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandInput {
    verb: String,
    component: Option<String>,
    name: Option<String>,
    pattern: Option<String>,
    #[serde(default)]
    arguments: Vec<Argument>,
    query: Option<Query>,
    file: Option<String>,
}

impl TryFrom<CommandInput> for Command {
    type Error = Failure;

    fn try_from(input: CommandInput) -> Result<Self, Failure> {
        let CommandInput {
            verb,
            component,
            name,
            pattern,
            arguments,
            query,
            file,
        } = input;
        let mut command = match (verb.as_str(), component, query, file) {
            ("reboot", None, None, None) => Self::reboot(),
            ("shutdown", None, None, None) => Self::shutdown(),
            ("save-to-file", None, Some(query), Some(file)) => Self::to_file(query, file),
            (_, Some(component), None, None) => {
                let verb: Verb = serde_json::from_value(json!(verb))
                    .map_err(|_| Failure::invalid(format!("{verb:?} is not a tmsh verb")))?;
                Self::new(verb, component.parse().map_err(refused_input)?)
            }
            _ => {
                return Err(Failure::invalid(
                    "a tmsh command needs a component, but reboot and shutdown have none, \
                     and save-to-file has a query and a file",
                ));
            }
        };
        if name.is_some() && pattern.is_some() {
            return Err(Failure::invalid(
                "a tmsh command has a name or a pattern, not the two",
            ));
        }
        if let Some(name) = name {
            command = command.named(name);
        }
        if let Some(pattern) = pattern {
            command = command.matching(pattern);
        }
        Ok(arguments.into_iter().fold(command, Self::argument))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolvedSecret {
    token: SecretToken,
    value: String,
}

/// Returns a resolver that has only these values.
fn resolver(
    secrets: Vec<ResolvedSecret>,
) -> impl Fn(&SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
    let key = |lookup: &SecretLookup| {
        let SecretLookup {
            source,
            location,
            version,
            ..
        } = lookup;
        (source.clone(), location.clone(), version.clone())
    };
    let values: BTreeMap<_, SecretValue> = secrets
        .into_iter()
        .map(|secret| (key(&SecretLookup::from(&secret.token)), secret.value.into()))
        .collect();
    move |lookup| {
        Ok(values
            .get(&key(lookup))
            .map(|value| value.reveal().to_vec().into()))
    }
}

/// Changes a device through the shell of a REST transport.
pub(crate) fn change_message(
    input: Value,
    transport: impl HttpExchange + 'static,
) -> Result<Value, Failure> {
    // An error from serde can repeat a value, so this error has no cause.
    let input: ChangeInput = serde_json::from_value(input)
        .map_err(|_| Failure::invalid("the input of tmsh_change is not correct"))?;
    let request = input.into_request()?;
    request.send(RestWriter::over(transport)?)
}

/// A change that has the correct form, and is not for a device yet.
struct Request {
    change: Checked,
    limit: Option<Duration>,
    secrets: Vec<ResolvedSecret>,
}

enum Checked {
    Run(Command),
    Transaction(Vec<Command>, Mode),
    Merge(String, Mode),
}

impl ChangeInput {
    fn into_request(self) -> Result<Request, Failure> {
        Ok(Request {
            change: match self.change {
                ChangeRequest::Run { command } => Checked::Run((*command).try_into()?),
                ChangeRequest::Transaction { commands, mode } => Checked::Transaction(
                    commands
                        .into_iter()
                        .map(Command::try_from)
                        .collect::<Result<_, _>>()?,
                    mode,
                ),
                ChangeRequest::Merge {
                    configuration,
                    mode,
                } => Checked::Merge(configuration, mode),
            },
            limit: self
                .limit_seconds
                .map(timeout_from_seconds)
                .transpose()
                .map_err(refused_input)?,
            secrets: self.secrets,
        })
    }
}

impl Request {
    fn send(self, transport: impl ChangeTransport) -> Result<Value, Failure> {
        let mut writer = Writer::new(transport);
        if !self.secrets.is_empty() {
            writer = writer.with_secrets(resolver(self.secrets));
        }
        if let Some(limit) = self.limit {
            writer = writer.within(limit);
        }
        let output = match self.change {
            Checked::Run(command) => writer.run(&command),
            Checked::Transaction(commands, mode) => {
                writer.transaction(&commands, mode).map(|()| String::new())
            }
            Checked::Merge(configuration, mode) => {
                writer.merge(&configuration, mode).map(|()| String::new())
            }
        };
        match output {
            Ok(output) => Ok(json!({"output": output})),
            Err(error) => Err(change_failure(&error)),
        }
    }
}

#[cfg(feature = "ssh")]
pub(crate) fn over_ssh(
    operation: &str,
    input: Value,
    writer: &SshWriter,
) -> Result<Value, Failure> {
    match operation {
        "tmsh_read" => {
            let ReadInput { query } = serde_json::from_value(input)?;
            Ok(output(&writer.read(&query).map_err(rest_read_failure)?))
        }
        "tmsh_change" => {
            let input: ChangeInput = serde_json::from_value(input)
                .map_err(|_| Failure::invalid("the input of tmsh_change is not correct"))?;
            input.into_request()?.send(writer)
        }
        _ => Err(Failure::invalid(format!(
            "{operation} is not a raw tmsh operation"
        ))),
    }
}

/// A raw tmsh writer over the REST utility, bound to the appliance it opened.
pub struct RestWriter {
    carrier: ShellOverRest<Arc<dyn HttpExchange>>,
    identity: DeviceIdentity,
}

impl fmt::Debug for RestWriter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("RestWriter").finish_non_exhaustive()
    }
}

impl RestWriter {
    /// Opens a writer on a caller's HTTP transport.
    ///
    /// # Errors
    /// The caller's exchange or the appliance identity failed.
    pub fn over(transport: impl HttpExchange + 'static) -> Result<Self, Problem> {
        let wire: Arc<dyn HttpExchange> = Arc::new(transport);
        let driver = RestDriver::new(wire);
        let identity = driver.appliance_identity(&Call::new())?;
        Ok(Self {
            carrier: ShellOverRest::new(driver),
            identity,
        })
    }

    /// Runs a typed read over the writer's carrier.
    ///
    /// # Errors
    /// The appliance identity, query, or response validation failed.
    pub fn read(&self, query: &Query) -> Result<Output, Problem> {
        let call = Call::new();
        let driver = self.carrier.driver();
        driver.verify_appliance(&call, &self.identity, "tmsh query")?;
        let output = query
            .run(&call, &self.carrier)
            .map_err(describe_read_failure)?;
        driver.verify_appliance(&call, &self.identity, "tmsh query")?;
        Ok(output)
    }
}

impl ChangeTransport for RestWriter {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        let call = Call::within(change.limit());
        let target = change.to_string();
        let request = ShellRequest {
            command: change.shell_command().to_owned(),
            input: change.input().map(|input| input.as_bytes().to_vec()),
            secret: change.has_secret(),
        };
        // Unsupported input is checked locally by the carrier. Verify the
        // peer before asking it to run any accepted command.
        if !request.secret {
            self.carrier
                .driver()
                .verify_appliance(&call, &self.identity, &target)
                .map_err(|problem| change.not_sent(problem))?;
        }
        change_reply(change, self.carrier.run(&call, &request))
    }
}

/// Sorts the reply to a change. Without an exit status, the device possibly made the change.
fn change_reply(
    change: &Change,
    reply: Result<ShellReply, Problem>,
) -> Result<String, ChangeError> {
    let reply = reply.and_then(ShellReply::finished).map_err(|problem| {
        match (problem.delivery, problem.class, problem.native.status) {
            (Delivery::NotSent, Class::Unsupported, _) => change.not_sent(Problem::new(
                Class::Invalid,
                "bigip.tmsh.error",
                problem.message.replace("use SSH", "Use SSH"),
            )),
            (Delivery::NotSent, _, _) => change.not_sent(problem),
            (_, _, Some(400..=499)) => change.refused(problem.to_string()),
            _ => change.uncertain(problem),
        }
    })?;
    let output = String::from_utf8_lossy(&reply.stdout);
    if reply.exit == Some(0) {
        Ok(output.into_owned())
    } else {
        Err(change.refused(output.trim().chars().take(512).collect::<String>()))
    }
}

#[cfg(feature = "ssh")]
#[path = "tmsh_ssh.rs"]
mod ssh;
#[cfg(feature = "ssh")]
pub use ssh::SshWriter;

/// Returns the failure of a change. Its detail tells how far the change came.
#[must_use]
pub fn change_failure(error: &ChangeError) -> Failure {
    let code = match error {
        ChangeError::NotSent { reason, .. }
            if matches!(reason.class, Class::Invalid | Class::MissingInput) =>
        {
            Code::InvalidRequest
        }
        ChangeError::NotSent { reason, .. } | ChangeError::Uncertain { reason, .. } => {
            Failure::from((**reason).clone()).code
        }
        _ => Code::DriverError,
    };
    let message = Report::new(error).to_string();
    // The record must say how far the change came, because a program sends again by it.
    let mut problem = match error {
        ChangeError::NotSent { reason, .. } | ChangeError::Uncertain { reason, .. } => {
            (**reason).clone()
        }
        ChangeError::Refused { message, .. } => {
            let reply = TmshReply {
                stdout: message.clone(),
                ..TmshReply::default()
            };
            native_error(&reply, RetryClass::Once)
        }
        _ => Problem::new(Class::Internal, "bigip.tmsh.error", message.as_str()),
    };
    problem.message.clone_from(&message);
    Failure::new(code, message)
        .with_error(&problem.delivered(error.delivery()).into())
        .with_detail(json!({"tmsh": {"delivery": error.delivery().as_str()}}))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use bigip_control::transport::{HttpReply, HttpRequest};

    use super::*;
    use crate::{adaptor::session::Session, invoke_value_over};

    /// A device that keeps each tmsh command, and gives one answer to all.
    #[derive(Clone)]
    struct Device {
        commands: Arc<Mutex<Vec<String>>>,
        answer: &'static str,
    }

    impl Device {
        fn new(answer: &'static str) -> Self {
            Self {
                commands: Arc::default(),
                answer,
            }
        }

        fn last(&self) -> String {
            self.commands.lock().unwrap().last().cloned().unwrap()
        }
    }

    impl HttpExchange for Device {
        fn exchange(&self, _: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
            let body = match request.path.as_str() {
                "/mgmt/tm/sys/version" => {
                    json!({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
                    }}}}})
                }
                "/mgmt/tm/cm/device" => {
                    json!({"items": [{"selfDevice": true, "machineId": "lab"}]})
                }
                "/mgmt/tm/util/bash" => {
                    let body: Value = serde_json::from_slice(&request.body).unwrap();
                    let command = body["utilCmdArgs"].as_str().unwrap().to_owned();
                    self.commands.lock().unwrap().push(command);
                    json!({
                        "kind": "tm:util:bash:runstate", "command": "run",
                        "commandResult": self.answer,
                    })
                }
                path => panic!("unexpected request for {path}"),
            };
            Ok(reply(body.to_string().into_bytes()))
        }
    }

    fn reply(body: Vec<u8>) -> HttpReply {
        HttpReply {
            status: 200,
            headers: vec![],
            body,
        }
    }

    const POOL: &str = "ltm pool web {\n    load-balancing-mode round-robin\n    \
                        members none\n}\n\n__bigip_shell_status=0\n";
    const DONE: &str = "\n__bigip_shell_status=0\n";

    fn run(command: &Value) -> Value {
        json!({"change": {"action": "run", "command": command}})
    }

    #[test]
    fn a_read_gives_each_object_with_its_settings() {
        let device = Device::new(POOL);
        let query = json!({"action": "list", "component": "ltm pool", "name": "/Common/web"});
        let output =
            invoke_value_over("tmsh_read", json!({"query": query}), device.clone()).unwrap();
        assert!(
            device
                .last()
                .contains("tmsh -q list ltm pool /Common/web all-properties")
        );
        assert_eq!(output["options"], json!(["all-properties"]));
        let entry = &output["entries"][0];
        assert_eq!(entry["name"], "/Common/web");
        assert_eq!(
            entry["settings"],
            json!([["load-balancing-mode", "round-robin"], ["members", "none"]])
        );
    }

    #[test]
    fn a_binding_session_discards_tmsh_output_if_its_peer_changes_during_the_read() {
        struct MovingPeer {
            device: Device,
            members: AtomicUsize,
        }

        impl HttpExchange for MovingPeer {
            fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
                if request.path.as_str() == "/mgmt/tm/cm/device"
                    && self.members.fetch_add(1, Ordering::Relaxed) == 2
                {
                    let body = br#"{"items":[{"selfDevice":true,"machineId":"other"}]}"#;
                    return Ok(reply(body.to_vec()));
                }
                self.device.exchange(call, request)
            }
        }

        let session = Session::over(MovingPeer {
            device: Device::new(POOL),
            members: AtomicUsize::new(0),
        })
        .unwrap();
        let query = serde_json::from_value(json!({
            "action": "list", "component": "ltm pool", "name": "/Common/web"
        }))
        .unwrap();
        let error = session.read_tmsh(&query).unwrap_err();
        assert_eq!(Code::from(&error), Code::WrongDevice);
    }

    #[test]
    fn each_kind_of_change_has_a_message() {
        let query = json!({"action": "show", "component": "sys connection"});
        let pool = json!({"verb": "delete", "component": "ltm pool", "name": "/Common/web"});
        for (input, sent) in [
            (
                run(&json!({
                    "verb": "modify", "component": "ltm pool", "name": "/Common/web",
                    "arguments": ["members", "add", ["192.0.2.1:80"]],
                })),
                "tmsh -q modify ltm pool /Common/web members add '{' 192.0.2.1:80 '}'",
            ),
            (
                run(
                    &json!({"verb": "mv", "component": "ltm pool", "name": "/Common/a", "arguments": ["b"]}),
                ),
                "tmsh -q mv ltm pool /Common/a b",
            ),
            (run(&json!({"verb": "reboot"})), "tmsh -q reboot"),
            (run(&json!({"verb": "shutdown"})), "tmsh -q shutdown"),
            (
                run(&json!({"verb": "save-to-file", "query": query, "file": "connections"})),
                "save-to-file connections",
            ),
            (
                run(&json!({"verb": "delete", "component": "ltm pool", "pattern": "/Common/web*"})),
                "cd /Common; delete ltm pool",
            ),
            (
                json!({"change": {"action": "transaction", "commands": [pool], "mode": "validate"}}),
                "base64 -d | ({ e=$(tmsh -q",
            ),
            (
                json!({
                    "change": {"action": "merge", "configuration": "ltm pool a { }", "mode": "apply"},
                    "limit_seconds": 90,
                }),
                // The base64 of "load sys config merge from-terminal\n".
                "'bG9hZCBzeXMgY29uZmlnIG1lcmdlIGZyb20tdGVybWluYWwK",
            ),
        ] {
            let device = Device::new(DONE);
            let output = invoke_value_over("tmsh_change", input, device.clone()).unwrap();
            assert_eq!(output, json!({"output": ""}));
            assert!(device.last().contains(sent), "{}", device.last());
        }
    }

    #[test]
    fn a_failure_tells_how_far_the_change_came() {
        let save = run(&json!({"verb": "save", "component": "sys config"}));
        for (answer, delivery, class) in [
            ("01: no\n\n__bigip_shell_status=1\n", "answered", "refused"),
            ("half an answer", "maybe-delivered", "unavailable"),
        ] {
            let error =
                invoke_value_over("tmsh_change", save.clone(), Device::new(answer)).unwrap_err();
            assert_eq!(error.code, Code::DriverError);
            assert_eq!(error.record()["class"], class);
            assert_eq!(error.record()["delivery"], delivery);
            assert_eq!(error.record()["retryable"], false);
            assert_eq!(error.detail.unwrap()["tmsh"]["delivery"], delivery);
        }
        let all = run(&json!({"verb": "delete", "component": "ltm pool", "name": "all"}));
        let error = invoke_value_over("tmsh_change", all, Device::new(DONE)).unwrap_err();
        assert_eq!(error.code, Code::InvalidRequest);
        assert_eq!(error.detail.unwrap()["tmsh"]["delivery"], "not-sent");
    }

    #[test]
    fn a_reply_without_an_exit_status_leaves_the_change_uncertain() {
        struct Reply(Option<i32>);

        impl ChangeTransport for Reply {
            fn apply(&self, change: &Change) -> Result<String, ChangeError> {
                let reply = ShellReply {
                    stdout: b"half an answer".to_vec(),
                    stderr: vec![],
                    exit: self.0,
                };
                change_reply(change, Ok(reply))
            }
        }

        for (exit, delivery) in [(Some(1), "answered"), (None, "maybe-delivered")] {
            let error = Writer::new(Reply(exit))
                .run(&Command::reboot())
                .unwrap_err();
            assert_eq!(change_failure(&error).record()["delivery"], delivery);
        }
    }

    #[test]
    fn a_refused_input_does_not_repeat_a_secret() {
        let probe = |arguments: Value| {
            json!({
                "verb": "modify", "component": "ltm monitor http", "name": "/Common/p",
                "arguments": arguments,
            })
        };
        let mut resolved = run(&probe(json!(["password", {"secret": "probe"}])));
        resolved["secrets"] = json!([{"token": {"secret": "probe"}, "value": "hunter2"}]);
        for (input, reason) in [
            (resolved, "Use SSH"),
            (
                run(&probe(json!(["password", {"secret": "probe"}]))),
                "probe",
            ),
            (
                run(&probe(json!(["password", {"hunter2": 1}]))),
                "not correct",
            ),
            (
                run(&json!({"verb": "erase", "component": "ltm pool"})),
                "\"erase\" is not a tmsh verb",
            ),
            (run(&json!({"verb": "create"})), "needs a component"),
            (
                run(
                    &json!({"verb": "delete", "component": "ltm pool", "name": "a", "pattern": "a*"}),
                ),
                "not the two",
            ),
        ] {
            let device = Device::new(DONE);
            let error = invoke_value_over("tmsh_change", input, device.clone()).unwrap_err();
            assert!(device.commands.lock().unwrap().is_empty());
            assert_eq!(error.code, Code::InvalidRequest, "{error}");
            assert!(error.message.contains(reason), "{error}");
            assert!(!error.message.contains("hunter2"), "{error}");
        }
    }

    #[test]
    fn a_limit_is_more_than_zero_and_finite() {
        assert_eq!(timeout_from_seconds(0.5), Ok(Duration::from_millis(500)));
        for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert_eq!(timeout_from_seconds(seconds), Err(TimeoutError));
        }
    }
}

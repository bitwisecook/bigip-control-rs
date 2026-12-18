// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![expect(
    deprecated,
    reason = "the deprecated typed writes stay for one minor version, for their callers"
)]
//! Messages about tmsh: a read of any component, and a change of the device.

use std::collections::BTreeMap;

use bigip_control::{
    Report,
    api::Api,
    appliance::Appliance,
    managed::{
        ReadConnection, ReadError, timeout_from_seconds,
        tmsh::{
            Argument, ChangeError, ChangeTransport, Command, Mode, Output, Query, Verb, Writer,
        },
    },
    secret::{ResolverError, SecretLookup, SecretToken, SecretValue},
    transport::Transport,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Code, Failure, adaptor::source::Source, refused_input};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    query: Query,
}

pub(crate) fn read_message(input: Value, source: impl Source) -> Result<Value, Failure> {
    let ReadInput { query } = serde_json::from_value(input)?;
    Ok(output(&source.open()?.tmsh(&query)?))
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

/// Changes a device over a connection of its own, because a read session cannot
/// write.
pub(crate) fn change_message(input: Value, source: impl Source) -> Result<Value, Failure> {
    // An error from serde can repeat a value, so this error has no cause.
    let input: ChangeInput = serde_json::from_value(input)
        .map_err(|_| Failure::invalid("the input of tmsh_change is not correct"))?;
    source.change(input.into_request()?)
}

/// A change that has the correct form, and is not for a device yet.
pub(crate) struct Request {
    change: Checked,
    limit: Option<std::time::Duration>,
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

    pub(crate) fn over(self, transport: impl Transport) -> Result<Value, Failure> {
        let device = Appliance::connect(Api::new(transport)).map_err(ReadError::from)?;
        self.send(device)
    }

    pub(crate) fn through(self, connection: ReadConnection) -> Result<Value, Failure> {
        match connection {
            ReadConnection::Rest(connection) => self.send(connection.connect_for_writes()?),
            ReadConnection::Archive(_) => Err(Failure::invalid("an archive cannot be changed")),
            #[cfg(feature = "ssh")]
            ReadConnection::Ssh(connection) => self.send(connection),
            // Another package can enable SSH for the driver and not for this one.
            #[cfg(not(feature = "ssh"))]
            #[expect(
                unreachable_patterns,
                reason = "the driver has SSH only with its feature"
            )]
            _ => Err(Failure::invalid("this build cannot write over SSH")),
        }
    }
}

/// Returns the failure of a change. Its detail tells how far the change came.
#[must_use]
pub fn change_failure(error: &ChangeError) -> Failure {
    let code = match error {
        ChangeError::NotSent { reason, .. } if matches!(**reason, ReadError::Invalid { .. }) => {
            Code::InvalidRequest
        }
        ChangeError::NotSent { reason, .. } | ChangeError::Uncertain { reason, .. } => {
            Code::from(&**reason)
        }
        _ => Code::DriverError,
    };
    Failure::new(code, Report::new(error).to_string())
        .with_detail(json!({"tmsh": {"delivery": error.delivery().as_str()}}))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use bigip_control::{
        http::{Request, Response},
        transport::Error,
    };

    use super::*;
    use crate::{invoke_value, invoke_value_over};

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

    impl Transport for Device {
        fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error> {
            let body = match request.uri().path() {
                "/mgmt/tm/sys/version" => {
                    json!({"entries": {"version": {"nestedStats": {"entries": {
                        "Version": {"description": "21.1.0.4"}, "Build": {"description": "0.0.3"},
                    }}}}})
                }
                "/mgmt/tm/cm/device" => {
                    json!({"items": [{"selfDevice": true, "machineId": "lab"}]})
                }
                "/mgmt/tm/util/bash" => {
                    let body: Value = serde_json::from_slice(request.body()).unwrap();
                    let command = body["utilCmdArgs"].as_str().unwrap().to_owned();
                    self.commands.lock().unwrap().push(command);
                    json!({
                        "kind": "tm:util:bash:runstate", "command": "run",
                        "commandResult": self.answer,
                    })
                }
                path => panic!("unexpected request for {path}"),
            };
            Ok(Response::new(body.to_string().into_bytes()))
        }
    }

    const POOL: &str = "ltm pool web {\n    load-balancing-mode round-robin\n    \
                        members none\n}\n\n__tcl_lsp_tmsh_status=ok\n";
    const DONE: &str = "\n__tcl_lsp_tmsh_status=ok\n";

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
        for (answer, delivery) in [
            ("01: no\n\n__tcl_lsp_tmsh_status=failed\n", "Answered"),
            ("half an answer", "MaybeDelivered"),
        ] {
            let error =
                invoke_value_over("tmsh_change", save.clone(), Device::new(answer)).unwrap_err();
            assert_eq!(error.code, Code::DriverError);
            assert_eq!(error.detail.unwrap()["tmsh"]["delivery"], delivery);
        }
        let all = run(&json!({"verb": "delete", "component": "ltm pool", "name": "all"}));
        let error = invoke_value_over("tmsh_change", all, Device::new(DONE)).unwrap_err();
        assert_eq!(error.code, Code::InvalidRequest);
        assert_eq!(error.detail.unwrap()["tmsh"]["delivery"], "NotSent");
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
            let error = invoke_value_over("tmsh_change", input, Device::new(DONE)).unwrap_err();
            assert_eq!(error.code, Code::InvalidRequest, "{error}");
            assert!(error.message.contains(reason), "{error}");
            assert!(!error.message.contains("hunter2"), "{error}");
        }
    }

    #[test]
    fn an_archive_has_no_tmsh() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/checkout.scf");
        let driver = json!({"kind": "archive", "path": path, "format": "scf"});
        let query = json!({"action": "list", "component": "ltm pool"});
        let read = invoke_value("tmsh_read", json!({"driver": driver, "query": query}));
        assert!(
            read.unwrap_err()
                .message
                .contains("a connection to a device")
        );
        let mut change = run(&json!({"verb": "save", "component": "sys config"}));
        change["driver"] = driver;
        let change = invoke_value("tmsh_change", change).unwrap_err();
        assert!(change.message.contains("cannot be changed"));
    }
}

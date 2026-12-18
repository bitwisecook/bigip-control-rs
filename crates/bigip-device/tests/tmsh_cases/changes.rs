// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![expect(
    deprecated,
    reason = "the deprecated typed writes stay for one minor version, for their callers"
)]
use std::{cell::RefCell, error::Error as _, time::Duration};

use bigip_device::{
    api::Api,
    managed::{
        ReadError, TmshList, TmshTransport,
        tmsh::{
            Argument, Change, ChangeError, ChangeTransport, Command, Component, Mode, Query, Verb,
            Writer,
        },
    },
    transport::{Authentication, Client, Delivery, Options},
};
use bigip_model::Report;
use serde_json::{Value, json};

use super::{BASH, Script, Step, answered, rest_output};
use crate::lost_response;

/// The shell command, the input, the input for tmsh, and the time limit.
type Sent = (String, Option<String>, Option<String>, Duration);

/// Keeps each change and confirms it.
#[derive(Default)]
struct Recorder(RefCell<Vec<Sent>>);

impl ChangeTransport for &Recorder {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        assert!(!format!("{change:?} {change}").contains("hunter2"));
        self.0.borrow_mut().push((
            change.shell_command().into(),
            change.input().map(Into::into),
            change.tmsh_input().map(Into::into),
            change.limit(),
        ));
        Ok("done".into())
    }
}

fn pool(verb: Verb) -> Command {
    Command::new(verb, "ltm pool".parse().unwrap()).named("/Tenant/web")
}

#[test]
fn a_command_has_one_form_for_a_shell_and_one_for_tmsh() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder).within(Duration::from_secs(90));
    let create = pool(Verb::Create)
        .argument("description")
        .argument("a; 'b' \"c\" \\ $(d)")
        .argument("members")
        .argument("add")
        .argument(Argument::block([
            Argument::from("192.0.2.1:80"),
            Argument::block(["ratio", "5"]),
        ]));
    assert_eq!(writer.run(&create).unwrap(), "done");
    let line_break = pool(Verb::Modify).argument("description").argument("a\nb");
    writer.run(&line_break).unwrap();
    writer
        .run(&Command::reboot().argument("slot").argument("2"))
        .unwrap();

    let sent = recorder.0.take();
    let (command, input, tmsh_input, limit) = &sent[0];
    assert_eq!(
        command,
        r#"tmsh -q create ltm pool /Tenant/web description '"a; '\''b'\'' \"c\" \\ $(d)"' members add '{' 192.0.2.1:80 '{' ratio 5 '}' '}'"#
    );
    assert_eq!(*input, None);
    assert_eq!(
        tmsh_input.as_deref(),
        Some(
            "create ltm pool /Tenant/web description \"a; 'b' \\\"c\\\" \\\\ $(d)\" members add { 192.0.2.1:80 { ratio 5 } }\n"
        )
    );
    assert_eq!(*limit, Duration::from_secs(90));
    // tmsh ends a command at the end of a line, thus a shell runs this one.
    let line = sent[1].2.as_deref().unwrap();
    assert!(line.starts_with("run util bash -c ") && line.lines().count() == 1);
    assert_eq!(sent[2].0, "tmsh -q reboot slot 2");
}

#[test]
fn a_transaction_is_one_input() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let commands = [pool(Verb::Create), pool(Verb::Delete)];
    writer.transaction(&commands, Mode::Validate).unwrap();
    writer.transaction(&commands, Mode::Apply).unwrap();
    let sent = recorder.0.take();
    let expected = |submit: &str| {
        Some(format!(
            "create cli transaction\ncreate ltm pool /Tenant/web\ndelete ltm pool /Tenant/web\n{submit}\n"
        ))
    };
    assert_eq!(sent[0].1, expected("submit cli transaction validate-only"));
    assert_eq!(sent[1].1, expected("submit cli transaction"));
    assert_eq!(sent[1].1, sent[1].2);

    // The switch publishes a draft that exists, and points the virtual server at it.
    let publish =
        Command::new(Verb::Publish, "ltm policy".parse().unwrap()).named("/Tenant/Drafts/route");
    let switch = Command::new(Verb::Modify, "ltm virtual".parse().unwrap())
        .named("/Tenant/vs")
        .argument("policies")
        .argument("replace-all-with")
        .argument(Argument::block(["/Tenant/route"]));
    writer.transaction(&[publish, switch], Mode::Apply).unwrap();
    assert_eq!(
        recorder.0.take()[0].1.as_deref(),
        Some(
            "create cli transaction\npublish ltm policy /Tenant/Drafts/route\nmodify ltm virtual /Tenant/vs policies replace-all-with { /Tenant/route }\nsubmit cli transaction\n"
        )
    );
    // Only the publish of an LTM policy is proved in a transaction.
    let swap = Command::new(Verb::Move, "ltm pool".parse().unwrap()).named("/Tenant/a");
    let other =
        Command::new(Verb::Publish, "sys application template".parse().unwrap()).named("/Tenant/t");
    let others = ["security firewall policy", "apm policy access-policy"].map(|component| {
        Command::new(Verb::Publish, component.parse().unwrap()).named("/Tenant/p")
    });
    for command in [swap, other].into_iter().chain(others) {
        let error = writer.transaction(&[command], Mode::Validate).unwrap_err();
        assert_eq!(reason(&error), "invalid transaction");
    }
    // The device refuses a create and a publish of one draft in one transaction.
    let draft =
        || Command::new(Verb::Create, "ltm policy".parse().unwrap()).named("/Tenant/Drafts/route");
    let publish =
        || Command::new(Verb::Publish, "ltm policy".parse().unwrap()).named("/Tenant/Drafts/route");
    for commands in [[draft(), publish()], [publish(), draft()]] {
        let error = writer.transaction(&commands, Mode::Apply).unwrap_err();
        assert_eq!(reason(&error), "invalid transaction");
        assert!(
            format!("{error:?}").contains("cannot create and publish one LTM policy"),
            "{error:?}"
        );
    }
    assert_eq!(recorder.0.take(), []);
    // In two transactions, the draft exists before the publish.
    writer.transaction(&[draft()], Mode::Apply).unwrap();
    writer.transaction(&[publish()], Mode::Apply).unwrap();
    assert_eq!(recorder.0.take().len(), 2);
}

/// Refuses each change, as the device refuses a unit.
struct Refuses;

impl ChangeTransport for Refuses {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        Err(change.refused("01070734:3: Configuration error: the policy is not valid"))
    }
}

#[test]
fn a_refused_unit_has_no_effect_on_each_path() {
    let publish =
        Command::new(Verb::Publish, "ltm policy".parse().unwrap()).named("/Tenant/Drafts/route");
    let error = Writer::new(Refuses)
        .transaction(std::slice::from_ref(&publish), Mode::Apply)
        .unwrap_err();
    assert_eq!(error.delivery(), Delivery::Answered);
    assert!(error.to_string().contains("01070734:3"), "{error}");

    let refused = rest_output("01070734:3: Configuration error\n\n__tcl_lsp_tmsh_status=failed\n")
        .sending(shell("{ printf %s 'Y3JlYXRlIGNsaSB0cmFuc2FjdGlvbgpwdWJsaXNoIGx0bSBwb2xpY3kgL1RlbmFudC9EcmFmdHMvcm91dGUKc3VibWl0IGNsaSB0cmFuc2FjdGlvbgo=' | base64 -d | ({ e=$(tmsh -q 2>&1 >&3 | grep -v '^\\\\[api-status-warning] '); } 3>&1; printf %s \\\"$e\\\" >&2; [ -z \\\"$e\\\" ]); }"));
    let script = Script::new([refused]);
    let error = Writer::new(Api::new(&script))
        .transaction(&[publish], Mode::Apply)
        .unwrap_err();
    assert_eq!(error.delivery(), Delivery::Answered);
    assert!(error.to_string().contains("01070734:3"), "{error}");
    assert_eq!(script.0.borrow().len(), 0, "the unit is sent one time");
}

#[test]
fn a_merge_checks_the_size_and_deletes_its_file() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let rule = "ltm pool /Tenant/web {\n    description \"a b\"\n}\n";
    writer.merge(rule, Mode::Validate).unwrap();
    writer.merge(&"a".repeat(200_000), Mode::Apply).unwrap();
    let sent = recorder.0.take();
    let (command, input, tmsh_input, _) = &sent[0];
    assert_eq!(input.as_deref(), Some(rule));
    assert!(command.contains(&format!("-eq {} ]", rule.len())));
    assert!(command.contains("merge file \"$f\" verify;") && command.contains("rm -f \"$f\""));
    let line = tmsh_input.as_deref().unwrap();
    assert!(line.starts_with("run util bash -c \"{ printf %s '") && line.lines().count() == 1);
    assert!(sent[1].0.contains("merge file \"$f\";"));
    assert_eq!(sent[1].2, None, "it does not fit in an argument");
}

/// A merge with a secret that the device has not encrypted goes only as the
/// standard input of a shell. Over REST and to a tmsh login shell, tmsh would
/// put it in the command of a shell, which the process list shows.
#[test]
fn a_merge_with_a_secret_is_only_in_the_input() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let stanzas = [
        "ltm monitor http /Tenant/probe {\n    password hunter2\n    username probe\n}\n",
        "ltm monitor http /Tenant/probe { username probe password \"hunter2 x\" }\n",
        "auth radius-server /Common/r {\n    secret hunter2\n    server 192.0.2.5\n}\n",
    ];
    for stanza in stanzas {
        writer.merge(stanza, Mode::Apply).unwrap();
    }
    for (command, input, tmsh_input, _) in recorder.0.take() {
        assert!(!command.contains("hunter2"));
        assert!(input.unwrap().contains("hunter2"));
        assert_eq!(tmsh_input, None, "a tmsh login shell refuses it");
    }

    // A value of the device and `none` are not secrets.
    let encrypted =
        "ltm monitor http /Tenant/probe {\n    password $M$ab$sealed\n    username none\n}\n";
    let none = "ltm monitor http /Tenant/probe { password none }\n";
    writer.merge(encrypted, Mode::Apply).unwrap();
    writer.merge(none, Mode::Apply).unwrap();
    assert!(
        recorder
            .0
            .take()
            .iter()
            .all(|(.., tmsh_input, _)| tmsh_input.is_some())
    );

    // Code, and text that the parser cannot read, can hold a secret that no
    // field name shows.
    let opaque = [
        "ltm rule /Tenant/r {\nwhen HTTP_REQUEST { HTTP::header insert X-Key hunter2 }\n}\n",
        "ltm pool /Tenant/web {\n    members {\n",
    ];
    for text in opaque {
        writer.merge(text, Mode::Apply).unwrap();
    }
    assert!(
        recorder
            .0
            .take()
            .iter()
            .all(|(.., tmsh_input, _)| tmsh_input.is_none())
    );

    let script = Script::new([]);
    let rest = Writer::new(Api::new(&script));
    for text in [stanzas[0], opaque[0]] {
        let error = rest.merge(text, Mode::Apply).unwrap_err();
        assert_eq!(error.delivery(), Delivery::NotSent);
    }

    let error = Writer::new(Echo)
        .merge(stanzas[1], Mode::Apply)
        .unwrap_err();
    let message = Report::new(&error).to_string();
    assert!(!message.contains("hunter2"), "{message}");
}

fn user() -> Command {
    Command::new(Verb::Modify, "auth user".parse().unwrap()).named("reader")
}

fn connections() -> Component {
    "sys connection".parse().unwrap()
}

fn reason(error: &ChangeError) -> String {
    error.source().expect("a reason").to_string()
}

#[test]
fn an_unsafe_change_is_not_sent() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    for command in [
        pool(Verb::Delete).named("/Tenant/*"),
        pool(Verb::Delete).named("all"),
        pool(Verb::Delete).named(""),
        pool(Verb::Modify).argument("a\0b"),
        user().argument("password").argument("hunter2\n"),
        pool(Verb::Delete).matching(""),
        pool(Verb::Delete).matching("/*/web"),
        user().argument("prompt-for-password"),
        pool(Verb::Install).argument("from-editor"),
        pool(Verb::Delete).matching("/Tenant/web; delete ltm rule a*"),
        user()
            .argument("password")
            .argument("hunter2")
            .matching("/Common/r*"),
        Command::new(Verb::Delete, Component::root()),
        Command::to_file(Query::help(connections()), "x"),
        Command::to_file(Query::show(connections()), "/var/tmp/x"),
    ] {
        let error = writer.run(&command).unwrap_err();
        assert_eq!(error.delivery(), Delivery::NotSent);
        assert!(!format!("{error:?} {command:?}").contains("hunter2"));
    }
    writer
        .run(&user().argument("password").argument("none"))
        .unwrap();
    recorder.0.take();

    let save = Command::new(Verb::Save, "sys config".parse().unwrap());
    let long = pool(Verb::Modify).argument("description").argument("a\nb");
    for commands in [vec![], vec![save], vec![pool(Verb::Create), long]] {
        let error = writer.transaction(&commands, Mode::Validate).unwrap_err();
        assert_eq!(reason(&error), "invalid transaction");
    }
    for text in ["", " \n", "ltm pool a { }\0"] {
        let error = writer.merge(text, Mode::Apply).unwrap_err();
        assert_eq!(reason(&error), "invalid configuration");
    }
    assert_eq!(recorder.0.take().len(), 0);
}

#[test]
fn each_verb_has_the_word_of_tmsh_in_json() {
    for word in [
        "cp",
        "create",
        "delete",
        "generate",
        "install",
        "load",
        "modify",
        "mv",
        "publish",
        "reset-stats",
        "restart",
        "revoke",
        "run",
        "save",
        "send-mail",
        "start",
        "stop",
        "uninstall",
    ] {
        let verb: Verb = serde_json::from_value(json!(word)).unwrap();
        assert_eq!(verb.as_str(), word);
        assert_eq!(serde_json::to_value(verb).unwrap(), word);
    }
}

fn shell(command: &str) -> Value {
    json!({"command":"run","utilCmdArgs":format!(
        "-c \"if {command} 2>&1; then printf '\\n__tcl_lsp_tmsh_status=ok\\n'; else printf '\\n__tcl_lsp_tmsh_status=failed\\n'; fi\""
    )})
}

#[test]
fn rest_tells_if_the_device_got_the_change() {
    let command = pool(Verb::Modify).argument("description").argument("a b");
    let sent = shell(r#"tmsh -q modify ltm pool /Tenant/web description '\"a b\"'"#);
    let lost = || Step {
        reply: Err(lost_response()),
        ..rest_output("")
    };
    let fault = |status| answered("POST", BASH, status, &json!({"code":status,"message":"no"}));
    for (step, expected) in [
        (rest_output("done\n__tcl_lsp_tmsh_status=ok\n"), None),
        (
            rest_output("01070734:3: wrong\n\n__tcl_lsp_tmsh_status=failed\n"),
            Some((Delivery::Answered, "01070734:3: wrong")),
        ),
        (fault(403), Some((Delivery::Answered, "HTTP 403"))),
        (fault(503), Some((Delivery::MaybeDelivered, "not known"))),
        (
            rest_output("cut"),
            Some((Delivery::MaybeDelivered, "not known")),
        ),
        (lost(), Some((Delivery::MaybeDelivered, "not known"))),
    ] {
        let script = Script::new([step.sending(sent.clone())]);
        let result = Writer::new(Api::new(&script)).run(&command);
        match expected {
            None => assert_eq!(result.unwrap(), "done"),
            Some((delivery, text)) => {
                let error = result.unwrap_err();
                assert_eq!(error.delivery(), delivery);
                assert!(error.to_string().contains(text), "{error}");
            }
        }
        assert_eq!(script.0.borrow().len(), 0, "a change is sent one time");
    }
}

#[test]
fn rest_sends_an_input_in_the_command() {
    let script = Script::new([rest_output("\n__tcl_lsp_tmsh_status=ok\n").sending(shell(
        "{ printf %s 'Y3JlYXRlIGNsaSB0cmFuc2FjdGlvbgpkZWxldGUgbHRtIHBvb2wgL1RlbmFudC93ZWIKc3VibWl0IGNsaSB0cmFuc2FjdGlvbgo=' | base64 -d | ({ e=$(tmsh -q 2>&1 >&3 | grep -v '^\\\\[api-status-warning] '); } 3>&1; printf %s \\\"$e\\\" >&2; [ -z \\\"$e\\\" ]); }",
    ))]);
    let writer = Writer::new(Api::new(&script));
    writer
        .transaction(&[pool(Verb::Delete)], Mode::Apply)
        .unwrap();
    let error = writer.merge(&"a".repeat(200_000), Mode::Apply).unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
    assert_eq!(script.0.borrow().len(), 0);
}

#[test]
fn the_https_client_refuses_a_change() {
    let client = Client::new(
        "example.invalid:443",
        Authentication::Anonymous,
        &Options::default(),
    )
    .unwrap();
    let error = Writer::new(Api::new(client))
        .run(&pool(Verb::Delete))
        .unwrap_err();
    assert!(matches!(&error, ChangeError::NotSent { reason, .. }
        if matches!(**reason, ReadError::Rest(_))));
    let report = Report::new(&error).to_string();
    assert!(report.contains("mutation is disabled"), "{report}");
}

/// From its input, tmsh opens an editor for this command and then waits.
#[test]
fn a_script_without_a_source_opens_no_editor() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let script = Command::new(Verb::Create, "cli script".parse().unwrap()).named("/Tenant/s");
    writer.run(&script).unwrap();
    let sent = recorder.0.take();
    assert_eq!(sent[0].0, "tmsh -q create cli script /Tenant/s");
    let input = sent[0].2.as_deref().unwrap();
    assert!(input.starts_with("run util bash -c "), "{input}");
    let error = writer.transaction(&[script], Mode::Validate).unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
}

#[test]
fn a_pattern_or_a_file_must_be_explicit() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let reset = pool(Verb::ResetStats).matching("/Tenant/web*");
    let query = Query::show(connections())
        .argument("cs-server-port")
        .argument("443");
    let all = Command::new(Verb::Delete, "ltm pool".parse().unwrap()).matching("all");
    for command in [reset, all, Command::to_file(query, "a b")] {
        writer.run(&command).unwrap();
    }
    let sent: Vec<_> = recorder.0.take().into_iter().map(|sent| sent.0).collect();
    assert_eq!(
        sent,
        [
            r#"tmsh -q -c 'cd /Tenant; reset-stats ltm pool "web*"'"#,
            "tmsh -q delete ltm pool all",
            r#"tmsh -q show sys connection cs-server-port 443 save-to-file '"a b"'"#,
        ]
    );
}

/// The process list of the device shows a command, but not its input.
#[test]
fn a_secret_is_only_in_the_input() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let password = user().argument("password").argument("hunter2");
    let block = user().argument(Argument::block(["shared-secret", "hunter2"]));
    writer.run(&password).unwrap();
    writer.run(&block).unwrap();
    writer
        .transaction(std::slice::from_ref(&password), Mode::Apply)
        .unwrap();
    for (command, input, tmsh_input, _) in recorder.0.take() {
        assert!(!command.contains("hunter2") && command.contains("tmsh -q 2>&1 >&3"));
        assert!(input.as_deref().unwrap().contains("hunter2"));
        assert_eq!(input, tmsh_input);
    }

    let script = Script::new([]);
    let rest = Writer::new(Api::new(&script));
    let error = rest.run(&password).unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
}

/// Refuses each change and repeats its input, as an error of tmsh can.
struct Echo;

impl ChangeTransport for Echo {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        Err(change.refused(format!("Syntax Error: {}", change.input().unwrap())))
    }
}

#[test]
fn an_error_does_not_repeat_a_secret() {
    for secret in ["hunter2", "a \"b\""] {
        let command = user().argument("password").argument(secret);
        let error = Writer::new(Echo).run(&command).unwrap_err().to_string();
        assert!(
            error.contains("is not shown, because the command has a secret")
                && !error.contains(secret),
            "{error}"
        );
    }
}

/// Has one pool, and keeps the changes.
struct OnePool(Recorder);

impl TmshTransport for &OnePool {
    fn list(&self, request: &TmshList) -> Result<String, ReadError> {
        assert_eq!(request.shell_command(), "tmsh -q list ltm pool /Tenant/web");
        Ok("ltm pool /Tenant/web {\n    description old\n}\n".into())
    }
}

impl ChangeTransport for &OnePool {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        (&self.0).apply(change)
    }
}

#[test]
fn an_edit_merges_the_new_text_of_one_object() {
    let device = OnePool(Recorder::default());
    let writer = Writer::new(&device);
    let edit = |change: fn(&str) -> String| {
        let component = "ltm pool".parse().unwrap();
        writer.edit(component, "/Tenant/web", Mode::Apply, change)
    };
    assert!(!edit(str::to_owned).unwrap());
    assert_eq!(device.0.0.borrow().len(), 0);
    assert!(edit(|text| text.replace("old", "new")).unwrap());
    let sent = device.0.0.take();
    let expected = "ltm pool /Tenant/web {\n    description new\n}\n";
    assert_eq!(sent[0].1.as_deref(), Some(expected));
}

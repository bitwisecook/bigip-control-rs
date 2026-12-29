// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_driver_tmsh::query::{Argument, Component, Query};
use std::{cell::RefCell, time::Duration};

use bigip_call::secret::SecretLookup;
use bigip_call::{Class, Delivery, Problem, Report, secret::SecretToken};
use bigip_driver_tmsh::change::{
    Change, ChangeError, ChangeTransport, Command, Mode, Verb, Writer,
};
use bigip_secrets::{ResolverError, SecretValue};
use serde_json::json;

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
        let transaction = change
            .input()
            .filter(|input| input.starts_with("create cli transaction"));
        Ok(transaction.map_or_else(|| "done".into(), taken))
    }
}

/// What tmsh writes for the lines of a transaction.
fn taken(input: &str) -> String {
    let lines = input.lines().skip(1);
    let lines = lines.filter(|line| !line.starts_with("submit"));
    "Command added to the current transaction\n".repeat(lines.count())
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
            "create cli transaction\ncreate ltm pool /Tenant/web\ndelete ltm pool /Tenant/web\n{submit}"
        ))
    };
    assert_eq!(
        sent[0].1,
        expected("submit cli transaction validate-only\n")
    );
    // The first session has no `submit`, so tmsh drops what it took.
    assert_eq!(sent[1].1, expected(""));
    assert_eq!(sent[2].1, expected("submit cli transaction\n"));
    assert_eq!(sent[2].1, sent[2].2);
    assert_eq!(sent.len(), 3);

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
        recorder.0.take()[1].1.as_deref(),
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
        assert!(reason(&error).message.starts_with("invalid transaction:"));
    }
    // The device refuses a create and a publish of one draft in one transaction.
    let draft =
        || Command::new(Verb::Create, "ltm policy".parse().unwrap()).named("/Tenant/Drafts/route");
    let publish =
        || Command::new(Verb::Publish, "ltm policy".parse().unwrap()).named("/Tenant/Drafts/route");
    for commands in [[draft(), publish()], [publish(), draft()]] {
        let error = writer.transaction(&commands, Mode::Apply).unwrap_err();
        assert!(reason(&error).message.starts_with("invalid transaction:"));
        assert!(
            format!("{error:?}").contains("cannot create and publish one LTM policy"),
            "{error:?}"
        );
    }
    assert_eq!(recorder.0.take(), []);
    // In two transactions, the draft exists before the publish.
    writer.transaction(&[draft()], Mode::Apply).unwrap();
    writer.transaction(&[publish()], Mode::Apply).unwrap();
    assert_eq!(recorder.0.take().len(), 4);
}

/// Gives the replies in turn, and keeps the inputs.
struct Script(RefCell<Vec<&'static str>>, RefCell<Vec<String>>);

impl ChangeTransport for &Script {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        self.1.borrow_mut().push(change.input().unwrap().to_owned());
        let reply = self.0.borrow_mut().remove(0);
        if reply.contains("Error") {
            return Err(change.refused(reply));
        }
        Ok(reply.into())
    }
}

/// On 21.1.0.4 tmsh goes on after a line that it does not take, and a `submit`
/// commits the others.
#[test]
fn a_line_that_tmsh_does_not_take_stops_the_transaction_before_the_submit() {
    const ONE: &str = "Command added to the current transaction\n";
    const TWO: &str =
        "Command added to the current transaction\nCommand added to the current transaction\n";
    const SYNTAX: &str = "Syntax Error: \"no-such-option\" unknown property\n";
    const FAILED: &str = "Command added to the current transaction\nCommand added to the current transaction\ntransaction failed: 01020066:3: exists\n";
    for (replies, sent, delivery) in [
        (vec![SYNTAX], 1, Delivery::Answered),
        (vec![ONE], 1, Delivery::Answered),
        (vec![TWO, SYNTAX], 2, Delivery::MaybeDelivered),
        (vec![TWO, FAILED], 2, Delivery::Answered),
    ] {
        let script = Script(RefCell::new(replies.clone()), RefCell::default());
        let error = Writer::new(&script)
            .transaction(&[pool(Verb::Create), pool(Verb::Delete)], Mode::Apply)
            .unwrap_err();
        assert_eq!(error.delivery(), delivery, "{replies:?}");
        let inputs = script.1.take();
        assert_eq!(inputs.len(), sent, "{replies:?}");
        assert!(!inputs[0].contains("submit"));
    }
}

#[test]
fn a_monitor_gets_its_text_with_the_backslashes_as_given() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let monitor = |text: &str| {
        Command::new(Verb::Modify, "ltm monitor http".parse().unwrap())
            .named("/Tenant/m")
            .argument("send")
            .argument(text)
    };
    writer
        .run(&monitor(r#"GET / HTTP/1.1\r\nHost: \"a\"\r\n"#))
        .unwrap();
    let sent = recorder.0.take();
    assert_eq!(
        sent[0].2.as_deref(),
        Some(
            "modify ltm monitor http /Tenant/m send \"GET / HTTP/1.1\\r\\nHost: \\\"a\\\"\\r\\n\"\n"
        )
    );
    let error = writer.run(&monitor("a\"b")).unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
}

/// Refuses each change, as the device refuses a unit.
struct Refuses;

impl ChangeTransport for Refuses {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        Err(change.refused("01070734:3: Configuration error: the policy is not valid"))
    }
}

#[test]
fn a_refused_unit_is_reported_as_answered() {
    let publish =
        Command::new(Verb::Publish, "ltm policy".parse().unwrap()).named("/Tenant/Drafts/route");
    let error = Writer::new(Refuses)
        .transaction(std::slice::from_ref(&publish), Mode::Apply)
        .unwrap_err();
    assert_eq!(error.delivery(), Delivery::Answered);
    assert!(error.to_string().contains("01070734:3"), "{error}");
}

#[test]
fn a_merge_goes_as_tmsh_input() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let rule = "ltm pool /Tenant/web {\n    description \"a b\"\n}\n";
    writer.merge(rule, Mode::Validate).unwrap();
    writer.merge(&"a".repeat(200_000), Mode::Apply).unwrap();
    let sent = recorder.0.take();
    let (command, input, tmsh_input, _) = &sent[0];
    let expected = format!("load sys config merge from-terminal verify\n{rule}");
    assert_eq!(input.as_deref(), Some(expected.as_str()));
    assert_eq!(tmsh_input.as_deref(), Some(expected.as_str()));
    assert!(command.contains("tmsh -q") && !command.contains("mktemp"));
    let long = sent[1].2.as_deref().unwrap();
    assert!(long.starts_with("load sys config merge from-terminal\naaa"));
    assert!(
        long.len() > 200_000,
        "the input has no limit of an argument"
    );
}

/// BIG-IP writes the value of a database variable in an SCF without escapes,
/// and reads another value from that text.
#[test]
fn a_merge_refuses_a_variable_without_escapes() {
    let recorder = Recorder::default();
    let writer = Writer::new(&recorder);
    let stanza = |value: &str| format!("sys db ui.system.name {{\n    value \"{value}\"\n}}\n");
    for raw in [r#"a "b" c"#, r"c\d", r#"""#, r"a\"] {
        let error = writer.merge(&stanza(raw), Mode::Apply).unwrap_err();
        let ChangeError::NotSent { reason, .. } = error else {
            panic!("{error}")
        };
        assert_eq!(reason.code, "bigip.tmsh.unescaped-variable");
        assert!(reason.message.contains("ui.system.name"), "{reason}");
    }
    assert_eq!(recorder.0.take().len(), 0);

    let rule = "ltm rule /Common/r {\n    value \"a \"b\"\"\n}\n";
    for good in [
        &stanza("plain"),
        &stanza(""),
        &stanza(r#"a \"b\" c\\d"#),
        rule,
    ] {
        writer.merge(good, Mode::Apply).unwrap();
    }
    assert_eq!(recorder.0.take().len(), 4);
}

/// A merge with a secret that the device has not encrypted is only in the
/// standard input, also to a tmsh login shell. It is never in a command.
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
        assert!(tmsh_input.unwrap().contains("hunter2"));
    }

    // A value of the device and `none` are not secrets.
    let encrypted =
        "ltm monitor http /Tenant/probe {\n    password $M$ab$sealed\n    username none\n}\n";
    let none = "ltm monitor http /Tenant/probe { password none }\n";
    writer.merge(encrypted, Mode::Apply).unwrap();
    writer.merge(none, Mode::Apply).unwrap();
    assert_eq!(recorder.0.take().len(), 2);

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
        recorder.0.take().iter().all(
            |(command, .., tmsh_input, _)| tmsh_input.is_some() && !command.contains("hunter2")
        )
    );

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

fn reason(error: &ChangeError) -> &Problem {
    let ChangeError::NotSent { reason, .. } = error else {
        panic!("expected an unsent change: {error}");
    };
    reason
}

#[test]
fn an_unresolved_token_has_a_secret_problem() {
    let recorder = Recorder::default();
    let token = SecretToken::new("probe").unwrap();
    let command = user().argument("password").argument(token);
    let error = Writer::new(&recorder).run(&command).unwrap_err();
    assert_eq!(error.delivery(), Delivery::NotSent);
    assert_eq!(reason(&error).code, "bigip.secret.no-resolver");
    assert_eq!(reason(&error).class, Class::MissingInput);
    assert_eq!(recorder.0.borrow().len(), 0);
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
        assert!(reason(&error).message.starts_with("invalid transaction:"));
    }
    for text in ["", " \n", "ltm pool a { }\0"] {
        let error = writer.merge(text, Mode::Apply).unwrap_err();
        assert!(reason(&error).message.starts_with("invalid configuration:"));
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

type Resolved = Result<Option<SecretValue>, ResolverError>;

#[test]
fn tmsh_gets_a_token_only_after_an_option_for_a_secret() {
    let device = Recorder::default();
    let command =
        || Command::new(Verb::Create, "ltm monitor http".parse().unwrap()).named("/Common/probe");
    let refused = |writer: &Writer<&Recorder>, command: &Command| {
        let error = writer.run(command).unwrap_err();
        assert_eq!(error.delivery(), Delivery::NotSent);
        Report::new(&error).to_string()
    };
    let writer = Writer::new(&device);
    let text = refused(
        &writer,
        &command()
            .argument("password")
            .argument(SecretToken::new("probe").unwrap()),
    );
    assert!(text.contains("needs a secret resolver"), "{text}");
    let writer = Writer::new(&device)
        .with_secrets(|_: &SecretLookup| -> Resolved { Ok(Some("hunter2".to_owned().into())) });
    let text = refused(
        &writer,
        &command()
            .argument("description")
            .argument(SecretToken::new("probe").unwrap()),
    );
    assert!(
        text.contains("is not after an option for a secret"),
        "{text}"
    );
    let word_none = |_: &SecretLookup| -> Resolved { Ok(Some("none".to_owned().into())) };
    let none = Writer::new(&device).with_secrets(word_none);
    refused(
        &none,
        &command()
            .argument("password")
            .argument(SecretToken::new("probe").unwrap()),
    );
    assert_eq!(device.0.take(), [] as [Sent; 0]);

    let nested = Argument::block([
        Argument::from("passphrase"),
        Argument::from(SecretToken::new("probe").unwrap()),
    ]);
    writer
        .run(&command().argument("cert").argument(nested))
        .unwrap();
    let sent = device.0.take();
    assert!(
        sent[0]
            .1
            .as_deref()
            .unwrap()
            .ends_with("cert { passphrase hunter2 }\n"),
        "{sent:?}"
    );

    let query = Query::list("ltm monitor http".parse().unwrap())
        .argument(SecretToken::new("probe").unwrap());
    let result = query.read::<bigip_call::Problem>(|_| {
        panic!("a query with a secret token must never reach the transport")
    });
    assert!(result.is_err());
}

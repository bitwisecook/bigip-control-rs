// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{cell::RefCell, collections::VecDeque};

use bigip_driver_tmsh::query::{
    Argument, Component, Output, Query, QueryError, ReadCommand, ReadReply,
};
use serde_json::json;

const TOPICS: &str = include_str!(
    "../../../../../bigip-conf-tree-rs/crates/bigip-catalogue/packs/tmsh-v17-topics.tsv"
);

/// The expected tmsh commands in their order, and the answers. An error has the
/// message that tmsh gives.
struct Device(RefCell<VecDeque<(&'static str, Result<String, &'static str>)>>);

impl Device {
    fn list(&self, request: &ReadCommand) -> ReadReply {
        let mut steps = self.0.borrow_mut();
        let (command, answer) = steps
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected {}", request.shell_command()));
        assert_eq!(request.shell_command(), command);
        answer.map_err(str::to_owned)
    }
}

fn ask<const N: usize>(
    query: &Query,
    steps: [(&'static str, Result<&str, &'static str>); N],
) -> Result<Output, QueryError> {
    let steps = steps.map(|(command, answer)| (command, answer.map(str::to_owned)));
    let device = Device(RefCell::new(steps.into()));
    let result = query.read(|command| Ok(device.list(command)));
    assert_eq!(device.0.borrow().len(), 0, "a command was not sent");
    result
}

fn component(text: &str) -> Component {
    text.parse().unwrap()
}

fn names(output: &Output) -> Vec<Option<&str>> {
    let entries = output.entries.as_ref().expect("objects");
    entries.iter().map(|entry| entry.name.as_deref()).collect()
}

/// Each page of the public manual, and not only a sample, has a query. The names
/// of iRule commands and events are the names of pages, not components.
#[test]
fn every_public_topic_has_a_query() {
    const RULES: [&str; 3] = [
        "ltm rule command ",
        "ltm rule event ",
        "ltm rule namespace ",
    ];
    let topics: Vec<_> = TOPICS
        .lines()
        .filter_map(|line| line.strip_prefix("modules/")?.split_once('\t'))
        .map(|(_, title)| title)
        .collect();
    assert_eq!(topics.len(), 2361);
    for title in topics {
        let rule = RULES
            .iter()
            .find_map(|prefix| Some((prefix.trim(), title.strip_prefix(prefix)?)));
        let (text, name) = rule.unwrap_or((title, ""));
        let read = component(text);
        assert_eq!(read.as_str(), text);
        let mut query = Query::help(read);
        if !name.is_empty() {
            query = query.named(name);
        }
        ask_any(&query).unwrap_or_else(|error| panic!("{title}: {error}"));
    }
}

/// Gives an empty answer to each read.
fn ask_any(query: &Query) -> Result<Output, QueryError> {
    query.read(|_| Ok(Ok(String::new())))
}

#[test]
fn a_module_has_the_objects_of_its_components() {
    let text = "\
ltm pool Common/web { }
ltm profile tcp Common/fast { }
";
    let command = "tmsh -q -c 'cd /; list ltm all-properties recursive'";
    let output = ask(&Query::list(component("ltm")), [(command, Ok(text))]).unwrap();
    assert_eq!(
        names(&output),
        [Some("pool Common/web"), Some("profile tcp Common/fast")]
    );
    let command = "tmsh -q -c 'cd /; list all-properties recursive'";
    let rule = "ltm rule Common/r {\n# 5\" pipe\nwhen RULE_INIT { }\n}\nnet self Common/s { }\n";
    let text = format!("{text}{rule}");
    let output = ask(&Query::list(Component::root()), [(command, Ok(&text))]).unwrap();
    let headers: Vec<_> = output
        .entries
        .unwrap()
        .into_iter()
        .map(|entry| entry.header)
        .collect();
    assert_eq!(
        headers,
        [
            "ltm pool Common/web",
            "ltm profile tcp Common/fast",
            "ltm rule Common/r",
            "net self Common/s"
        ]
    );
}

#[test]
fn a_pattern_finds_more_than_one_object() {
    let query = Query::list(component("ltm pool")).matching("/Common/w*");
    let command = r#"tmsh -q list ltm pool '"/Common/w*"' all-properties"#;
    let text = "ltm pool web { }\nltm pool wiki { }\n";
    let output = ask(&query, [(command, Ok(text))]).unwrap();
    assert_eq!(names(&output), [Some("/Common/web"), Some("/Common/wiki")]);
}

#[test]
fn a_list_has_the_objects_of_all_folders_with_full_names() {
    let output = ask(
        &Query::list(component("ltm pool")),
        [(
            "tmsh -q -c 'cd /; list ltm pool all-properties recursive'",
            Ok("\
ltm pool Common/web {
    description \"a } b\"
    members {
        Common/192.0.2.1:http {
            address 192.0.2.1
        }
    }
}
ltm pool \"Tenant/App/a b\" { }
"),
        )],
    )
    .unwrap();
    assert_eq!(
        names(&output),
        [Some("/Common/web"), Some("/Tenant/App/a b")]
    );
    assert_eq!(output.options, ["all-properties", "recursive"]);
    let settings: Vec<_> = output.entries.unwrap()[0].settings().collect();
    assert_eq!(settings[0], ("description".into(), "\"a } b\"".to_owned()));
    assert!(settings[1].1.starts_with('{') && settings[1].1.ends_with('}'));
}

#[test]
fn a_named_object_has_its_folder_again() {
    let query = Query::list(component("ltm pool")).named("/Common/web");
    let output = ask(
        &query,
        [(
            "tmsh -q list ltm pool /Common/web all-properties",
            Ok("ltm pool web { }\n"),
        )],
    );
    assert_eq!(names(&output.unwrap()), [Some("/Common/web")]);

    let query = Query::show(component("net interface")).named("1.1");
    let output = ask(
        &query,
        [(
            "tmsh -q show net interface 1.1 raw field-fmt",
            Ok("net interface 1.1 {\n    counters.bits-in 7\n}\n"),
        )],
    );
    assert_eq!(names(&output.unwrap()), [Some("1.1")]);
}

/// tmsh accepts an option only before the first property.
#[test]
fn an_option_is_before_the_arguments() {
    let members = Query::show(component("ltm pool")).argument("members");
    let command = "tmsh -q -c 'cd /; show ltm pool raw field-fmt recursive members'";
    assert_eq!(names(&ask(&members, [(command, Ok(""))]).unwrap()), []);

    let selected =
        Query::list(component("ltm pool")).argument(Argument::block(["members", "monitor"]));
    let command = "tmsh -q -c 'cd /; list ltm pool recursive { members monitor }'";
    ask(&selected, [(command, Ok(""))]).unwrap();

    let named = Query::list(component("ltm pool"))
        .named("/Common/a b")
        .without_defaults()
        .argument("one-line");
    let command = r#"tmsh -q list ltm pool '"/Common/a b"' one-line"#;
    ask(&named, [(command, Ok(""))]).unwrap();
}

#[test]
fn a_refused_option_is_left_out() {
    let query = Query::show(component("sys clock"));
    for message in [
        "Syntax Error: unexpected argument \"raw\"",
        "Syntax Error: \"raw\" unknown property",
        "01020036:3: The requested clock (/raw) was not found.",
    ] {
        let output = ask(
            &query,
            [
                (
                    "tmsh -q -c 'cd /; show sys clock raw field-fmt recursive'",
                    Err(message),
                ),
                (
                    "tmsh -q -c 'cd /; show sys clock field-fmt recursive'",
                    Ok("sys clock { }\n"),
                ),
            ],
        )
        .unwrap();
        assert_eq!(output.options, ["field-fmt", "recursive"]);
        assert_eq!(names(&output), [None]);
    }
}

#[test]
fn an_option_that_became_a_name_is_left_out() {
    let query = Query::show(component("sys service")).in_folder("/Common");
    let steps = [
        (
            "tmsh -q -c 'cd /Common; show sys service raw field-fmt recursive'",
            Ok("Couldn't find service: recursive\n"),
        ),
        (
            "tmsh -q -c 'cd /Common; show sys service raw field-fmt'",
            Ok("mcpd     run (pid 1) 2 days\n"),
        ),
        (
            "tmsh -q -c 'cd /Common; list sys folder recursive one-line'",
            Ok("sys folder /Common { }\n"),
        ),
    ];
    let output = ask(&query, steps).unwrap();
    assert!(output.text.starts_with("mcpd "));
    assert_eq!(output.entries, None);
}

#[test]
fn an_option_that_became_a_second_name_is_left_out() {
    let query = Query::show(component("sys service")).named("snmpd");
    let found = "snmpd     run (pid 1) 2 days\n";
    let raw = format!("{found}Couldn't find service: raw\nCouldn't find service: field-fmt\n");
    let format = format!("{found}Couldn't find service: field-fmt\n");
    let output = ask(
        &query,
        [
            ("tmsh -q show sys service snmpd raw field-fmt", Ok(&raw)),
            ("tmsh -q show sys service snmpd field-fmt", Ok(&format)),
            ("tmsh -q show sys service snmpd", Ok(found)),
        ],
    );
    assert_eq!(output.unwrap().text, found);
}

#[test]
fn the_last_try_has_no_option() {
    let query = Query::show(component("sys log")).named("ltm");
    let output = ask(
        &query,
        [
            (
                "tmsh -q show sys log ltm raw field-fmt",
                Err("Requested log not found"),
            ),
            ("tmsh -q show sys log ltm", Ok("Sys::Log\n")),
        ],
    );
    assert_eq!(output.unwrap().options, [""; 0]);

    // The failure is about the object, so a different option does not help.
    let query = Query::list(component("ltm pool")).named("/Common/web");
    let error = ask(
        &query,
        [(
            "tmsh -q list ltm pool /Common/web all-properties",
            Err("01020036:3: The requested Pool (/Common/web) was not found."),
        )],
    )
    .unwrap_err();
    assert!(matches!(error, QueryError::Refused(message) if message.contains("not found")));
}

/// Without `recursive`, tmsh looks only in the folder of the session. An empty
/// answer there does not show that the component has no objects.
#[test]
fn a_component_that_refuses_recursive_is_read_at_each_level_of_folders() {
    let output = ask(
        &Query::list(component("ltm data-group internal")),
        [
            (
                "tmsh -q -c 'cd /; list ltm data-group internal all-properties recursive'",
                Err("Syntax Error: unexpected argument \"recursive\""),
            ),
            (
                "tmsh -q -c 'cd /; list ltm data-group internal all-properties'",
                Ok(""),
            ),
            (
                "tmsh -q -c 'cd /; list sys folder recursive one-line'",
                Ok("\
sys folder / { }
sys folder Common { }
sys folder Tenant { }
sys folder Tenant/App { }
"),
            ),
            (
                "tmsh -q -c 'cd /; list ltm data-group internal */* all-properties'",
                Ok("ltm data-group internal Common/aol { }\n"),
            ),
            (
                "tmsh -q -c 'cd /; list ltm data-group internal */*/* all-properties'",
                Ok("ltm data-group internal Tenant/App/hosts { }\n"),
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        names(&output),
        [Some("/Common/aol"), Some("/Tenant/App/hosts")]
    );
}

/// `show sys service` gives all services for each pattern.
#[test]
fn a_component_that_ignores_folders_is_not_read_more_than_once() {
    let output = ask(
        &Query::show(component("sys service")),
        [
            (
                "tmsh -q -c 'cd /; show sys service raw field-fmt recursive'",
                Err("Syntax Error: unexpected argument \"recursive\""),
            ),
            (
                "tmsh -q -c 'cd /; show sys service raw field-fmt'",
                Ok("mcpd     run (pid 1) 9 minutes\n"),
            ),
            (
                "tmsh -q -c 'cd /; list sys folder recursive one-line'",
                Ok("sys folder / { }\nsys folder Common { }\n"),
            ),
            (
                "tmsh -q -c 'cd /; show sys service */*/* raw field-fmt'",
                Ok("mcpd     run (pid 1) 10 minutes\n"),
            ),
        ],
    );
    assert_eq!(output.unwrap().text, "mcpd     run (pid 1) 9 minutes\n");
}

/// `show gtm listener` looks for a listener with the name of the option.
#[test]
fn an_option_can_be_the_object_that_does_not_exist() {
    let output = ask(
        &Query::show(component("gtm listener")).in_folder("/Common"),
        [
            (
                "tmsh -q -c 'cd /Common; show gtm listener raw field-fmt recursive'",
                Err("Unexpected Error: Specified listener does not exist"),
            ),
            ("tmsh -q -c 'cd /Common; show gtm listener'", Ok("")),
            (
                "tmsh -q -c 'cd /Common; list sys folder recursive one-line'",
                Ok(""),
            ),
        ],
    );
    assert_eq!(output.unwrap().text, "");
}

/// A read without the options can succeed and give only a part of the objects.
#[test]
fn a_failure_of_the_device_is_not_a_refused_option() {
    let failure = "Unexpected Error: the server is not running: Connection refused";
    for (query, command, message) in [
        (
            Query::list(component("ltm pool")),
            "tmsh -q -c 'cd /; list ltm pool all-properties recursive'",
            failure,
        ),
        (
            Query::list(Component::root()),
            "tmsh -q -c 'cd /; list all-properties recursive'",
            failure,
        ),
        (
            Query::list(Component::root()),
            "tmsh -q -c 'cd /; list all-properties recursive'",
            "The connection to mcpd has been lost",
        ),
    ] {
        let error = ask(&query, [(command, Err(message))]).unwrap_err();
        assert!(matches!(error, QueryError::Refused(text) if text == message));
    }
}

#[test]
fn only_a_missing_object_is_no_failure_at_a_level() {
    let read = |refusal| {
        ask(
            &Query::list(component("cm cert")).in_folder("/Tenant"),
            [
                (
                    "tmsh -q -c 'cd /Tenant; list cm cert all-properties recursive'",
                    Err(
                        "01020036:3: The requested Trust Certificate File (/Tenant/recursive) was not found.",
                    ),
                ),
                (
                    "tmsh -q -c 'cd /Tenant; list cm cert all-properties'",
                    Ok("cm cert a.crt { }\n"),
                ),
                (
                    "tmsh -q -c 'cd /Tenant; list sys folder recursive one-line'",
                    Ok("sys folder App { }\n"),
                ),
                (
                    "tmsh -q -c 'cd /Tenant; list cm cert */*/* all-properties'",
                    Err("01020036:3: The requested Trust Certificate File (*/*/*) was not found."),
                ),
                (
                    "tmsh -q -c 'cd /Tenant; list cm cert */* all-properties'",
                    Err(refusal),
                ),
            ],
        )
    };
    let output = read("01020036:3: The requested Trust Certificate File (*/*) was not found.");
    assert_eq!(names(&output.unwrap()), [Some("/Tenant/a.crt")]);
    let error = read("01070822:3: Access Denied: User cannot read this.").unwrap_err();
    assert!(error.to_string().contains("Access Denied"));
}

#[test]
fn a_table_that_is_empty_in_the_root_folder_comes_from_common() {
    let output = ask(
        &Query::show(component("net fdb"))
            .argument("field-fmt")
            .argument("raw"),
        [
            (
                "tmsh -q -c 'cd /; show net fdb recursive field-fmt raw'",
                Err("Syntax Error: \"recursive\" unknown property"),
            ),
            ("tmsh -q -c 'cd /; show net fdb field-fmt raw'", Ok("")),
            (
                "tmsh -q -c 'cd /; list sys folder recursive one-line'",
                Ok("sys folder / { }\n"),
            ),
            (
                "tmsh -q -c 'cd /Common; show net fdb field-fmt raw'",
                Ok("Name  Count\na     1\n"),
            ),
        ],
    )
    .unwrap();
    assert!(output.text.starts_with("Name "));
    assert_eq!(output.entries, None);
}

#[test]
fn a_status_warning_is_not_a_part_of_the_objects() {
    let output = ask(
        &Query::list(component("net routing bgp")),
        [(
            "tmsh -q -c 'cd /; list net routing bgp all-properties recursive'",
            Ok("[api-status-warning] net/routing/bgp is early_access\n\
                net routing bgp Common/edge { }\n"),
        )],
    )
    .unwrap();
    assert_eq!(output.warnings, ["net/routing/bgp is early_access"]);
    assert_eq!(output.text, "net routing bgp Common/edge { }\n");
    assert_eq!(names(&output), [Some("/Common/edge")]);
}

/// The quotes do not match, so they do not show where an iRule ends.
#[test]
fn one_quote_in_a_comment_does_not_join_two_rules() {
    let rule =
        |name: &str| format!("ltm rule Common/{name} {{\n# 5\" pipe\nwhen RULE_INIT {{ }}\n}}\n");
    for rules in [vec!["a"], vec!["a", "b"], vec!["a", "b", "c"]] {
        let text: String = rules.iter().map(|name| rule(name)).collect();
        let output = ask(
            &Query::list(component("ltm rule")).without_defaults(),
            [("tmsh -q -c 'cd /; list ltm rule recursive'", Ok(&text))],
        )
        .unwrap();
        assert_eq!(names(&output).len(), rules.len());
        for entry in output.entries.unwrap() {
            assert_eq!(entry.body, "\n# 5\" pipe\nwhen RULE_INIT { }\n");
        }
    }
}

#[test]
fn a_manual_page_has_no_terminal_codes() {
    let output = ask(
        &Query::help(component("ltm pool")),
        [(
            "tmsh -q help ltm pool",
            Ok("\x1b[1mNAME\x1b[0m\n       pool - \x1b[22mTéxt\x1b[K\n"),
        )],
    );
    assert_eq!(output.unwrap().text, "NAME\n       pool - Téxt\n");
}

#[test]
fn an_unsafe_query_is_not_sent() {
    let pools = || Query::list(component("ltm pool"));
    for query in [
        pools().named(""),
        pools().matching(""),
        pools().named("/Common/*"),
        pools().named("all"),
        pools().named("@web"),
        pools().named("/Common/a\nb"),
        pools().named("/Common/a\0b"),
        pools().argument("a;b"),
        pools().argument("}"),
        pools().argument("'"),
        pools().in_folder("Common"),
        pools().in_folder("/Common; delete ltm pool web"),
        Query::show(component("sys connection"))
            .argument("save-to-file")
            .argument("/var/tmp/x"),
        pools().argument(Argument::block(["save-to-file", "/var/tmp/x"])),
    ] {
        let error = ask(&query, []).unwrap_err();
        assert!(matches!(error, QueryError::Invalid { .. }), "{query:?}");
    }
}

#[test]
fn a_query_from_json_has_the_same_rules() {
    let query: Query = serde_json::from_value(json!({
        "action": "show", "component": "ltm pool", "name": "/Common/web",
        "arguments": ["members", ["all"]],
    }))
    .unwrap();
    let expected = Query::show(component("ltm pool"))
        .named("/Common/web")
        .argument("members")
        .argument(Argument::block(["all"]));
    assert_eq!(query, expected);
    for invalid in [
        json!({"action": "delete", "component": "ltm pool"}),
        json!({"action": "list", "component": "ltm pool; reboot"}),
        json!({"action": "list", "component": "ltm pool", "verb": "delete"}),
    ] {
        assert!(serde_json::from_value::<Query>(invalid).is_err());
    }
}

#[test]
fn the_debug_text_of_an_answer_has_no_configuration() {
    let output = ask(
        &Query::list(component("auth user")).named("admin"),
        [(
            "tmsh -q list auth user admin all-properties",
            Ok("auth user admin {\n    encrypted-password $6$hidden\n}\n"),
        )],
    )
    .unwrap();
    assert!(!format!("{output:?} {:?}", output.entries).contains("hidden"));
}

#[test]
fn the_native_carrier_preserves_warnings_and_requires_an_exit_status() {
    use bigip_call::{Call, Class, Delivery, Problem};
    use bigip_transport::{TmshReadCarrier, TmshReply};

    struct Native(TmshReply);

    impl TmshReadCarrier for Native {
        fn read_tmsh(&self, _: &Call, shell: &str, tmsh: &str) -> Result<TmshReply, Problem> {
            assert_eq!(shell, "tmsh -q list ltm pool /Common/web all-properties");
            assert_eq!(tmsh, "list ltm pool /Common/web all-properties");
            Ok(self.0.clone())
        }
    }

    let query = Query::list(component("ltm pool")).named("/Common/web");
    let reply = TmshReply {
        stdout: "ltm pool /Common/web { }\n".into(),
        stderr: "[api-status-warning] fixture warning".into(),
        exit: Some(0),
    };
    let call = Call::new();
    let output = query.run(&call, &Native(reply.clone())).unwrap();
    assert_eq!(output.warnings, ["fixture warning"]);
    assert_eq!(
        output.entries.unwrap()[0].name.as_deref(),
        Some("/Common/web")
    );

    let error = query
        .run(
            &call,
            &Native(TmshReply {
                exit: None,
                ..reply
            }),
        )
        .unwrap_err();
    assert_eq!(error.class, Class::Unavailable);
    assert_eq!(error.delivery, Delivery::MaybeDelivered);
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Tests on synthetic CSV. No test carries output from a device.

use std::sync::{Arc, Mutex};

use bigip_transport::not_sent;

use super::*;

/// A shell that answers each command from a list, and records the commands.
struct Shell {
    replies: Mutex<Vec<Result<ShellReply, Problem>>>,
    commands: Mutex<Vec<String>>,
}

impl Shell {
    fn new(replies: Vec<Result<ShellReply, Problem>>) -> Self {
        Self {
            replies: Mutex::new(replies),
            commands: Mutex::new(vec![]),
        }
    }
}

impl ShellCarrier for Shell {
    fn run(&self, _: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        self.commands.lock().unwrap().push(request.command.clone());
        self.replies.lock().unwrap().remove(0)
    }
}

fn output(text: &str) -> ShellReply {
    ShellReply {
        stdout: text.as_bytes().to_vec(),
        stderr: vec![],
        exit: Some(0),
    }
}

const ALL: &str = "example_stat\n\
============\n\
\n\
name,hits\n\
a,5\n\
b,0\n\
\n\
other\n\
=====\n\
\n\
value\n\
\n";

#[test]
fn every_table_reads_from_one_command() {
    let shell = Arc::new(Shell::new(vec![Ok(output(ALL))]));
    let driver = TmctlDriver::new(Arc::clone(&shell));
    let tables = driver.read(&Call::new(), &Query::all()).unwrap();
    assert_eq!(shell.commands.lock().unwrap()[0], "tmctl -c -a");
    assert_eq!(tables.len(), 2);
    assert_eq!(tables[0].table, "example_stat");
    assert_eq!(tables[0].columns, ["name", "hits"]);
    assert_eq!(tables[0].get(1, "hits"), Some("0"));
    assert_eq!(tables[1].table, "other");
    assert_eq!(tables[1].rows.len(), 0);
}

#[test]
fn one_table_from_a_directory() {
    let shell = Arc::new(Shell::new(vec![Ok(output("name,hits\na,5\n"))]));
    let driver = TmctlDriver::new(Arc::clone(&shell));
    let query = Query {
        ignore_intermediate_keys: true,
        ..Query::table("example_stat").directory("blade")
    };
    let rows = driver.table(&Call::new(), &query).unwrap();
    assert_eq!(
        shell.commands.lock().unwrap()[0],
        "tmctl -c -d blade -I example_stat"
    );
    assert_eq!(rows.get(0, "hits"), Some("5"));
}

#[test]
fn a_name_that_the_shell_would_read_is_refused_before_the_send() {
    for name in ["a;b", "-a", "", "a b", "$(x)"] {
        let error = Query::table(name).command().unwrap_err();
        assert_eq!(error.class, Class::Invalid, "{name}");
    }
}

#[test]
fn a_row_of_another_length_is_refused() {
    let error = parse_table("t", "a,b\n1,2,3\n").unwrap_err();
    assert_eq!(error.code, "bigip.tmctl.output");
    assert!(error.message.contains("a row has 3 values for 2 columns"));
    // A quote is part of a value, and empty lines are not rows.
    let rows = parse_table("t", "a,b\r\n\r\n\"x,y\"\n").unwrap();
    assert_eq!(rows.rows, [["\"x", "y\""]]);
    assert_eq!(parse_table("t", "").unwrap_err().class, Class::Invalid);
}

#[test]
fn an_exit_with_an_error_is_a_refusal_and_a_lost_send_is_sent_again() {
    let shell = Arc::new(Shell::new(vec![
        Err(not_sent("no route")),
        Ok(ShellReply {
            stdout: vec![],
            stderr: b"no such table\n".to_vec(),
            exit: Some(1),
        }),
    ]));
    let driver = TmctlDriver::new(Arc::clone(&shell));
    let error = driver
        .read(&Call::new(), &Query::table("absent_stat"))
        .unwrap_err();
    assert_eq!(error.class, Class::Refused);
    assert_eq!(error.native.text.as_deref(), Some("no such table"));
    assert_eq!(shell.commands.lock().unwrap().len(), 2);
}

#[test]
fn an_unknown_exit_or_invalid_utf8_is_an_answered_error() {
    let cases = [
        (
            ShellReply {
                exit: None,
                ..output("name,hits\na,5\n")
            },
            "exit status",
        ),
        (
            ShellReply {
                stdout: b"name,hits\n\xff,5\n".to_vec(),
                ..output("")
            },
            "utf-8",
        ),
    ];
    for (reply, reason) in cases {
        let driver = TmctlDriver::new(Shell::new(vec![Ok(reply)]));
        let error = driver
            .table(&Call::new(), &Query::table("example_stat"))
            .unwrap_err();
        assert_eq!(error.code, "bigip.tmctl.output");
        assert_eq!(error.delivery, Delivery::Answered);
        assert!(
            error.message.to_ascii_lowercase().contains(reason),
            "{error}"
        );
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! `list` of every object of a component, also of one that does not accept
//! `recursive`.

use std::sync::Mutex;

use bigip_call::{Call, Class, Problem};
use bigip_driver_tmsh::{Listing, TmshDriver};
use bigip_transport::{TmshCarrier, TmshReply, TmshRequest};

const FOLDERS: (&str, Result<&str, &str>) = (
    "cd /; list sys folder recursive one-line",
    Ok("sys folder / { }\nsys folder Common { }\nsys folder T/App { }\n"),
);

/// Gives each reply to its command, in this order.
struct Script(Mutex<Vec<(&'static str, Result<&'static str, &'static str>)>>);

impl TmshCarrier for Script {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let (command, reply) = self.0.lock().unwrap().remove(0);
        assert_eq!(request.command.as_deref(), Some(command));
        let (stdout, stderr) = match reply {
            Ok(text) => (text, ""),
            Err(text) => ("", text),
        };
        Ok(TmshReply {
            stdout: stdout.into(),
            stderr: stderr.into(),
            exit: Some(i32::from(reply.is_err())),
        })
    }
}

fn list<const N: usize>(
    component: &str,
    script: [(&'static str, Result<&'static str, &'static str>); N],
) -> Result<Listing, Problem> {
    let driver = TmshDriver::new(Script(Mutex::new(script.into())));
    let listing = driver.list_all(&Call::new(), component);
    let left = driver.carrier().0.lock().unwrap();
    assert!(left.is_empty(), "not sent: {left:?}");
    listing
}

#[test]
fn a_component_that_accepts_recursive_needs_one_command() {
    for text in ["ltm pool T/web { }\n", ""] {
        let listing = list(
            "ltm pool",
            [("cd / ; list ltm pool recursive all-properties", Ok(text))],
        );
        assert_eq!(listing.unwrap(), Listing::from(text.to_owned()));
    }
}

#[test]
fn an_option_that_became_a_name_is_left_out() {
    let command = "cd / ; list ltm data-group internal recursive all-properties";
    for refused in [
        Err("01020036:3: The requested value list (/recursive) was not found."),
        Err("Unexpected Error: Specified value list does not exist"),
        Ok("Couldn't find value list: recursive\n"),
    ] {
        let listing = list(
            "ltm data-group internal",
            [
                (command, refused),
                ("cd /; list ltm data-group internal all-properties", Ok("")),
                FOLDERS,
                (
                    "cd /; list ltm data-group internal */* all-properties",
                    Ok("ltm data-group internal Common/aol { }\n"),
                ),
                (
                    "cd /; list ltm data-group internal */*/* all-properties",
                    Ok("ltm data-group internal T/App/hosts { }\n"),
                ),
            ],
        )
        .unwrap();
        assert_eq!(listing.folder, "/");
        assert_eq!(
            listing.text,
            "ltm data-group internal Common/aol { }\nltm data-group internal T/App/hosts { }\n"
        );
        assert!(!format!("{listing:?}").contains("hosts"));
    }
}

#[test]
fn objects_that_only_common_shows_have_that_folder() {
    let absent = Err("01020036:3: The requested STP (*/*) was not found.");
    let listing = list(
        "net stp",
        [
            (
                "cd / ; list net stp recursive all-properties",
                Err("01020036:3: The requested STP (/recursive) was not found."),
            ),
            ("cd /; list net stp all-properties", Ok("")),
            FOLDERS,
            ("cd /; list net stp */* all-properties", absent),
            ("cd /; list net stp */*/* all-properties", absent),
            (
                "cd /Common; list net stp all-properties",
                Ok("net stp cist { }\n"),
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        (&*listing.text, &*listing.folder),
        ("net stp cist { }\n", "/Common")
    );
}

/// A shorter read after another failure could give only a part of the objects.
#[test]
fn only_a_refused_option_changes_the_command() {
    for (text, class) in [
        (
            "Syntax Error: unexpected argument \"mssql\"",
            Class::Refused,
        ),
        (
            "01070822:3: Access Denied: User cannot read this.",
            Class::Refused,
        ),
        ("The connection to mcpd has been lost", Class::Refused),
    ] {
        let command = "cd / ; list ltm profile mssql recursive all-properties";
        let problem = list("ltm profile mssql", [(command, Err(text))]).unwrap_err();
        assert_eq!(
            (problem.class, problem.native.text.as_deref()),
            (class, Some(text))
        );
    }
    let lost = "The connection to mcpd has been lost";
    let problem = list(
        "cm cert",
        [
            (
                "cd / ; list cm cert recursive all-properties",
                Err("01020036:3: The requested Trust Certificate File (/recursive) was not found."),
            ),
            ("cd /; list cm cert all-properties", Err(lost)),
        ],
    )
    .unwrap_err();
    assert_eq!(problem.native.text.as_deref(), Some(lost));
}

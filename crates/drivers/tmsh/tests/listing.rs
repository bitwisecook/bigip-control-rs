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

/// The answers of 21.1.0.4 for kinds without folders and for kinds with no
/// object.
#[test]
fn an_empty_kind_and_a_kind_without_folders_are_not_errors() {
    const DNS: &str = "sys dns {\n    description none\n}\n";
    const PROVISION: &str = "sys provision afm { }\nsys provision ltm { }\n";
    for (component, refused, level, text) in [
        (
            "gtm pool a",
            "01020036:3: The requested Pool (A /recursive) was not found.",
            "01020036:3: The requested Pool (*/*) was not found.",
            "",
        ),
        (
            "gtm listener",
            "Unexpected Error: Specified listener does not exist",
            "01020036:3: The requested Virtual Server (*/*) was not found.",
            "",
        ),
        (
            "sys dns",
            "Syntax Error: \"recursive\" unknown property",
            "Syntax Error: \"*/*\" unknown property",
            DNS,
        ),
        (
            "sys provision",
            "01020036:3: The requested module allocation (recursive) was not found.",
            "01020036:3: The requested module allocation (*/*) was not found.",
            PROVISION,
        ),
    ] {
        let driver = TmshDriver::new(Device {
            component,
            refused,
            level,
            text,
        });
        let listing = driver.list_all(&Call::new(), component).unwrap();
        assert_eq!(listing.text, text, "{component}");
    }
}

/// Answers each form of `list` for one component.
struct Device {
    component: &'static str,
    refused: &'static str,
    level: &'static str,
    text: &'static str,
}

impl TmshCarrier for Device {
    fn run(&self, _: &Call, request: &TmshRequest) -> Result<TmshReply, Problem> {
        let command = request.command.as_deref().unwrap();
        let reply = if command == FOLDERS.0 {
            FOLDERS.1
        } else {
            assert!(command.contains(self.component), "{command}");
            match command {
                _ if command.contains(" recursive ") => Err(self.refused),
                _ if command.contains('*') => Err(self.level),
                _ => Ok(self.text),
            }
        };
        Ok(TmshReply {
            stdout: reply.unwrap_or_default().into(),
            stderr: reply.err().unwrap_or_default().into(),
            exit: Some(i32::from(reply.is_err())),
        })
    }
}

#[test]
fn one_object_of_a_component_that_takes_the_option_as_a_name_is_listed() {
    let one = |script: Vec<(&'static str, Result<&'static str, &'static str>)>| {
        let driver = TmshDriver::new(Script(Mutex::new(script)));
        let text = driver.list(&Call::new(), "sys application template", "/Common/a");
        assert!(driver.carrier().0.lock().unwrap().is_empty());
        text
    };
    let with = "cd / ; list sys application template /Common/a all-properties";
    let without = "cd / ; list sys application template /Common/a";
    let option = Err("01020036:3: The requested application template \
                      (/Common/all-properties) was not found.");
    let there = "sys application template Common/a { }\n";
    assert_eq!(
        one(vec![(with, option), (without, Ok(there))]).unwrap(),
        there
    );
    let gone = Err("01020036:3: The requested application template (/Common/a) was not found.");
    for script in [vec![(with, option), (without, gone)], vec![(with, gone)]] {
        assert_eq!(one(script).unwrap_err().class, Class::NotFound);
    }
    let other = Err("01020036:3: The requested application template (/Common/b) was not found.");
    assert_eq!(one(vec![(with, other)]).unwrap_err().class, Class::Refused);
}

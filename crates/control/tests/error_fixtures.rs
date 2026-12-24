// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The one table of error fixtures that goes through every binding:
//! `bindings/tests/errors.json`. Each case is the record of one error, the
//! type that each binding gives it, `retryable`, and the built-in types of
//! errors.md "Built-in base types".
//!
//! The core reads each record back to the same record, so the table and the
//! core agree. With `BIGIP_WRITE_FIXTURES=1`, the test writes the table.

use std::path::PathBuf;
use std::time::Duration;

use bigip_call::{Conflict, InDoubt, Partial, RunRef, Try};
use bigip_control::record::{error, record};
use bigip_control::{Advice, Class, Delivery, Error, Problem};
use serde_json::{Value as Json, json};

fn table() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bindings/tests/errors.json")
}

/// The built-in types of errors.md "Built-in base types": the type, then
/// Python, Ruby, TypeScript, C++, Go and Rust.
type Row = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
);

const BUILTIN: &[Row] = &[
    (
        "InvalidError",
        &["ValueError"],
        &["ArgumentError"],
        "TypeError",
        "std::invalid_argument",
        &[],
        "InvalidInput",
    ),
    (
        "UnsupportedError",
        &[],
        &[],
        "Error",
        "std::system_error",
        &["errors.ErrUnsupported"],
        "Unsupported",
    ),
    (
        "MissingInputError",
        &["LookupError"],
        &["KeyError"],
        "Error",
        "std::runtime_error",
        &[],
        "InvalidInput",
    ),
    (
        "UnauthenticatedError",
        &["PermissionError"],
        &["StandardError"],
        "Error",
        "std::system_error",
        &[],
        "PermissionDenied",
    ),
    (
        "DeniedError",
        &["PermissionError"],
        &["StandardError"],
        "Error",
        "std::system_error",
        &[],
        "PermissionDenied",
    ),
    (
        "NotFoundError",
        &["LookupError"],
        &["KeyError"],
        "Error",
        "std::out_of_range",
        &[],
        "NotFound",
    ),
    (
        "NotLoadedError",
        &["LookupError"],
        &["KeyError"],
        "Error",
        "std::out_of_range",
        &[],
        "NotFound",
    ),
    (
        "ConflictError",
        &[],
        &["StandardError"],
        "Error",
        "std::runtime_error",
        &[],
        "AlreadyExists",
    ),
    (
        "LostRaceError",
        &[],
        &["StandardError"],
        "Error",
        "std::runtime_error",
        &[],
        "AlreadyExists",
    ),
    (
        "UnavailableError",
        &["ConnectionError"],
        &["IOError"],
        "Error",
        "std::system_error",
        &[],
        "ConnectionRefused",
    ),
    (
        "ExhaustedError",
        &[],
        &["StandardError"],
        "Error",
        "std::system_error",
        &[],
        "ResourceBusy",
    ),
    (
        "DeadlineError",
        &[],
        &["StandardError"],
        "Error",
        "std::runtime_error",
        &["context.DeadlineExceeded"],
        "Other",
    ),
    (
        "CancelledError",
        &[],
        &["StandardError"],
        "AbortError",
        "std::system_error",
        &["context.Canceled"],
        "Interrupted",
    ),
    (
        "InDoubtError",
        &[],
        &["StandardError"],
        "Error",
        "std::runtime_error",
        &["bigip.ErrInDoubt"],
        "Other",
    ),
    (
        "PartialError",
        &["ExceptionGroup"],
        &["StandardError"],
        "AggregateError",
        "std::runtime_error",
        &[],
        "Other",
    ),
    (
        "IntegrityError",
        &[],
        &["StandardError"],
        "Error",
        "std::runtime_error",
        &[],
        "InvalidData",
    ),
    (
        "InternalError",
        &["RuntimeError"],
        &["RuntimeError"],
        "Error",
        "std::logic_error",
        &[],
        "Other",
    ),
];

/// The built-in types of each language for one type of the taxonomy.
fn builtin(kind: &str) -> Json {
    let (_, python, ruby, js, cpp, go, rust) = BUILTIN
        .iter()
        .find(|row| row.0 == kind)
        .copied()
        .unwrap_or((
            kind,
            &[],
            &["StandardError"],
            "Error",
            "std::runtime_error",
            &[],
            "Other",
        ));
    json!({"python": python, "ruby": ruby, "js": js, "cpp": cpp, "go": go, "rust": rust})
}

/// Types that no binding may give an error of this type, because a program
/// would try it again: a network failure or a timeout.
fn never(kind: &str) -> Json {
    if kind == "InDoubtError" || kind == "PartialError" {
        json!({
            "python": ["ConnectionError", "TimeoutError", "OSError"],
            "ruby": ["IOError", "Timeout::Error"],
            "js": ["TimeoutError", "AbortError"],
            "go": ["context.DeadlineExceeded", "context.Canceled"],
            "rust": ["TimedOut", "ConnectionReset", "ConnectionRefused"],
        })
    } else {
        json!({})
    }
}

fn base(class: Class, code: &str, message: &str) -> Problem {
    Problem::new(class, code, message)
        .operation("adaptor.commit")
        .target("ltm pool /P/checkout")
        .device("east-a")
        .source("driver:rest")
}

#[expect(clippy::too_many_lines, reason = "one table: a line for each case")]
fn cases() -> Vec<(&'static str, &'static str, Error)> {
    let simple = |class, code: &str| Error::from(base(class, code, "the device said no"));
    let mut unavailable = base(
        Class::Unavailable,
        "bigip.transport.refused",
        "connection refused",
    )
    .delivered(Delivery::NotSent);
    unavailable.native.attempts = vec![
        Try {
            at: 1_797_000_000_000,
            class: Class::Unavailable,
            delivery: Delivery::NotSent,
            code: "bigip.transport.refused".into(),
        },
        Try {
            at: 1_797_000_000_100,
            class: Class::Unavailable,
            delivery: Delivery::NotSent,
            code: "bigip.transport.refused".into(),
        },
    ];
    let lost = base(
        Class::Unavailable,
        "bigip.transport.lost-reply",
        "the connection closed before the reply",
    )
    .delivered(Delivery::MaybeDelivered);
    let mut refused = base(Class::Refused, "bigip.rest.400", "the device replied 400")
        .delivered(Delivery::Answered);
    refused.native.status = Some(400);
    refused.native.message_id = Some("0000abcd".into());
    refused.native.text = Some("a value is not valid".into());
    let mut exhausted = base(Class::Exhausted, "bigip.rest.429", "the device replied 429")
        .delivered(Delivery::Answered);
    exhausted.retry = Advice::AfterDelay(Duration::from_secs(30));
    let stale = base(
        Class::Stale,
        "bigip.preview.changed",
        "the baseline changed after the plan",
    );
    let caused = base(
        Class::Integrity,
        "bigip.audit.integrity",
        "the readback does not agree",
    )
    .caused_by(base(
        Class::NotFound,
        "bigip.rest.404",
        "the device replied 404",
    ));
    vec![
        (
            "invalid",
            "InvalidError",
            simple(Class::Invalid, "bigip.units.field"),
        ),
        (
            "unsupported",
            "UnsupportedError",
            simple(Class::Unsupported, "bigip.qualify.capability"),
        ),
        (
            "missing-input",
            "MissingInputError",
            simple(Class::MissingInput, "bigip.secret.not-found"),
        ),
        (
            "unauthenticated",
            "UnauthenticatedError",
            simple(Class::Unauthenticated, "bigip.rest.401"),
        ),
        (
            "denied",
            "DeniedError",
            simple(Class::Denied, "bigip.access.not-in-role"),
        ),
        (
            "not-found",
            "NotFoundError",
            simple(Class::NotFound, "bigip.rest.404"),
        ),
        (
            "not-loaded",
            "NotLoadedError",
            simple(Class::Invalid, "bigip.view.not-loaded"),
        ),
        (
            "conflict",
            "ConflictError",
            simple(Class::Conflict, "bigip.lock.held"),
        ),
        (
            "lost-race",
            "LostRaceError",
            Error::Conflict(Box::new(Conflict {
                problem: base(
                    Class::Conflict,
                    "bigip.fence.lost-race",
                    "another attempt won the fence",
                ),
                winner: Some("run-7.2".into()),
            })),
        ),
        ("stale", "StaleError", Error::from(stale)),
        ("refused", "RefusedError", Error::from(refused)),
        (
            "unavailable-not-sent",
            "UnavailableError",
            Error::from(unavailable),
        ),
        (
            "unavailable-lost",
            "UnavailableError",
            Error::from(lost.clone()),
        ),
        ("exhausted", "ExhaustedError", Error::from(exhausted)),
        (
            "deadline",
            "DeadlineError",
            simple(Class::Deadline, "bigip.run.deadline"),
        ),
        (
            "cancelled",
            "CancelledError",
            simple(Class::Cancelled, "bigip.call.cancelled"),
        ),
        (
            "in-doubt",
            "InDoubtError",
            Error::InDoubt(Box::new(InDoubt {
                run: RunRef("run-5960e00da0bef2c5".into()),
                attempt: "run-5960e00da0bef2c5.7".into(),
                last_attempt: lost.step(bigip_call::RetryClass::Once),
            })),
        ),
        (
            "partial",
            "PartialError",
            Error::Partial(Box::new(Partial {
                problem: base(
                    Class::Unavailable,
                    "bigip.estate.partial",
                    "east-b refused after the decision",
                ),
                outcomes: vec![
                    ("east-a".into(), None),
                    (
                        "east-b".into(),
                        Some(simple(Class::Unavailable, "bigip.transport.refused")),
                    ),
                ],
            })),
        ),
        (
            "integrity-with-cause",
            "IntegrityError",
            Error::from(caused),
        ),
        (
            "internal",
            "InternalError",
            simple(Class::Internal, "bigip.c.panic"),
        ),
    ]
}

fn fixture() -> Json {
    let cases: Vec<Json> = cases()
        .into_iter()
        .map(|(name, kind, error)| {
            json!({
                "name": name,
                "type": kind,
                "retryable": error.retryable(),
                "record": record(&error),
                "builtin": builtin(kind),
                "never": never(kind),
            })
        })
        .collect();
    json!({
        "about": "The one table of error fixtures for every binding: errors.md Tests. Written by crates/control/tests/error_fixtures.rs with BIGIP_WRITE_FIXTURES=1.",
        "cases": cases,
    })
}

#[test]
fn the_table_of_error_fixtures_is_current() {
    let made = serde_json::to_string_pretty(&fixture()).unwrap() + "\n";
    if std::env::var_os("BIGIP_WRITE_FIXTURES").is_some() {
        std::fs::write(table(), &made).unwrap();
    }
    let kept = std::fs::read_to_string(table()).unwrap_or_default();
    assert!(
        kept == made,
        "run with BIGIP_WRITE_FIXTURES=1 to write the table"
    );
}

#[test]
fn each_record_reads_back_to_the_same_error() {
    for (name, kind, original) in cases() {
        let written = record(&original);
        let read = error(&written);
        assert_eq!(read, original, "{name}");
        assert_eq!(record(&read), written, "{name}");
        assert_eq!(read.retryable(), original.retryable(), "{name}");
        // The record in its envelope reads back too.
        let envelope = bigip_control::record::envelope(&original);
        assert_eq!(envelope["version"], 1);
        assert_eq!(error(&envelope), original, "{name}");
        // Never retryable by type.
        if kind == "InDoubtError" || kind == "PartialError" {
            assert!(!read.retryable(), "{name}");
            let io = std::io::Error::from(read);
            assert_eq!(io.kind(), std::io::ErrorKind::Other, "{name}");
        }
    }
}

#[test]
fn each_error_has_the_io_kind_of_the_table() {
    for (name, kind, error) in cases() {
        let expected = builtin(kind)["rust"].as_str().unwrap().to_owned();
        let expected = if name == "unavailable-lost" {
            "ConnectionReset".to_owned()
        } else {
            expected
        };
        let io = std::io::Error::from(error);
        assert_eq!(format!("{:?}", io.kind()), expected, "{name}");
    }
}

#[test]
fn a_network_error_keeps_its_name_in_the_record() {
    use std::io::ErrorKind;
    let problem = |kind| {
        Problem::new(
            Class::Unavailable,
            "bigip.transport.not-sent",
            "no connection",
        )
        .os_error(kind)
    };
    let refused = Error::from(problem(ErrorKind::ConnectionRefused));
    let written = record(&refused);
    assert_eq!(written["native"]["os_error"], "ECONNREFUSED");
    assert_eq!(error(&written), refused);
    assert_eq!(
        std::io::Error::from(refused).kind(),
        ErrorKind::ConnectionRefused
    );
    // A record without a network error has no such field.
    let other = record(&Error::from(problem(ErrorKind::NotFound)));
    assert!(other["native"].get("os_error").is_none());
}

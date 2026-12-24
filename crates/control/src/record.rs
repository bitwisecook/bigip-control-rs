// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The record of an error, as the bindings give it: the fields of
//! errors.md "Structured fields", with the same names in every language.
//!
//! [`record`] writes it, and [`error`] reads it back, so an error can cross a
//! process or the bridge and keep its type, fields and cause chain. The
//! shared fixtures of the bindings are records.

use std::time::Duration;

use serde_json::{Value as Json, json};

use crate::{Advice, Class, Delivery, Error, Problem};
use bigip_call::{Conflict, InDoubt, Native, Partial, Refused, RetryClass, RunRef, Try};

/// The version of the record.
pub const VERSION: u64 = 1;

fn advice(retry: Advice) -> Json {
    let (name, seconds) = match retry {
        Advice::Never => ("never", None),
        Advice::Refresh => ("refresh", None),
        Advice::AfterDelay(delay) => ("after-delay", Some(delay.as_secs())),
        Advice::InspectAttempt => ("inspect-attempt", None),
        Advice::OperatorAction => ("operator-action", None),
    };
    json!({"advice": name, "seconds": seconds})
}

fn advice_of(value: &Json) -> Advice {
    match value["advice"].as_str().or_else(|| value.as_str()) {
        Some("refresh") => Advice::Refresh,
        Some("after-delay") => {
            Advice::AfterDelay(Duration::from_secs(value["seconds"].as_u64().unwrap_or(1)))
        }
        Some("inspect-attempt") => Advice::InspectAttempt,
        Some("operator-action") => Advice::OperatorAction,
        _ => Advice::Never,
    }
}

fn delivery_of(text: &str) -> Delivery {
    match text {
        "not-sent" => Delivery::NotSent,
        "answered" => Delivery::Answered,
        _ => Delivery::MaybeDelivered,
    }
}

fn problem_json(kind: &str, problem: &Problem, retryable: bool) -> Json {
    let mut out = json!({
        "kind": kind,
        "class": problem.class.as_str(),
        "code": problem.code,
        "message": problem.explained(),
        "retry": advice(problem.retry),
        "delivery": problem.delivery.as_str(),
        "retryable": retryable,
        "retry_class": problem.retry_class.map(RetryClass::as_str),
        "operation": problem.operation.as_deref().map(|name| json!({"name": name})),
        "target": problem.target.as_deref().map(|object| json!({"object": object})),
        "device": problem.native.device.as_deref().map(|authority| json!({"authority": authority})),
        "source": problem.native.source,
        "native": {
            "status": problem.native.status,
            "message_id": problem.native.message_id,
            "text": problem.native.text,
        },
        "attempts": problem.native.attempts.iter().map(|t| json!({
            "at": t.at,
            "class": t.class.as_str(),
            "delivery": t.delivery.as_str(),
            "code": t.code,
        })).collect::<Vec<_>>(),
        "cause": problem.cause.as_deref().map(|cause| problem_json("error", cause, false)),
    });
    if let Some(name) = &problem.native.os_error {
        out["native"]["os_error"] = json!(name);
    }
    out
}

/// The record of an error: the fields that every binding gives, as JSON.
#[must_use]
pub fn record(error: &Error) -> Json {
    match error {
        Error::InDoubt(doubt) => {
            let mut out = problem_json("in-doubt", &doubt.last_attempt, false);
            out["run"] = json!(doubt.run.0);
            out["attempt"] = json!(doubt.attempt);
            out["operation"] = json!({
                "name": doubt.last_attempt.operation,
                "attempt": doubt.attempt,
            });
            out["last_attempt"] = json!({
                "class": doubt.last_attempt.class.as_str(),
                "delivery": doubt.last_attempt.delivery.as_str(),
                "code": doubt.last_attempt.code,
            });
            out
        }
        Error::Conflict(conflict) => {
            let kind = if conflict.lost_race().is_some() {
                "lost-race"
            } else {
                "error"
            };
            let mut out = problem_json(kind, &conflict.problem, error.retryable());
            out["winner"] = json!(conflict.winner);
            out
        }
        Error::Refused(refused) => {
            let mut out = problem_json("error", &refused.problem, error.retryable());
            out["step"] = json!(refused.step);
            out
        }
        Error::Partial(partial) => {
            let mut out = problem_json("partial", &partial.problem, false);
            out["outcomes"] = partial
                .outcomes
                .iter()
                .map(|(name, e)| json!([name, e.as_ref().map(record)]))
                .collect();
            out
        }
        Error::Cancelled(problem)
            if problem.code == WAIT_TIMEOUT || problem.code == WAIT_CANCELLED =>
        {
            let mut out = problem_json("error", problem, error.retryable());
            out["run"] = json!(problem.target);
            out
        }
        other => problem_json("error", other.problem(), other.retryable()),
    }
}

/// The record in its envelope, as the protocol carries it.
#[must_use]
pub fn envelope(error: &Error) -> Json {
    json!({"version": VERSION, "error": record(error)})
}

fn text(value: &Json) -> Option<Box<str>> {
    value.as_str().map(Into::into)
}

fn problem_of(value: &Json) -> Problem {
    let mut problem = Problem::new(
        Class::parse(value["class"].as_str().unwrap_or_default()),
        value["code"].as_str().unwrap_or_default(),
        value["message"].as_str().unwrap_or_default(),
    );
    problem.retry = advice_of(&value["retry"]);
    problem.delivery = delivery_of(value["delivery"].as_str().unwrap_or_default());
    problem.retry_class = value["retry_class"].as_str().and_then(RetryClass::parse);
    problem.operation = text(&value["operation"]["name"]).or_else(|| text(&value["operation"]));
    problem.target = text(&value["target"]["object"]).or_else(|| text(&value["target"]));
    let native = &value["native"];
    problem.native = Box::new(Native {
        status: native["status"]
            .as_u64()
            .and_then(|s| u16::try_from(s).ok()),
        message_id: native["message_id"].as_str().map(str::to_owned),
        text: native["text"].as_str().map(str::to_owned),
        os_error: text(&native["os_error"]),
        attempts: value["attempts"].as_array().map_or_else(Vec::new, |tries| {
            tries
                .iter()
                .map(|t| Try {
                    at: t["at"].as_u64().unwrap_or_default(),
                    class: Class::parse(t["class"].as_str().unwrap_or_default()),
                    delivery: delivery_of(t["delivery"].as_str().unwrap_or_default()),
                    code: t["code"].as_str().unwrap_or_default().to_owned(),
                })
                .collect()
        }),
        device: text(&value["device"]["authority"]),
        source: text(&value["source"]),
    });
    // The record has the text of the device in its message too.
    let shown = format!(": {}", problem.device_text());
    if let Some(start) = problem.message.strip_suffix(&shown).map(str::len) {
        problem.message.truncate(start);
    }
    if value["cause"].is_object() {
        problem.cause = Some(Box::new(problem_of(&value["cause"])));
    }
    problem
}

/// The error of a record, or of a record in its envelope: the same type,
/// fields and cause chain as the error that [`record`] wrote.
#[must_use]
pub fn error(value: &Json) -> Error {
    let value = if value["error"].is_object() {
        &value["error"]
    } else {
        value
    };
    let problem = problem_of(value);
    match value["kind"].as_str().unwrap_or("error") {
        "in-doubt" => Error::InDoubt(Box::new(InDoubt {
            run: RunRef(value["run"].as_str().unwrap_or_default().to_owned()),
            attempt: value["attempt"].as_str().unwrap_or_default().to_owned(),
            last_attempt: problem,
        })),
        "partial" => Error::Partial(Box::new(Partial {
            problem,
            outcomes: value["outcomes"].as_array().map_or_else(Vec::new, |items| {
                items
                    .iter()
                    .map(|item| {
                        let name = item[0].as_str().unwrap_or_default().to_owned();
                        let failure = item[1].is_object().then(|| error(&item[1]));
                        (name, failure)
                    })
                    .collect()
            }),
        })),
        "lost-race" => Error::Conflict(Box::new(Conflict {
            problem,
            winner: value["winner"].as_str().map(str::to_owned),
        })),
        _ if problem.class == Class::Refused => Error::Refused(Box::new(Refused {
            step: value["step"].as_str().map(str::to_owned),
            problem,
        })),
        _ if problem.class == Class::Conflict => Error::Conflict(Box::new(Conflict {
            problem,
            winner: value["winner"].as_str().map(str::to_owned),
        })),
        _ => Error::from(problem),
    }
}

/// The code of a wait that ended at its limit. The class is `cancelled`,
/// because the limit ends the wait and never the run: a deadline of the run
/// is a different thing.
pub const WAIT_TIMEOUT: &str = "bigip.wait.timeout";

/// The code of a wait that the program cancelled. As with
/// [`WAIT_TIMEOUT`], the class is `cancelled`, the run of the wait, if it was
/// admitted, continues, and the record names it.
pub const WAIT_CANCELLED: &str = "bigip.wait.cancelled";

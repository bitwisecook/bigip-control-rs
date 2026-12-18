// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The record of an error, as the bindings give it.

use serde_json::{Value as Json, json};

use crate::{Advice, Error, Problem};

fn advice(problem: &Problem) -> &'static str {
    match problem.retry {
        Advice::Never => "never",
        Advice::Refresh => "refresh",
        Advice::AfterDelay(_) => "after-delay",
        Advice::InspectAttempt => "inspect-attempt",
        Advice::OperatorAction => "operator-action",
    }
}

fn problem_json(kind: &str, problem: &Problem, retryable: bool) -> Json {
    json!({
        "kind": kind,
        "class": problem.class.as_str(),
        "code": problem.code,
        "message": problem.message,
        "retry": advice(problem),
        "delivery": problem.delivery.as_str(),
        "retryable": retryable,
        "operation": problem.operation,
        "target": problem.target,
        "native": {
            "status": problem.native.status,
            "message_id": problem.native.message_id,
            "text": problem.native.text,
        },
    })
}

/// The record of an error: the fields that every binding gives, as JSON.
#[must_use]
pub fn record(error: &Error) -> Json {
    match error {
        Error::InDoubt(doubt) => {
            let mut out = problem_json("in-doubt", &doubt.last_attempt, false);
            out["run"] = json!(doubt.run.0);
            out["attempt"] = json!(doubt.attempt);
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

/// The code of a wait that ended at its limit. The class is `cancelled`,
/// because the limit ends the wait and never the run: a deadline of the run
/// is a different thing.
pub const WAIT_TIMEOUT: &str = "bigip.wait.timeout";

/// The code of a wait that the program cancelled. As with
/// [`WAIT_TIMEOUT`], the class is `cancelled`, the run of the wait, if it was
/// admitted, continues, and the record names it.
pub const WAIT_CANCELLED: &str = "bigip.wait.cancelled";

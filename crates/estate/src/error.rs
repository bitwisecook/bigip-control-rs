// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use crate::{Question, Violation};

/// Why an estate, a snapshot or a placement is not possible.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The text form has a fault.
    #[error("line {line}: {message}")]
    Text { line: usize, message: String },
    /// A function of the user failed, or its answer has the wrong type.
    #[error("function {name} ({point}): {source}")]
    Function {
        name: String,
        /// The place that asked, such as `role where`.
        point: String,
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The host must answer these questions, and then try again.
    #[error("{} questions wait for an answer", .0.len())]
    Asks(Vec<Question>),
    /// The definition or the request has faults. Each fault is one line.
    #[error("{0}")]
    Invalid(String),
    /// The rules found faults.
    #[error("{}", lines(.0))]
    Rules(Vec<Violation>),
}

impl Error {
    pub(crate) fn invalid<T>(message: impl Into<String>) -> Result<T, Self> {
        Err(Self::Invalid(message.into()))
    }
}

fn lines(violations: &[Violation]) -> String {
    let messages: Vec<_> = violations
        .iter()
        .map(|violation| violation.message.as_str())
        .collect();
    messages.join("\n")
}

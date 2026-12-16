// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The text of an error, for an interface that can carry only text.

use std::{error::Error, fmt};

/// An error and all its causes as one line of text.
///
/// The errors of these packages give their cause through [`Error::source`], and
/// their own text does not repeat it.
#[derive(Debug)]
pub struct Report<'a>(&'a (dyn Error + 'a));

impl<'a> Report<'a> {
    /// Makes the text for `error`.
    #[must_use]
    pub fn new(error: &'a (dyn Error + 'a)) -> Self {
        Self(error)
    }
}

impl fmt::Display for Report<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)?;
        let mut cause = self.0.source();
        while let Some(error) = cause {
            write!(formatter, ": {error}")?;
            cause = error.source();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("the read failed")]
    struct Outer(#[source] std::io::Error);

    #[test]
    fn a_report_names_each_cause_one_time() {
        let error = Outer(std::io::Error::other("connection refused"));
        assert_eq!(error.to_string(), "the read failed");
        assert_eq!(
            Report::new(&error).to_string(),
            "the read failed: connection refused"
        );
    }
}

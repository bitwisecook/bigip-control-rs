// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmctl driver. It runs tmctl in the shell of the device and reads its
//! CSV output into [`Rows`]: the names of the columns and a text value for
//! each column of each row.
//! tmctl merges the segments itself, so the rows have no merge rules.
//!
//! tmctl has no tmsh or REST command, so the driver needs a [`ShellCarrier`]:
//! SSH with a bash login, `run util bash -c` with a tmsh login, or shell
//! over REST. Only an administrator has one. The driver does not know which
//! carrier it has. It holds no semantic logic.

use bigip_call::{Advice, Call, Class, Delivery, Native, Problem};
use bigip_transport::{ShellCarrier, ShellReply, ShellRequest};

/// The rows of one table, as tmctl prints them. CSV gives no merge rule, so
/// a column is only its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    /// The name of the table.
    pub table: String,
    /// The names of the columns.
    pub columns: Vec<String>,
    /// The rows. Each row has one value for each column.
    pub rows: Vec<Vec<String>>,
}

impl Rows {
    /// The position of a column.
    #[must_use]
    pub fn position(&self, column: &str) -> Option<usize> {
        self.columns.iter().position(|name| name == column)
    }

    /// The value of a column in a row.
    #[must_use]
    pub fn get(&self, row: usize, column: &str) -> Option<&str> {
        let at = self.position(column)?;
        self.rows.get(row)?.get(at).map(String::as_str)
    }
}

/// What one tmctl command reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// One table. Without it, every table, as `-a` gives.
    pub table: Option<String>,
    /// The directory of segments to subscribe to, as `-d` gives. Without it,
    /// tmctl reads its default directory.
    pub directory: Option<String>,
    /// Leave intermediate keys out of the key, as `-I` does.
    pub ignore_intermediate_keys: bool,
}

impl Query {
    /// Every table.
    #[must_use]
    pub fn all() -> Self {
        Self::default()
    }

    /// One table.
    #[must_use]
    pub fn table(name: &str) -> Self {
        Self {
            table: Some(name.into()),
            ..Self::default()
        }
    }

    /// Subscribes to a directory of segments.
    #[must_use]
    pub fn directory(mut self, directory: &str) -> Self {
        self.directory = Some(directory.into());
        self
    }

    /// The command line.
    ///
    /// # Errors
    /// `invalid` for a table or a directory with a character that the shell
    /// would read, or that starts with `-`.
    pub fn command(&self) -> Result<String, Problem> {
        let mut command = String::from("tmctl -c");
        if let Some(directory) = &self.directory {
            command.push_str(" -d ");
            command.push_str(word(directory)?);
        }
        if self.ignore_intermediate_keys {
            command.push_str(" -I");
        }
        match &self.table {
            Some(table) => {
                command.push(' ');
                command.push_str(word(table)?);
            }
            None => command.push_str(" -a"),
        }
        Ok(command)
    }
}

/// A name or a path that the shell reads as one word, without quotes.
fn word(text: &str) -> Result<&str, Problem> {
    let plain = !text.is_empty()
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'/' | b'-'));
    if plain {
        Ok(text)
    } else {
        let mut problem = Problem::new(
            Class::Invalid,
            "bigip.tmctl.name",
            format!("{text:?} is not a table or a directory that tmctl can read"),
        );
        problem.retry = Advice::Never;
        Err(problem)
    }
}

/// The native steps of this layer, with their retry classes from the
/// error part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A read of a table.
    pub const READ: Step = Step::new("tmctl:read", RetryClass::Read);

    /// Every step.
    pub const ALL: &[Step] = &[READ];
}

/// The tmctl driver over one shell carrier.
#[derive(Debug)]
pub struct TmctlDriver<C> {
    carrier: C,
}

impl<C: ShellCarrier> TmctlDriver<C> {
    /// A driver over the carrier.
    pub fn new(carrier: C) -> Self {
        Self { carrier }
    }

    /// The carrier.
    pub fn carrier(&self) -> &C {
        &self.carrier
    }

    /// Reads the tables of a query.
    ///
    /// # Errors
    /// `invalid` for an invalid query, a missing exit status, or output that
    /// is not UTF-8 CSV. A nonzero exit status is a refusal. A transport
    /// problem keeps its delivery.
    pub fn read(&self, call: &Call, query: &Query) -> Result<Vec<Rows>, Problem> {
        let command = query.command()?;
        let reply = self.run(call, &ShellRequest::new(command))?;
        let text = std::str::from_utf8(&reply.stdout).map_err(|error| {
            not_csv(
                query.table.as_deref().unwrap_or("tmctl"),
                &error.to_string(),
            )
            .delivered(Delivery::Answered)
        })?;
        let rows = match &query.table {
            Some(table) => parse_table(table, text).map(|rows| vec![rows]),
            None => parse_all(text),
        };
        rows.map_err(|problem| problem.delivered(Delivery::Answered))
    }

    /// Reads one table.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn table(&self, call: &Call, query: &Query) -> Result<Rows, Problem> {
        let name = query.table.clone().ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.tmctl.name",
                "the query names no table",
            )
        })?;
        self.read(call, query)?
            .pop()
            .ok_or_else(|| Problem::new(Class::NotFound, "bigip.tmctl.table", name))
    }

    /// Runs one command. A read can be sent again when the device did not
    /// get it.
    fn run(&self, call: &Call, request: &ShellRequest) -> Result<ShellReply, Problem> {
        let mut tries = bigip_call::Retrying::new(call, steps::READ.class);
        loop {
            call.check()?;
            match self.carrier.run(call, request) {
                Ok(reply) => {
                    return match reply.exit {
                        Some(0) => Ok(reply),
                        Some(_) => Err(native_error(&reply).source("driver:tmctl")),
                        None => Err(Problem::new(
                            Class::Invalid,
                            "bigip.tmctl.output",
                            "tmctl did not give a command exit status",
                        )
                        .delivered(Delivery::Answered)
                        .source("driver:tmctl")),
                    };
                }
                Err(problem) => {
                    if !tries.again(&problem, None) {
                        return Err(tries.fail(problem).source("driver:tmctl"));
                    }
                }
            }
        }
    }
}

/// The native error of a tmctl command that exited with an error.
#[must_use]
pub fn native_error(reply: &ShellReply) -> Problem {
    let text = if reply.stderr.is_empty() {
        &reply.stdout
    } else {
        &reply.stderr
    };
    let text = String::from_utf8_lossy(text).trim().to_owned();
    Problem::new(
        Class::Refused,
        "bigip.tmctl.error",
        "tmctl refused the request",
    )
    .step(steps::READ.class)
    .delivered(Delivery::Answered)
    .native(Native {
        status: None,
        message_id: None,
        text: Some(text),
        ..Native::default()
    })
}

fn not_csv(table: &str, message: &str) -> Problem {
    let mut problem = Problem::new(
        Class::Invalid,
        "bigip.tmctl.output",
        format!("the output of {table} is not CSV: {message}"),
    );
    problem.retry = Advice::Never;
    problem
}

/// Reads the CSV of one table: a line of column names, then one line for
/// each row. tmctl does not quote a value, so a row with another number of
/// values than the header is refused, not guessed.
///
/// # Errors
/// `invalid` for output with no header, or a row of another length.
pub fn parse_table(table: &str, text: &str) -> Result<Rows, Problem> {
    // tmctl does not quote, so a `"` is part of a value.
    let mut reader = csv::ReaderBuilder::new()
        .quoting(false)
        .from_reader(text.as_bytes());
    let columns: Vec<String> = reader
        .headers()
        .map_err(|error| not_csv(table, &error.to_string()))?
        .iter()
        .map(str::to_owned)
        .collect();
    if columns.is_empty() {
        return Err(not_csv(table, "it has no line of column names"));
    }
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|error| match error.kind() {
            csv::ErrorKind::UnequalLengths {
                expected_len, len, ..
            } => not_csv(
                table,
                &format!("a row has {len} values for {expected_len} columns"),
            ),
            _ => not_csv(table, &error.to_string()),
        })?;
        rows.push(record.iter().map(str::to_owned).collect());
    }
    Ok(Rows {
        table: table.into(),
        columns,
        rows,
    })
}

/// Reads the CSV of every table, as `-a` gives it: for each table, its name,
/// a line of `=` of the same length, an empty line, and then its CSV up to
/// the next empty line.
///
/// # Errors
/// As [`parse_table`].
pub fn parse_all(text: &str) -> Result<Vec<Rows>, Problem> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let title = lines[at];
        let underline = lines.get(at + 1).copied().unwrap_or_default();
        let titled = !title.is_empty()
            && underline.len() == title.len()
            && underline.bytes().all(|b| b == b'=');
        if !titled {
            at += 1;
            continue;
        }
        at += 2;
        while lines.get(at).is_some_and(|line| line.is_empty()) {
            at += 1;
        }
        let start = at;
        while lines.get(at).is_some_and(|line| !line.is_empty()) {
            at += 1;
        }
        out.push(parse_table(title, &lines[start..at].join("\n"))?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The tmstat driver. It reads the statistics segments of a device as files,
//! without a process on the device, so it also reads a segment that was saved
//! earlier.
//!
//! Each segment describes its own tables and columns. The driver reads that
//! description, the rows of each table and the value of each column by its
//! type. It merges the rows of several segments with the rule of each column,
//! in the order of the segments, as tmctl does. It gives raw rows, with no
//! kinds and no units: the adaptor joins them to objects through the
//! catalogue.
//!
//! [`Rows`] is the one raw form of a table. The tmctl driver gives the same
//! type, so a row from tmctl and a row from a segment are equal when the
//! device state is equal.

mod format;
mod merge;
mod segment;
#[cfg(any(test, feature = "writer"))]
pub mod writer;

use bigip_call::{Call, Problem};
use bigip_transport::ByteSource;

pub use format::general;
pub use merge::{Options, merge};
pub use segment::{
    Category, Cell, Column, ColumnType, LINE, Label, MAGIC, Rule, SLAB, Segment, Table, VERSION,
};

/// One column of [`Rows`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowColumn {
    /// The name, such as `counters.pkts_in`.
    pub name: String,
    /// The merge rule, where the source gives it. A segment gives it, and
    /// tmctl does not.
    pub rule: Option<Rule>,
}

/// The rows of one table, with each value as text in the form that tmctl
/// prints in CSV.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    /// The name of the table.
    pub table: String,
    /// The columns.
    pub columns: Vec<RowColumn>,
    /// The rows. Each row has one value for each column.
    pub rows: Vec<Vec<String>>,
}

impl Rows {
    /// The position of a column.
    #[must_use]
    pub fn position(&self, column: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name == column)
    }

    /// The value of a column in a row.
    #[must_use]
    pub fn get(&self, row: usize, column: &str) -> Option<&str> {
        let at = self.position(column)?;
        self.rows.get(row)?.get(at).map(String::as_str)
    }

    /// The rows as CSV: a line of column names, then a line for each row.
    #[must_use]
    pub fn to_csv(&self) -> String {
        // As tmctl does, the values go without quotes.
        let mut writer = csv::WriterBuilder::new()
            .quote_style(csv::QuoteStyle::Never)
            .flexible(true)
            .from_writer(Vec::new());
        let names = self.columns.iter().map(|c| c.name.as_str());
        // A write to memory does not fail.
        let _ = writer.write_record(names);
        for row in &self.rows {
            let _ = writer.write_record(row);
        }
        let bytes = writer.into_inner().unwrap_or_default();
        String::from_utf8(bytes).unwrap_or_default()
    }

    /// The same rows without the merge rules, as tmctl gives them.
    #[must_use]
    pub fn without_rules(mut self) -> Self {
        for column in &mut self.columns {
            column.rule = None;
        }
        self
    }
}

/// How fresh the bytes of a source are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    /// A saved file, such as a snapshot or a merged file, which the device
    /// writes under another name and then renames. One read is complete. A
    /// segment that a writer was changing when it was saved is refused.
    Saved,
    /// A segment that a process writes while the driver reads it. A writer
    /// sets a flag during a change of structure and then raises the
    /// generation. The driver reads again until the flag is clear and the
    /// generation is the same before and after, up to `attempts` times.
    /// Counters change in place, so each value is as new as its read.
    Live {
        /// The most reads of the whole segment.
        attempts: u32,
    },
}

/// The largest segment that [`read`] accepts.
pub const LIMIT: u64 = 256 * 1024 * 1024;

/// Reads one segment from its source.
///
/// # Errors
/// The problem of the source; `invalid` for bytes that are not a segment;
/// `unsupported` for another format version; `stale` for a saved segment that
/// a writer was changing, or a live segment that changed during each read.
pub fn read(
    call: &Call,
    source: &dyn ByteSource,
    freshness: Freshness,
) -> Result<Segment, Problem> {
    segment::read(call, source, freshness, LIMIT)
}

/// Reads several segments, such as the segment of each TMM, in the order of
/// the sources. The order is the order of the merge.
///
/// # Errors
/// As [`read`], for the first source that fails.
pub fn read_all(
    call: &Call,
    sources: &[&dyn ByteSource],
    freshness: Freshness,
) -> Result<Vec<Segment>, Problem> {
    sources
        .iter()
        .map(|source| read(call, *source, freshness))
        .collect()
}

#[cfg(test)]
mod tests;

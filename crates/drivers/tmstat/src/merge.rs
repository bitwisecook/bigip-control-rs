// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The merge of rows with the same key, in one segment or in several.
//!
//! Rows with the same bytes in each key column are one group. The first row
//! of a group, in the order of the segments and then of the rows of each
//! segment, stays whole; each later row merges into it with the rule of each
//! column. A table with no key column merges into one row. A table whose
//! columns are all keys does not merge.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use bigip_call::Problem;

use crate::format::{signed, unsigned};
use crate::segment::invalid;
use crate::{Column, ColumnType, RowColumn, Rows, Rule, Segment, Table};

/// How to merge and print rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Leave intermediate keys out of the key, as `tmctl -I` does.
    pub ignore_intermediate_keys: bool,
    /// Also print hidden columns.
    pub hidden: bool,
}

/// The rows of one table in several segments, merged by key in the order of
/// the segments. The first segment that has the table gives its columns. A
/// later segment with other offsets gives its values by column name.
///
/// The result is `None` when no segment has the table. The tables of the
/// segment itself, whose names start with a full stop, do not merge.
///
/// # Errors
/// `invalid` for an inconsistent structure or incompatible definitions
/// of a column across segments, a sum over a column of a size other than
/// 1, 2, 4 or 8 bytes, or a `newest` column with no preceding `max` timestamp.
pub fn merge(segments: &[Segment], table: &str, options: Options) -> Result<Option<Rows>, Problem> {
    let Some(layout) = segments.iter().find_map(|segment| segment.table(table)) else {
        return Ok(None);
    };
    let size = usize::from(layout.row_size);
    let mut rows = Vec::new();
    for segment in segments {
        let Some(own) = segment.table(table) else {
            continue;
        };
        let same = own.columns == layout.columns;
        let mut copies = Vec::new();
        if !same {
            for column in &layout.columns {
                let Some(source) = own.column(&column.name) else {
                    continue;
                };
                if (source.size, source.kind, source.rule, source.dropped)
                    != (column.size, column.kind, column.rule, column.dropped)
                {
                    return Err(invalid(format!(
                        "segments disagree on the layout of {table}.{}",
                        column.name
                    )));
                }
                let length = usize::from(column.size);
                let from = usize::from(source.offset);
                let to = usize::from(column.offset);
                copies.push((from..from + length, to..to + length));
            }
        }
        for stored in segment.rows_of(own)? {
            let mut row = vec![0u8; size];
            if same {
                let length = size.min(stored.len());
                row[..length].copy_from_slice(&stored[..length]);
            } else {
                for (from, to) in &copies {
                    row[to.clone()].copy_from_slice(&stored[from.clone()]);
                }
            }
            rows.push(row);
        }
    }
    let rows = if table.starts_with('.') {
        rows
    } else {
        merged(layout, rows, options)?
    };
    let shown: Vec<&Column> = layout
        .columns
        .iter()
        .filter(|c| !c.dropped && (options.hidden || c.kind != ColumnType::Hidden))
        .collect();
    Ok(Some(Rows {
        table: table.into(),
        columns: shown
            .iter()
            .map(|c| RowColumn {
                name: c.name.clone(),
                rule: Some(c.rule),
            })
            .collect(),
        rows: rows
            .iter()
            .map(|row| shown.iter().map(|c| c.text(row)).collect())
            .collect(),
    }))
}

fn merged(table: &Table, rows: Vec<Vec<u8>>, options: Options) -> Result<Vec<Vec<u8>>, Problem> {
    let live: Vec<&Column> = table.columns.iter().filter(|c| !c.dropped).collect();
    if live.iter().all(|c| c.rule.is_key()) {
        return Ok(rows);
    }
    let keys: Vec<&Column> = live
        .iter()
        .copied()
        .filter(|c| {
            c.rule == Rule::Key
                || (c.rule == Rule::IntermediateKey && !options.ignore_intermediate_keys)
        })
        .collect();
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut groups: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
    for row in rows {
        let key: Vec<u8> = keys.iter().flat_map(|c| c.bytes(&row)).copied().collect();
        if let Some(&at) = groups.get(&key) {
            merge_into(&mut out[at], &row, &live)?;
        } else {
            groups.insert(key, out.len());
            out.push(row);
        }
    }
    Ok(out)
}

/// Merges a later row into the first row of its group, column by column.
fn merge_into(first: &mut [u8], later: &[u8], columns: &[&Column]) -> Result<(), Problem> {
    // A `max` timestamp column tells whether the later row is newer, for
    // each `newest` column after it.
    let mut stamped = false;
    let mut newer = false;
    for column in columns {
        let at = usize::from(column.offset);
        let size = usize::from(column.size);
        let range = at..at + size;
        match column.rule {
            Rule::Or => {
                for (to, from) in first[range].iter_mut().zip(&later[at..at + size]) {
                    *to |= from;
                }
            }
            Rule::Sum => {
                let (Some(a), Some(b)) = (
                    unsigned(&first[range.clone()]),
                    unsigned(&later[range.clone()]),
                ) else {
                    return Err(invalid(format!(
                        "the sum of {} is over {size} bytes",
                        column.name
                    )));
                };
                let sum = a.wrapping_add(b).to_le_bytes();
                first[range].copy_from_slice(&sum[..size]);
            }
            Rule::Min | Rule::Max => {
                let order = compare(column, &first[range.clone()], &later[range.clone()]);
                if column.rule == Rule::Max && column.kind == ColumnType::Timestamp {
                    stamped = true;
                    newer = order == Ordering::Less;
                }
                let take = match column.rule {
                    Rule::Min => order == Ordering::Greater,
                    _ => order == Ordering::Less,
                };
                if take {
                    first[range.clone()].copy_from_slice(&later[range]);
                }
            }
            Rule::Newest => {
                if !stamped {
                    return Err(invalid(format!(
                        "the newest value of {} has no timestamp column before it",
                        column.name
                    )));
                }
                if newer {
                    first[range.clone()].copy_from_slice(&later[range]);
                }
            }
            Rule::Key | Rule::IntermediateKey | Rule::First | Rule::Other(_) => {}
        }
    }
    Ok(())
}

/// The order of the value of the first row against the later row.
fn compare(column: &Column, first: &[u8], later: &[u8]) -> Ordering {
    if column.kind == ColumnType::Signed
        && let (Some(a), Some(b)) = (signed(first), signed(later))
    {
        return a.cmp(&b);
    }
    if column.kind.is_unsigned()
        && let (Some(a), Some(b)) = (unsigned(first), unsigned(later))
    {
        return a.cmp(&b);
    }
    if column.kind == ColumnType::Timeval && first.len() >= 4 {
        let split = first.len() - 4;
        return little(&first[..split], &later[..split])
            .then_with(|| little(&first[split..], &later[split..]));
    }
    first.cmp(later)
}

/// The order of two unsigned little-endian numbers of one size.
fn little(a: &[u8], b: &[u8]) -> Ordering {
    a.iter().rev().cmp(b.iter().rev())
}

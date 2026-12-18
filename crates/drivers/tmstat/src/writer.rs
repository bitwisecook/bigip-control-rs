// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Writes synthetic segments for tests: tables, columns and rows to bytes.
//!
//! The segments are made from nothing but the format, so tests carry no data
//! from a device. A table that needs more than one slab gets a chain of
//! inode rows, as a large table on a device does.
//!
//! ```
//! use bigip_driver_tmstat::writer::{Put, SegmentSpec, TableSpec};
//! use bigip_driver_tmstat::{ColumnType, Freshness, Options, Rule, Segment};
//!
//! let table = TableSpec::new("example_stat")
//!     .column("name", 32, ColumnType::Text, Rule::Key)
//!     .column("hits", 8, ColumnType::Unsigned, Rule::Sum)
//!     .row(&[Put::Text("a"), Put::Unsigned(2)])
//!     .row(&[Put::Text("a"), Put::Unsigned(3)]);
//! let bytes = SegmentSpec::new(1).table(table).encode();
//! let segment = Segment::parse("example", bytes)?;
//! let rows = segment.rows("example_stat", Options::default())?.unwrap();
//! assert_eq!(rows.to_csv(), "name,hits\na,5\n");
//! # Ok::<(), bigip_call::Problem>(())
//! ```

use crate::segment::{COLUMN_ROW, INODE_ROW, LABEL_ROW, LABELS, NAME, TABLE_ROW, TABLES};

const COLUMNS: u16 = 1;
const INODES: u16 = 2;
use crate::{Category, ColumnType, LINE, Label, MAGIC, Rule, SLAB, VERSION};

/// One value to put in a column of a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Put<'a> {
    /// An unsigned integer, little-endian in the size of the column.
    Unsigned(u64),
    /// A signed integer, little-endian in the size of the column.
    Signed(i64),
    /// Text, padded with NUL bytes.
    Text(&'a str),
    /// Bytes, padded with zero bytes.
    Bytes(&'a [u8]),
    /// Seconds and microseconds.
    Timeval(u64, u32),
    /// A double.
    Double(f64),
}

/// A column of a synthetic table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnSpec {
    /// The name.
    pub name: String,
    /// The offset in the row.
    pub offset: u16,
    /// The size.
    pub size: u16,
    /// The type.
    pub kind: ColumnType,
    /// The merge rule.
    pub rule: Rule,
    /// The flag of a clearing merge.
    pub clear: bool,
    /// The column was removed.
    pub dropped: bool,
}

/// A synthetic table.
#[derive(Clone, Debug, PartialEq)]
pub struct TableSpec {
    name: String,
    category: Category,
    dynamic: bool,
    columns: Vec<ColumnSpec>,
    rows: Vec<Vec<u8>>,
    row_size: u16,
}

impl TableSpec {
    /// A public table with no columns.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            category: Category::Public,
            dynamic: false,
            columns: vec![],
            rows: vec![],
            row_size: 0,
        }
    }

    /// Sets the category.
    #[must_use]
    pub fn category(mut self, category: Category) -> Self {
        self.category = category;
        self
    }

    /// Adds a column after the last one.
    #[must_use]
    pub fn column(self, name: &str, size: u16, kind: ColumnType, rule: Rule) -> Self {
        let offset = self.row_size;
        self.column_at(ColumnSpec {
            name: name.into(),
            offset,
            size,
            kind,
            rule,
            clear: false,
            dropped: false,
        })
    }

    /// Adds a column at its own offset, such as for a table whose layout is
    /// not the same in each segment.
    #[must_use]
    pub fn column_at(mut self, column: ColumnSpec) -> Self {
        self.row_size = self.row_size.max(column.offset + column.size);
        self.columns.push(column);
        self
    }

    /// Marks the last column as removed.
    #[must_use]
    pub fn dropped(mut self) -> Self {
        if let Some(column) = self.columns.last_mut() {
            column.dropped = true;
        }
        self
    }

    /// Adds a row with one value for each column, in the order of the
    /// columns.
    ///
    /// # Panics
    /// When the number of values is not the number of columns.
    #[must_use]
    pub fn row(mut self, values: &[Put<'_>]) -> Self {
        assert_eq!(
            values.len(),
            self.columns.len(),
            "one value for each column"
        );
        let mut row = vec![0u8; usize::from(self.row_size)];
        for (column, value) in self.columns.iter().zip(values) {
            let at = usize::from(column.offset);
            let size = usize::from(column.size);
            put(&mut row[at..at + size], *value);
        }
        self.rows.push(row);
        self
    }
}

fn put(to: &mut [u8], value: Put<'_>) {
    let size = to.len();
    match value {
        Put::Unsigned(n) => copy(to, &n.to_le_bytes()),
        Put::Signed(n) => copy(to, &n.to_le_bytes()),
        Put::Text(text) => copy(
            to,
            &text.as_bytes()[..text.len().min(size.saturating_sub(1))],
        ),
        Put::Bytes(bytes) => copy(to, bytes),
        Put::Timeval(seconds, micro) => {
            let split = size.saturating_sub(4);
            copy(&mut to[..split], &seconds.to_le_bytes());
            copy(&mut to[split..], &micro.to_le_bytes());
        }
        Put::Double(n) => copy(to, &n.to_le_bytes()),
    }
}

fn copy(to: &mut [u8], from: &[u8]) {
    let length = to.len().min(from.len());
    to[..length].copy_from_slice(&from[..length]);
}

/// A synthetic segment.
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentSpec {
    id: u32,
    generation: u32,
    dirty: bool,
    labels: Vec<Label>,
    tables: Vec<TableSpec>,
}

/// One table of the layout, with its ID, row size and rows.
struct Planned {
    name: String,
    id: u16,
    row_size: usize,
    rows: Vec<Vec<u8>>,
    category: Category,
    dynamic: bool,
    columns: usize,
    slabs: Vec<u32>,
}

impl Planned {
    fn lines(&self) -> usize {
        self.row_size.div_ceil(LINE).max(1)
    }

    fn per_slab(&self) -> usize {
        (SLAB / LINE - 1) / self.lines()
    }

    fn slab_count(&self, rows: usize) -> usize {
        rows.div_ceil(self.per_slab())
    }

    fn row_id(&self, row: usize) -> u32 {
        let slab = self.slabs[row / self.per_slab()];
        let index = u32::try_from(row % self.per_slab()).unwrap_or(0);
        slab << 8 | index
    }
}

fn inode_rows(slabs: usize) -> usize {
    if slabs <= 1 { 0 } else { slabs.div_ceil(15) }
}

/// A row of `size` bytes that starts with a name, padded with NUL bytes.
fn named(name: &str, size: usize) -> Vec<u8> {
    let mut out = vec![0u8; size];
    copy(&mut out[..NAME - 1], name.as_bytes());
    out
}

impl SegmentSpec {
    /// A segment with this ID and no tables of statistics.
    #[must_use]
    pub fn new(id: u32) -> Self {
        Self {
            id,
            generation: 1,
            dirty: false,
            labels: vec![],
            tables: vec![],
        }
    }

    /// Adds a table.
    #[must_use]
    pub fn table(mut self, table: TableSpec) -> Self {
        self.tables.push(table);
        self
    }

    /// Adds a label.
    #[must_use]
    pub fn label(mut self, label: Label) -> Self {
        self.labels.push(label);
        self
    }

    /// Sets the generation and the flag of a change in progress.
    #[must_use]
    pub fn generation(mut self, generation: u32, dirty: bool) -> Self {
        self.generation = generation;
        self.dirty = dirty;
        self
    }

    /// The bytes of the segment.
    ///
    /// # Panics
    /// When a table is too large for the format.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let fixed_table = |name: &str, id, row_size| Planned {
            name: name.into(),
            id,
            row_size,
            rows: vec![],
            category: Category::Metadata,
            dynamic: false,
            columns: 0,
            slabs: vec![],
        };
        let mut plan = vec![
            fixed_table(".table", TABLES, TABLE_ROW),
            fixed_table(".column", COLUMNS, COLUMN_ROW),
            fixed_table(".inode", INODES, INODE_ROW),
            fixed_table(".label", LABELS, LABEL_ROW),
        ];
        for (at, table) in self.tables.iter().enumerate() {
            plan.push(Planned {
                name: table.name.clone(),
                id: u16::try_from(at + 5).expect("a small number of tables"),
                row_size: usize::from(table.row_size).max(1),
                rows: table.rows.clone(),
                category: table.category,
                dynamic: table.dynamic,
                columns: table.columns.len(),
                slabs: vec![],
            });
        }
        // The row counts of every table but `.inode`, then `.inode` until its
        // own inode rows fit.
        let columns: usize = self.tables.iter().map(|t| t.columns.len()).sum();
        let mut counts: Vec<usize> = plan.iter().map(|t| t.rows.len()).collect();
        counts[0] = plan.len();
        counts[1] = columns;
        counts[3] = self.labels.len();
        let others: usize = plan
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != 2)
            .map(|(at, t)| inode_rows(t.slab_count(counts[at])))
            .sum();
        let mut inodes = others;
        loop {
            let own = inode_rows(plan[2].slab_count(inodes.max(1)));
            if others + own == inodes {
                break;
            }
            inodes = others + own;
        }
        counts[2] = inodes;
        // Slab 0 is the first slab of `.table`.
        let mut next = 0u32;
        for (at, table) in plan.iter_mut().enumerate() {
            for _ in 0..table.slab_count(counts[at]) {
                table.slabs.push(next);
                next += 1;
            }
        }
        let (inode_bytes, roots) = inode_rows_of(&plan);
        let (column_bytes, first_columns) = self.columns(&plan);
        let table_bytes = tables(&plan, &counts, &roots, &first_columns);
        let label_bytes: Vec<Vec<u8>> = self
            .labels
            .iter()
            .map(|label| {
                let mut row = vec![0u8; LABEL_ROW];
                copy(&mut row[..7], label.tree.as_bytes());
                copy(&mut row[8..8 + NAME - 1], label.name.as_bytes());
                copy(&mut row[57..82], label.created.as_bytes());
                row[83..91].copy_from_slice(&label.time.to_le_bytes());
                row
            })
            .collect();
        plan[0].rows = table_bytes;
        plan[1].rows = column_bytes;
        plan[2].rows = inode_bytes;
        plan[3].rows = label_bytes;
        self.write(&plan, &roots, next)
    }

    /// The rows of `.column`, and the first column of each table.
    fn columns(&self, plan: &[Planned]) -> (Vec<Vec<u8>>, Vec<u32>) {
        let mut column_bytes = Vec::new();
        let mut first_columns = vec![0u32; plan.len()];
        for (at, table) in self.tables.iter().enumerate() {
            let id = plan[at + 4].id;
            for (index, column) in table.columns.iter().enumerate() {
                let own = column_bytes.len();
                if index == 0 {
                    first_columns[at + 4] = plan[1].row_id(own);
                }
                let mut row = named(&column.name, COLUMN_ROW);
                row[49..51].copy_from_slice(&id.to_le_bytes());
                row[51..53].copy_from_slice(&column.offset.to_le_bytes());
                row[53..55].copy_from_slice(&column.size.to_le_bytes());
                row[55] = column.kind.code();
                let rule = u16::from(column.rule.code()) | if column.clear { 0x8000 } else { 0 };
                row[56..58].copy_from_slice(&rule.to_le_bytes());
                row[58] = u8::from(column.dropped);
                if index + 1 < table.columns.len() {
                    row[59..63].copy_from_slice(&plan[1].row_id(own + 1).to_le_bytes());
                }
                column_bytes.push(row);
            }
        }
        (column_bytes, first_columns)
    }

    fn write(&self, plan: &[Planned], roots: &[u32], slabs: u32) -> Vec<u8> {
        let size = usize::try_from(slabs.max(1)).expect("a small segment") * SLAB;
        let mut out = vec![0u8; size];
        for (at, table) in plan.iter().enumerate() {
            let lines = table.lines();
            for (index, &slab) in table.slabs.iter().enumerate() {
                let start = usize::try_from(slab).expect("a small segment") * SLAB;
                let first = index * table.per_slab();
                let used = table.rows.len().saturating_sub(first).min(table.per_slab());
                let header = &mut out[start..start + LINE];
                header[..4].copy_from_slice(MAGIC);
                header[4..6].copy_from_slice(&table.id.to_le_bytes());
                let lines16 = u16::try_from(lines).expect("a short row");
                header[6..8].copy_from_slice(&lines16.to_le_bytes());
                let bitmap = if used == 64 {
                    u64::MAX
                } else {
                    (1u64 << used) - 1
                };
                header[8..16].copy_from_slice(&bitmap.to_le_bytes());
                header[0x10..0x14].copy_from_slice(&(slab << 8 | 0xff).to_le_bytes());
                let parent = if roots[at] & 0xff == 0xff {
                    0
                } else {
                    roots[at]
                };
                header[0x14..0x18].copy_from_slice(&parent.to_le_bytes());
                header[0x18..0x1c].copy_from_slice(&self.id.to_le_bytes());
                if slab == 0 {
                    header[0x1c..0x20].copy_from_slice(&self.generation.to_le_bytes());
                    header[0x20] = u8::from(self.dirty);
                }
                header[0x22..0x24].copy_from_slice(&VERSION.to_le_bytes());
                for (offset, row) in table.rows[first..first + used].iter().enumerate() {
                    let at = start + (offset * lines + 1) * LINE;
                    out[at..at + row.len()].copy_from_slice(row);
                }
            }
        }
        out
    }
}

/// The inode rows of each table with more than one slab, and the root of each
/// table.
fn inode_rows_of(plan: &[Planned]) -> (Vec<Vec<u8>>, Vec<u32>) {
    let mut inode_bytes = Vec::new();
    let mut roots = Vec::new();
    for table in plan {
        let root = match table.slabs.len() {
            0 => 0,
            1 => table.slabs[0] << 8 | 0xff,
            _ => {
                let first = inode_bytes.len();
                let chunks: Vec<&[u32]> = table.slabs.chunks(15).collect();
                for (at, chunk) in chunks.iter().enumerate() {
                    let mut row = vec![0u8; INODE_ROW];
                    for (child, slab) in chunk.iter().enumerate() {
                        row[child * 4..child * 4 + 4]
                            .copy_from_slice(&(slab << 8 | 0xff).to_le_bytes());
                    }
                    if at + 1 < chunks.len() {
                        let link = plan[2].row_id(first + at + 1);
                        row[60..64].copy_from_slice(&link.to_le_bytes());
                    }
                    inode_bytes.push(row);
                }
                plan[2].row_id(first)
            }
        };
        roots.push(root);
    }
    (inode_bytes, roots)
}

/// The rows of `.table`.
fn tables(
    plan: &[Planned],
    counts: &[usize],
    roots: &[u32],
    first_columns: &[u32],
) -> Vec<Vec<u8>> {
    plan.iter()
        .enumerate()
        .map(|(at, table)| {
            let mut row = named(&table.name, TABLE_ROW);
            row[49..53].copy_from_slice(&roots[at].to_le_bytes());
            let rows = u32::try_from(counts[at]).expect("a small table");
            row[53..57].copy_from_slice(&rows.to_le_bytes());
            let size = u16::try_from(table.row_size).expect("a small row");
            row[57..59].copy_from_slice(&size.to_le_bytes());
            let columns = u16::try_from(table.columns).expect("few columns");
            row[59..61].copy_from_slice(&columns.to_le_bytes());
            row[62..64].copy_from_slice(&table.id.to_le_bytes());
            row[64..66].copy_from_slice(&table.category.code().to_le_bytes());
            row[74] = u8::from(table.dynamic);
            row[79..83].copy_from_slice(&first_columns[at].to_le_bytes());
            row
        })
        .collect()
}

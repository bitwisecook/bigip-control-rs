// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The layout of one segment.
//!
//! A segment is a file of slabs of 4096 bytes. An allocated slab starts with
//! a header line of 64 bytes, and holds rows of one table in the 63 lines
//! after it. A row has no header of its own: it holds the column values at
//! the offsets of its columns. The tables `.table`, `.column`, `.inode` and
//! `.label` describe the segment itself.

use std::collections::BTreeSet;

use bigip_call::{Advice, Call, Class, Problem};

/// The size of one slab.
pub const SLAB: usize = 4096;
/// The size of one line. A row has one or more lines.
pub const LINE: usize = 64;
/// The first bytes of each allocated slab.
pub const MAGIC: &[u8; 4] = b"TMSS";
/// The format version that this driver reads.
pub const VERSION: u16 = 8;

/// The fixed tables, by ID.
pub(crate) const TABLES: u16 = 0;
pub(crate) const LABELS: u16 = 3;

/// The row sizes of the fixed tables.
pub(crate) const TABLE_ROW: usize = 87;
pub(crate) const COLUMN_ROW: usize = 63;
pub(crate) const INODE_ROW: usize = 64;
pub(crate) const LABEL_ROW: usize = 91;

/// The length of a name in `.table` and `.column`.
pub(crate) const NAME: usize = 49;

/// The deepest tree of inodes that the driver follows.
const DEPTH: usize = 32;

/// A segment that is not in the format.
pub(crate) fn invalid(message: impl Into<String>) -> Problem {
    let mut problem = Problem::new(Class::Invalid, "bigip.tmstat.format", message);
    // The same bytes give the same result.
    problem.retry = Advice::Never;
    problem
}

/// The type of a column. It tells how the bytes are stored and printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ColumnType {
    /// Not printed.
    Hidden,
    /// A signed integer of 1, 2, 4 or 8 bytes, little-endian.
    Signed,
    /// An unsigned integer of 1, 2, 4 or 8 bytes, little-endian.
    Unsigned,
    /// Text, padded with NUL bytes.
    Text,
    /// Bytes, printed as bits.
    Bin,
    /// Bytes, printed as decimal numbers with full stops.
    Dec,
    /// Bytes, printed as hex numbers with colons.
    Hex,
    /// Seconds since the epoch, as an unsigned integer.
    Timestamp,
    /// Seconds, then microseconds in the last 4 bytes.
    Timeval,
    /// An unsigned integer, printed in hex.
    UnsignedHex,
    /// An unsigned integer that only increases until a reset.
    Counter,
    /// An unsigned integer that is a current value.
    Gauge,
    /// An IEEE double of 8 bytes.
    Double,
    /// A type that this driver does not know. It is not printed.
    Other(u8),
}

impl ColumnType {
    /// The type of a code in `.column`.
    #[must_use]
    pub fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Hidden,
            1 => Self::Signed,
            2 => Self::Unsigned,
            3 => Self::Text,
            4 => Self::Bin,
            5 => Self::Dec,
            6 => Self::Hex,
            7 => Self::Timestamp,
            8 => Self::Timeval,
            9 => Self::UnsignedHex,
            10 => Self::Counter,
            11 => Self::Gauge,
            12 => Self::Double,
            other => Self::Other(other),
        }
    }

    /// The code in `.column`.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Hidden => 0,
            Self::Signed => 1,
            Self::Unsigned => 2,
            Self::Text => 3,
            Self::Bin => 4,
            Self::Dec => 5,
            Self::Hex => 6,
            Self::Timestamp => 7,
            Self::Timeval => 8,
            Self::UnsignedHex => 9,
            Self::Counter => 10,
            Self::Gauge => 11,
            Self::Double => 12,
            Self::Other(code) => code,
        }
    }

    /// True for the types that hold an unsigned integer.
    #[must_use]
    pub fn is_unsigned(self) -> bool {
        matches!(
            self,
            Self::Unsigned | Self::Timestamp | Self::UnsignedHex | Self::Counter | Self::Gauge
        )
    }
}

/// How the rows of more than one segment, or with the same key in one
/// segment, merge into one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// A part of the key of the row.
    Key,
    /// Bitwise or of the bytes.
    Or,
    /// The sum, which wraps at the size of the column.
    Sum,
    /// The smaller value.
    Min,
    /// The larger value.
    Max,
    /// The value of the first row.
    First,
    /// An intermediate key: a part of the key, unless the merge ignores it.
    IntermediateKey,
    /// The value of the newest row, by the timestamp column with the rule
    /// `Max` before it.
    Newest,
    /// A rule that this driver does not know. The first value stays.
    Other(u8),
}

impl Rule {
    /// The rule of the low byte of a code in `.column`.
    #[must_use]
    pub fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Key,
            1 => Self::Or,
            2 => Self::Sum,
            3 => Self::Min,
            4 => Self::Max,
            5 => Self::First,
            6 => Self::IntermediateKey,
            7 => Self::Newest,
            other => Self::Other(other),
        }
    }

    /// The code, without the flag.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Key => 0,
            Self::Or => 1,
            Self::Sum => 2,
            Self::Min => 3,
            Self::Max => 4,
            Self::First => 5,
            Self::IntermediateKey => 6,
            Self::Newest => 7,
            Self::Other(code) => code,
        }
    }

    /// The name, as the catalogue writes it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Or => "or",
            Self::Sum => "sum",
            Self::Min => "min",
            Self::Max => "max",
            Self::First => "first",
            Self::IntermediateKey => "ikey",
            Self::Newest => "newest",
            Self::Other(_) => "other",
        }
    }

    /// The rule with this name, as the catalogue writes it.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "key" => Self::Key,
            "or" => Self::Or,
            "sum" => Self::Sum,
            "min" => Self::Min,
            "max" => Self::Max,
            "first" => Self::First,
            "ikey" => Self::IntermediateKey,
            "newest" => Self::Newest,
            _ => return None,
        })
    }

    /// True for a key or an intermediate key.
    #[must_use]
    pub fn is_key(self) -> bool {
        matches!(self, Self::Key | Self::IntermediateKey)
    }
}

/// The group of a table. It tells which merged file has the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    /// The tables that describe the segment.
    Metadata,
    /// Public statistics.
    Public,
    /// Internal statistics.
    Internal,
    /// Performance statistics.
    Performance,
    /// A category that this driver does not know.
    Other(u16),
}

impl Category {
    /// The category of a code in `.table`.
    #[must_use]
    pub fn from_code(code: u16) -> Self {
        match code {
            0 => Self::Metadata,
            1 => Self::Public,
            2 => Self::Internal,
            3 => Self::Performance,
            other => Self::Other(other),
        }
    }

    /// The code in `.table`.
    #[must_use]
    pub fn code(self) -> u16 {
        match self {
            Self::Metadata => 0,
            Self::Public => 1,
            Self::Internal => 2,
            Self::Performance => 3,
            Self::Other(code) => code,
        }
    }
}

/// One column of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    /// The name, such as `counters.pkts_in`.
    pub name: String,
    /// The offset in the row.
    pub offset: u16,
    /// The size in bytes.
    pub size: u16,
    /// The type.
    pub kind: ColumnType,
    /// The merge rule.
    pub rule: Rule,
    /// The flag of the rule that a clearing merge sets the value to zero.
    pub clear: bool,
    /// The column was removed from the table. A read leaves it out.
    pub dropped: bool,
}

impl Column {
    /// The bytes of this column in a row.
    pub(crate) fn bytes<'r>(&self, row: &'r [u8]) -> &'r [u8] {
        let start = usize::from(self.offset);
        &row[start..start + usize::from(self.size)]
    }

    /// The value in a row, by the type of the column.
    #[must_use]
    pub fn decode(&self, row: &[u8]) -> Cell {
        crate::format::decode(self, self.bytes(row))
    }

    /// The value in a row as tmctl prints it in CSV.
    #[must_use]
    pub fn text(&self, row: &[u8]) -> String {
        crate::format::text(self, self.bytes(row))
    }
}

/// One value of a row, by the type of its column.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// A signed integer.
    Signed(i64),
    /// An unsigned integer, a timestamp, a counter or a gauge.
    Unsigned(u64),
    /// Text.
    Text(String),
    /// Bytes, such as an address.
    Bytes(Vec<u8>),
    /// Seconds and microseconds.
    Timeval {
        /// The seconds.
        seconds: u64,
        /// The microseconds.
        microseconds: u32,
    },
    /// A double.
    Double(f64),
    /// A hidden column, a type that the driver does not know, or an integer
    /// of a size other than 1, 2, 4 or 8 bytes.
    None,
}

/// One table of a segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// The name.
    pub name: String,
    /// The ID. The slabs of the table have it.
    pub id: u16,
    /// The size of a row.
    pub row_size: u16,
    /// The number of rows that `.table` states.
    pub stated_rows: u32,
    /// The category.
    pub category: Category,
    /// The rows are kept in the order of their key.
    pub sorted: bool,
    /// The table can get or lose columns while it is in use.
    pub dynamic: bool,
    /// The columns, in the order of `.column`.
    pub columns: Vec<Column>,
    pub(crate) root: u32,
    pub(crate) first_column: u32,
}

impl Table {
    fn read(row: &[u8]) -> Result<Self, Problem> {
        Ok(Self {
            name: text(&row[..NAME]),
            root: u32_at(row, 49)?,
            stated_rows: u32_at(row, 53)?,
            row_size: u16_at(row, 57)?,
            sorted: row[61] != 0,
            id: u16_at(row, 62)?,
            category: Category::from_code(u16_at(row, 64)?),
            dynamic: row[74] != 0,
            first_column: u32_at(row, 79)?,
            columns: vec![],
        })
    }

    /// A column by name.
    #[must_use]
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|column| column.name == name)
    }
}

/// A label of a segment: the segment itself, or a source of a merged file,
/// with the time that it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    /// The tree mark.
    pub tree: String,
    /// The name, such as the name of the process that writes the segment.
    pub name: String,
    /// The time that the segment was made, as text.
    pub created: String,
    /// The time that the segment was made, in seconds since the epoch.
    pub time: i64,
}

/// One segment, read from its bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct Segment {
    name: String,
    bytes: Vec<u8>,
    id: u32,
    generation: u32,
    dirty: bool,
    tables: Vec<Table>,
}

impl std::fmt::Debug for Segment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Segment")
            .field("name", &self.name)
            .field("size", &self.bytes.len())
            .field("id", &self.id)
            .field("generation", &self.generation)
            .field("dirty", &self.dirty)
            .field("tables", &self.tables.len())
            .finish_non_exhaustive()
    }
}

impl Segment {
    /// Reads the structure of a segment: the header, the tables and their
    /// columns.
    ///
    /// # Errors
    /// `invalid` for bytes that are not a segment, or a structure that does
    /// not agree with itself; `unsupported` for another format version.
    pub fn parse(name: &str, bytes: Vec<u8>) -> Result<Self, Problem> {
        if bytes.is_empty() || !bytes.len().is_multiple_of(SLAB) {
            return Err(invalid("a segment is a whole number of slabs"));
        }
        if &bytes[..4] != MAGIC {
            return Err(invalid("the first slab is not allocated"));
        }
        let version = u16_at(&bytes, 0x22)?;
        if version != VERSION {
            let mut problem = Problem::new(
                Class::Unsupported,
                "bigip.tmstat.version",
                format!("the segment has format version {version}, and the driver reads {VERSION}"),
            );
            problem.retry = Advice::Never;
            return Err(problem);
        }
        let first = Table::read(&bytes[LINE..LINE + TABLE_ROW])?;
        if first.name != ".table" || first.id != TABLES {
            return Err(invalid("the first row is not the row of .table"));
        }
        let mut tables = Vec::new();
        for row in stored(&bytes, first.root, TABLES, TABLE_ROW)? {
            tables.push(Table::read(row)?);
        }
        for table in &mut tables {
            table.columns = columns(&bytes, table)?;
        }
        Ok(Self {
            name: name.into(),
            id: u32_at(&bytes, 0x18)?,
            generation: u32_at(&bytes, 0x1c)?,
            dirty: bytes[0x20] != 0,
            bytes,
            tables,
        })
    }

    /// The name of the source, for provenance.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The ID of the segment. Every slab of the file has it.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.id
    }

    /// The generation. A writer raises it after each change of structure.
    #[must_use]
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// True while a writer changes the structure.
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Every table, in the order of `.table`.
    #[must_use]
    pub fn tables(&self) -> &[Table] {
        &self.tables
    }

    /// A table by name.
    #[must_use]
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|table| table.name == name)
    }

    /// The rows of a table as the segment stores them, before a merge.
    ///
    /// # Errors
    /// `not-found` for a table that the segment does not have; `invalid` for
    /// a structure that does not agree with itself.
    pub fn stored_rows(&self, table: &str) -> Result<Vec<&[u8]>, Problem> {
        let table = self.table(table).ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.tmstat.table",
                format!("the segment has no table {table}"),
            )
        })?;
        self.rows_of(table)
    }

    pub(crate) fn rows_of(&self, table: &Table) -> Result<Vec<&[u8]>, Problem> {
        stored(
            &self.bytes,
            table.root,
            table.id,
            usize::from(table.row_size),
        )
    }

    /// The labels: the segment, or the sources of a merged file.
    ///
    /// # Errors
    /// As [`Self::stored_rows`].
    pub fn labels(&self) -> Result<Vec<Label>, Problem> {
        let Some(table) = self.tables.iter().find(|table| table.id == LABELS) else {
            return Ok(vec![]);
        };
        if usize::from(table.row_size) < LABEL_ROW {
            return Err(invalid("the rows of .label are too short"));
        }
        self.rows_of(table)?
            .into_iter()
            .map(|row| {
                Ok(Label {
                    tree: text(&row[..8]),
                    name: text(&row[8..8 + NAME]),
                    created: text(&row[57..83]),
                    time: i64::from_le_bytes(row[83..91].try_into().map_err(|_| invalid("label"))?),
                })
            })
            .collect()
    }

    /// The rows of one table, merged by key as tmctl merges them.
    ///
    /// # Errors
    /// As [`crate::merge`].
    pub fn rows(
        &self,
        table: &str,
        options: crate::Options,
    ) -> Result<Option<crate::Rows>, Problem> {
        crate::merge(std::slice::from_ref(self), table, options)
    }
}

/// Reads a segment, and reads it again while a writer changes it.
pub(crate) fn read(
    call: &Call,
    source: &dyn bigip_transport::ByteSource,
    freshness: crate::Freshness,
    limit: u64,
) -> Result<Segment, Problem> {
    match freshness {
        crate::Freshness::Saved => {
            let segment = Segment::parse(source.name(), source.read_all(call, limit)?)?;
            if segment.dirty {
                return Err(changing(source.name()));
            }
            Ok(segment)
        }
        crate::Freshness::Live { attempts } => {
            for _ in 0..attempts.max(1) {
                call.check()?;
                let segment = Segment::parse(source.name(), source.read_all(call, limit)?)?;
                if segment.dirty {
                    continue;
                }
                // Only the header of the second read counts, so a short
                // second read that is not a whole segment still answers.
                let again = source.read_all(call, limit)?;
                let generation = again.get(0x1c..0x20).map(|b| u32_at(b, 0));
                let dirty = again.get(0x20).copied();
                if generation.and_then(Result::ok) == Some(segment.generation) && dirty == Some(0) {
                    return Ok(segment);
                }
            }
            Err(Problem::new(
                Class::Stale,
                "bigip.tmstat.unstable",
                "the structure of the segment changed during each read",
            )
            .target(source.name()))
        }
    }
}

fn changing(name: &str) -> Problem {
    let mut problem = Problem::new(
        Class::Stale,
        "bigip.tmstat.changing",
        "a writer was changing the segment when it was saved",
    )
    .target(name);
    problem.retry = Advice::Never;
    problem
}

/// Text up to the first NUL byte.
pub(crate) fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

pub(crate) fn u16_at(bytes: &[u8], at: usize) -> Result<u16, Problem> {
    bytes
        .get(at..at + 2)
        .and_then(|b| b.try_into().ok())
        .map(u16::from_le_bytes)
        .ok_or_else(|| invalid("a field is outside the segment"))
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Problem> {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| invalid("a field is outside the segment"))
}

/// The table ID, the lines of each row and the bitmap of used rows of a slab.
fn header(bytes: &[u8], slab: usize) -> Result<(u16, usize, u64), Problem> {
    let start = slab * SLAB;
    if bytes.get(start..start + 4) != Some(MAGIC.as_slice()) {
        return Err(invalid(format!("slab {slab} is not allocated")));
    }
    let table = u16_at(bytes, start + 4)?;
    let lines = usize::from(u16_at(bytes, start + 6)?);
    let bitmap = bytes
        .get(start + 8..start + 16)
        .and_then(|b| b.try_into().ok())
        .map(u64::from_le_bytes)
        .ok_or_else(|| invalid("a slab header is outside the segment"))?;
    if lines == 0 || lines > SLAB / LINE - 1 {
        return Err(invalid(format!("slab {slab} has rows of {lines} lines")));
    }
    Ok((table, lines, bitmap))
}

/// The bytes of the row whose ID is `slab << 8 | index`.
fn row_at(bytes: &[u8], row: u32, size: usize) -> Result<&[u8], Problem> {
    let slab = usize::try_from(row >> 8).map_err(|_| invalid("a row ID is too large"))?;
    let index = usize::try_from(row & 0xff).map_err(|_| invalid("a row ID is too large"))?;
    let (_, lines, _) = header(bytes, slab)?;
    if (index + 1) * lines > SLAB / LINE - 1 || size > lines * LINE {
        return Err(invalid(format!("row {row:#x} is outside its slab")));
    }
    let start = slab * SLAB + (index * lines + 1) * LINE;
    Ok(&bytes[start..start + size])
}

/// The slabs of a table, in the order of its tree of inodes.
fn slabs(bytes: &[u8], root: u32) -> Result<Vec<usize>, Problem> {
    fn walk(
        bytes: &[u8],
        inode: u32,
        depth: usize,
        seen: &mut BTreeSet<u32>,
        out: &mut Vec<usize>,
    ) -> Result<(), Problem> {
        if depth > DEPTH {
            return Err(invalid("the tree of inodes is too deep"));
        }
        let mut inode = inode;
        while inode != 0 {
            if !seen.insert(inode) {
                return Err(invalid("the tree of inodes has a loop"));
            }
            if inode & 0xff == 0xff {
                out.push(usize::try_from(inode >> 8).map_err(|_| invalid("inode"))?);
                return Ok(());
            }
            let row = row_at(bytes, inode, INODE_ROW)?;
            for child in 0..15 {
                let child = u32_at(row, child * 4)?;
                if child != 0 {
                    walk(bytes, child, depth + 1, seen, out)?;
                }
            }
            inode = u32_at(row, 60)?;
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(bytes, root, 0, &mut BTreeSet::new(), &mut out)?;
    Ok(out)
}

/// The used rows of a table, in the order of its slabs and of each bitmap.
fn stored(bytes: &[u8], root: u32, table: u16, size: usize) -> Result<Vec<&[u8]>, Problem> {
    let mut rows = Vec::new();
    for slab in slabs(bytes, root)? {
        let (owner, lines, bitmap) = header(bytes, slab)?;
        if owner != table {
            return Err(invalid(format!(
                "slab {slab} belongs to table {owner}, not {table}"
            )));
        }
        if size > lines * LINE {
            return Err(invalid(format!("the rows of table {table} are too long")));
        }
        for index in 0..(SLAB / LINE - 1) / lines {
            if bitmap >> index & 1 == 1 {
                let start = slab * SLAB + (index * lines + 1) * LINE;
                rows.push(&bytes[start..start + size]);
            }
        }
    }
    Ok(rows)
}

/// The columns of a table, from its first column through each `next`.
fn columns(bytes: &[u8], table: &Table) -> Result<Vec<Column>, Problem> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut at = table.first_column;
    while at != 0 && seen.insert(at) {
        let row = row_at(bytes, at, COLUMN_ROW)?;
        let rule = u16_at(row, 56)?;
        let column = Column {
            name: text(&row[..NAME]),
            offset: u16_at(row, 51)?,
            size: u16_at(row, 53)?,
            kind: ColumnType::from_code(row[55]),
            rule: Rule::from_code(rule.to_le_bytes()[0]),
            clear: rule & 0x8000 != 0,
            dropped: row[58] != 0,
        };
        if usize::from(column.offset) + usize::from(column.size) > usize::from(table.row_size) {
            return Err(invalid(format!(
                "the column {} is outside the rows of {}",
                column.name, table.name
            )));
        }
        at = u32_at(row, 59)?;
        out.push(column);
    }
    Ok(out)
}

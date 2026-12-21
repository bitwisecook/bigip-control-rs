// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Tests on synthetic segments. No test carries data from a device.

use std::sync::Mutex;

use bigip_call::{Call, Class, Problem};
use bigip_transport::ByteSource;

use crate::writer::{ColumnSpec, Put, SegmentSpec, TableSpec};
use crate::{Category, Cell, ColumnType, Freshness, Label, Options, Rule, Segment, merge, read};

fn member_table() -> TableSpec {
    TableSpec::new("member_stat")
        .column("pool", 32, ColumnType::Text, Rule::Key)
        .column("port", 2, ColumnType::Unsigned, Rule::Key)
        .column("tmm", 1, ColumnType::Unsigned, Rule::IntermediateKey)
        .column("bytes", 8, ColumnType::Unsigned, Rule::Sum)
        .column("least", 4, ColumnType::Signed, Rule::Min)
        .column("most", 4, ColumnType::Unsigned, Rule::Max)
        .column("state", 1, ColumnType::Unsigned, Rule::First)
        .column("flags", 2, ColumnType::Hex, Rule::Or)
}

fn member(pool: &str, port: u64, tmm: u64, bytes: u64, least: i64, most: u64) -> Vec<Put<'_>> {
    vec![
        Put::Text(pool),
        Put::Unsigned(port),
        Put::Unsigned(tmm),
        Put::Unsigned(bytes),
        Put::Signed(least),
        Put::Unsigned(most),
        Put::Unsigned(tmm),
        Put::Bytes(if tmm == 0 { &[1, 0] } else { &[0, 2] }),
    ]
}

fn segment(name: &str, spec: &SegmentSpec) -> Segment {
    Segment::parse(name, spec.encode()).unwrap()
}

#[test]
fn a_segment_describes_its_tables_and_columns() {
    let spec = SegmentSpec::new(7)
        .label(Label {
            tree: "+-".into(),
            name: "tmm0".into(),
            created: "Thu Jan  1 00:00:00 1970".into(),
            time: 1_000,
        })
        .table(member_table().row(&member("/P/web", 80, 0, 10, -1, 5)))
        .table(
            TableSpec::new("other")
                .category(Category::Performance)
                .column("value", 8, ColumnType::Gauge, Rule::Sum),
        );
    let segment = segment("tmm0", &spec);
    assert_eq!(segment.id(), 7);
    assert!(!segment.dirty());
    let names: Vec<&str> = segment.tables().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            ".table",
            ".column",
            ".inode",
            ".label",
            "member_stat",
            "other"
        ]
    );
    let table = segment.table("member_stat").unwrap();
    assert_eq!(table.columns.len(), 8);
    assert_eq!(table.column("bytes").unwrap().rule, Rule::Sum);
    assert_eq!(table.column("port").unwrap().offset, 32);
    assert_eq!(
        segment.table("other").unwrap().category,
        Category::Performance
    );
    assert_eq!(segment.labels().unwrap()[0].name, "tmm0");
    assert_eq!(segment.labels().unwrap()[0].time, 1_000);
    let row = segment.stored_rows("member_stat").unwrap()[0];
    assert_eq!(table.column("least").unwrap().decode(row), Cell::Signed(-1));
    assert_eq!(
        table.column("pool").unwrap().decode(row),
        Cell::Text("/P/web".into())
    );
    assert_eq!(
        segment.stored_rows("absent").unwrap_err().class,
        Class::NotFound
    );
}

#[test]
fn rows_merge_by_key_with_the_rule_of_each_column() {
    let tmm0 = SegmentSpec::new(1).table(
        member_table()
            .row(&member("/P/web", 80, 0, 10, -1, 5))
            .row(&member("/P/api", 80, 0, 1, 0, 1)),
    );
    let tmm1 = SegmentSpec::new(2).table(
        member_table()
            .row(&member("/P/web", 80, 1, 32, -4, 3))
            .row(&member("/P/new", 81, 1, 2, 2, 2)),
    );
    let segments = [segment("tmm0", &tmm0), segment("tmm1", &tmm1)];
    // The intermediate key keeps the rows of each TMM apart.
    let apart = merge(&segments, "member_stat", Options::default())
        .unwrap()
        .unwrap();
    assert_eq!(apart.rows.len(), 4);
    let merged = merge(
        &segments,
        "member_stat",
        Options {
            ignore_intermediate_keys: true,
            hidden: false,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        merged.to_csv(),
        "pool,port,tmm,bytes,least,most,state,flags\n\
         /P/web,80,0,42,-4,5,0,01:02\n\
         /P/api,80,0,1,0,1,0,01:00\n\
         /P/new,81,1,2,2,2,1,00:02\n"
    );
    assert_eq!(merged.columns[3].rule, Some(Rule::Sum));
    assert_eq!(merged.get(0, "bytes"), Some("42"));
    // Rows with the same key in one segment merge too.
    let twice = SegmentSpec::new(1).table(
        member_table()
            .row(&member("/P/web", 80, 0, 10, 1, 5))
            .row(&member("/P/web", 80, 0, 5, 2, 9)),
    );
    let one = segment("tmm0", &twice)
        .rows("member_stat", Options::default())
        .unwrap()
        .unwrap();
    assert_eq!(
        one.rows,
        [["/P/web", "80", "0", "15", "1", "9", "0", "01:00"]]
    );
    assert!(
        merge(&segments, "absent", Options::default())
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_table_of_keys_does_not_merge_and_a_table_without_keys_merges_into_one_row() {
    let keys = TableSpec::new("keys")
        .column("a", 4, ColumnType::Unsigned, Rule::Key)
        .row(&[Put::Unsigned(1)])
        .row(&[Put::Unsigned(1)]);
    let none = TableSpec::new("totals")
        .column("a", 4, ColumnType::Unsigned, Rule::Sum)
        .row(&[Put::Unsigned(1)])
        .row(&[Put::Unsigned(2)]);
    let segment = segment("s", &SegmentSpec::new(1).table(keys).table(none));
    let keys = segment.rows("keys", Options::default()).unwrap().unwrap();
    assert_eq!(keys.rows.len(), 2);
    let totals = segment.rows("totals", Options::default()).unwrap().unwrap();
    assert_eq!(totals.rows, [["3"]]);
}

#[test]
fn the_newest_value_follows_the_timestamp_before_it() {
    let table = || {
        TableSpec::new("seen")
            .column("key", 4, ColumnType::Unsigned, Rule::Key)
            .column("when", 8, ColumnType::Timestamp, Rule::Max)
            .column("who", 16, ColumnType::Text, Rule::Newest)
    };
    let a = SegmentSpec::new(1).table(table().row(&[
        Put::Unsigned(1),
        Put::Unsigned(100),
        Put::Text("old"),
    ]));
    let b = SegmentSpec::new(2).table(table().row(&[
        Put::Unsigned(1),
        Put::Unsigned(200),
        Put::Text("new"),
    ]));
    let rows = merge(
        &[segment("a", &a), segment("b", &b)],
        "seen",
        Options::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(rows.rows, [["1", "200", "new"]]);

    let lone = || {
        TableSpec::new("lone")
            .column("key", 4, ColumnType::Unsigned, Rule::Key)
            .column("who", 16, ColumnType::Text, Rule::Newest)
            .row(&[Put::Unsigned(1), Put::Text("x")])
    };
    let a = SegmentSpec::new(1).table(lone());
    let error = merge(
        &[segment("a", &a), segment("b", &a)],
        "lone",
        Options::default(),
    )
    .unwrap_err();
    assert_eq!(error.class, Class::Invalid);
}

#[test]
fn a_later_segment_with_another_layout_gives_its_values_by_name() {
    let first = TableSpec::new("t")
        .column("key", 4, ColumnType::Unsigned, Rule::Key)
        .column("count", 8, ColumnType::Unsigned, Rule::Sum)
        .row(&[Put::Unsigned(1), Put::Unsigned(5)]);
    let spec = |name: &str, offset, size, kind, rule| ColumnSpec {
        name: name.into(),
        offset,
        size,
        kind,
        rule,
        clear: false,
        dropped: false,
    };
    let second = TableSpec::new("t")
        .column_at(spec("count", 0, 8, ColumnType::Unsigned, Rule::Sum))
        .column_at(spec("extra", 8, 4, ColumnType::Unsigned, Rule::Sum))
        .column_at(spec("key", 12, 4, ColumnType::Unsigned, Rule::Key))
        .row(&[Put::Unsigned(7), Put::Unsigned(9), Put::Unsigned(1)]);
    let rows = merge(
        &[
            segment("a", &SegmentSpec::new(1).table(first)),
            segment("b", &SegmentSpec::new(2).table(second)),
        ],
        "t",
        Options::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(rows.to_csv(), "key,count\n1,12\n");
}

#[test]
fn same_offsets_do_not_make_reordered_columns_equivalent() {
    let first = TableSpec::new("t")
        .column("key", 8, ColumnType::Unsigned, Rule::Key)
        .column("count", 8, ColumnType::Unsigned, Rule::Sum)
        .row(&[Put::Unsigned(1), Put::Unsigned(5)]);
    let second = TableSpec::new("t")
        .column("count", 8, ColumnType::Unsigned, Rule::Sum)
        .column("key", 8, ColumnType::Unsigned, Rule::Key)
        .row(&[Put::Unsigned(7), Put::Unsigned(1)]);
    let rows = merge(
        &[
            segment("a", &SegmentSpec::new(1).table(first)),
            segment("b", &SegmentSpec::new(2).table(second)),
        ],
        "t",
        Options::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(rows.to_csv(), "key,count\n1,12\n");
}

#[test]
fn conflicting_merge_rules_cannot_produce_a_counter() {
    let table = |rule| {
        TableSpec::new("t")
            .column("key", 8, ColumnType::Unsigned, Rule::Key)
            .column("count", 8, ColumnType::Unsigned, rule)
            .row(&[Put::Unsigned(1), Put::Unsigned(5)])
    };
    let error = merge(
        &[
            segment("a", &SegmentSpec::new(1).table(table(Rule::Sum))),
            segment("b", &SegmentSpec::new(2).table(table(Rule::Max))),
        ],
        "t",
        Options::default(),
    )
    .unwrap_err();
    assert_eq!(error.class, Class::Invalid);
}

#[test]
fn a_large_table_is_a_chain_of_inode_rows() {
    // Rows of 8 lines give 7 rows in a slab, so 130 rows need 19 slabs and
    // two inode rows.
    let mut table = TableSpec::new("big")
        .column("key", 4, ColumnType::Unsigned, Rule::Key)
        .column("pad", 508, ColumnType::Bin, Rule::First);
    for n in 0..130 {
        table = table.row(&[Put::Unsigned(n), Put::Bytes(&[])]);
    }
    let segment = segment("s", &SegmentSpec::new(1).table(table));
    let rows = segment.stored_rows("big").unwrap();
    assert_eq!(rows.len(), 130);
    let keys: Vec<String> = segment
        .rows("big", Options::default())
        .unwrap()
        .unwrap()
        .rows
        .iter()
        .map(|row| row[0].clone())
        .collect();
    let expected: Vec<String> = (0..130).map(|n| n.to_string()).collect();
    assert_eq!(keys, expected);
}

#[test]
fn each_type_prints_as_tmctl_prints_it() {
    let table = TableSpec::new("types")
        .column("signed", 2, ColumnType::Signed, Rule::Key)
        .column("text", 8, ColumnType::Text, Rule::First)
        .column("bin", 1, ColumnType::Bin, Rule::First)
        .column("dec", 4, ColumnType::Dec, Rule::First)
        .column("hex", 3, ColumnType::Hex, Rule::First)
        .column("stamp", 4, ColumnType::Timestamp, Rule::First)
        .column("timeval", 8, ColumnType::Timeval, Rule::First)
        .column("uinthex", 4, ColumnType::UnsignedHex, Rule::First)
        .column("odd", 3, ColumnType::Unsigned, Rule::First)
        .column("double", 8, ColumnType::Double, Rule::First)
        .column("hidden", 4, ColumnType::Hidden, Rule::First)
        .row(&[
            Put::Signed(-3),
            Put::Text("abc"),
            Put::Bytes(&[0xa5]),
            Put::Bytes(&[10, 0, 0, 1]),
            Put::Bytes(&[0xff, 0x0a, 0]),
            Put::Unsigned(1_700_000_000),
            Put::Timeval(12, 34),
            Put::Unsigned(0xbeef),
            Put::Unsigned(5),
            Put::Double(0.25),
            Put::Unsigned(9),
        ]);
    let segment = segment("s", &SegmentSpec::new(1).table(table));
    let rows = segment.rows("types", Options::default()).unwrap().unwrap();
    assert_eq!(
        rows.to_csv(),
        "signed,text,bin,dec,hex,stamp,timeval,uinthex,odd,double\n\
         -3,abc,1010:0101,10.0.0.1,FF:0A:00,1700000000,12.000034,BEEF,0,0.25\n"
    );
    let all = segment
        .rows(
            "types",
            Options {
                hidden: true,
                ..Options::default()
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(all.columns.len(), 11);
    assert_eq!(all.rows[0][10], "");
}

#[test]
fn a_dropped_column_is_left_out() {
    let table = TableSpec::new("t")
        .column("key", 4, ColumnType::Unsigned, Rule::Key)
        .column("gone", 4, ColumnType::Unsigned, Rule::Sum)
        .dropped()
        .row(&[Put::Unsigned(1), Put::Unsigned(2)]);
    let segment = segment("s", &SegmentSpec::new(1).table(table));
    assert_eq!(
        segment
            .rows("t", Options::default())
            .unwrap()
            .unwrap()
            .to_csv(),
        "key\n1\n"
    );
}

#[test]
fn bytes_that_are_not_a_segment_are_refused() {
    let good = SegmentSpec::new(1).encode();
    assert_eq!(
        Segment::parse("s", good[..100].to_vec()).unwrap_err().class,
        Class::Invalid
    );
    let mut magic = good.clone();
    magic[0] = b'X';
    assert_eq!(
        Segment::parse("s", magic).unwrap_err().class,
        Class::Invalid
    );
    let mut version = good.clone();
    version[0x22] = 9;
    assert_eq!(
        Segment::parse("s", version).unwrap_err().class,
        Class::Unsupported
    );
    let mut table = good;
    // The root of `.table` points at a slab that is not allocated.
    table[64 + 49..64 + 53].copy_from_slice(&(5u32 << 8 | 0xff).to_le_bytes());
    assert_eq!(
        Segment::parse("s", table).unwrap_err().class,
        Class::Invalid
    );
}

/// A source that gives one set of bytes for each read.
struct Reads(Mutex<Vec<Vec<u8>>>);

impl ByteSource for Reads {
    fn read_all(&self, _: &Call, _: u64) -> Result<Vec<u8>, Problem> {
        let mut reads = self.0.lock().unwrap();
        Ok(if reads.len() > 1 {
            reads.remove(0)
        } else {
            reads[0].clone()
        })
    }

    fn name(&self) -> &'static str {
        "tmm0"
    }
}

#[test]
fn a_live_segment_is_read_again_until_its_structure_is_still() {
    let at = |generation, dirty| SegmentSpec::new(1).generation(generation, dirty).encode();
    let call = Call::new();
    // Dirty, then changed between the two reads, then still.
    let source = Reads(Mutex::new(vec![
        at(3, true),
        at(3, false),
        at(4, false),
        at(4, false),
        at(4, false),
    ]));
    let segment = read(&call, &source, Freshness::Live { attempts: 4 }).unwrap();
    assert_eq!(segment.generation(), 4);

    let busy = Reads(Mutex::new(vec![at(5, true)]));
    let error = read(&call, &busy, Freshness::Live { attempts: 3 }).unwrap_err();
    assert_eq!(error.class, Class::Stale);
    assert_eq!(error.code, "bigip.tmstat.unstable");

    let saved = read(&call, &busy, Freshness::Saved).unwrap_err();
    assert_eq!(saved.code, "bigip.tmstat.changing");
    let file = bigip_transport_file::Bytes::new("snapshot", at(0, false));
    assert_eq!(
        read(&call, &file, Freshness::Saved).unwrap().generation(),
        0
    );
}

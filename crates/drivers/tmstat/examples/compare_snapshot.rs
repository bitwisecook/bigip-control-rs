// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Capture `tmctl -c -d SNAPSHOT TABLE` from a frozen device snapshot directory.
//! Preserve that directory, the exact file list in tmctl subscription order,
//! and its CSV output together. Supply every subscribed segment in that order.
//! Use `--ignore-intermediate-keys` only if the capture used tmctl's `-I`.
//! The caller supplies the capture provenance. The comparison uses local files.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::io::Read;
use std::path::PathBuf;

use bigip_call::Call;
use bigip_driver_tmstat::{ColumnType, Freshness, Options, Segment, merge, read};
use bigip_transport_file::File;

const USAGE: &str =
    "compare_snapshot [--ignore-intermediate-keys] TABLE TMCTL.csv SEGMENT [SEGMENT ...]";

fn main() -> Result<(), Box<dyn Error>> {
    // The user gives the table, the output of tmctl and the segments.
    let mut args = std::env::args_os().skip(1).peekable();
    let ignore_intermediate_keys = args
        .next_if(|arg| arg == "--ignore-intermediate-keys")
        .is_some();
    let table = args.next().ok_or(USAGE)?.into_string().map_err(|_| USAGE)?;
    let capture = PathBuf::from(args.next().ok_or(USAGE)?);
    let mut paths = BTreeSet::new();
    let call = Call::new();
    let mut segments = Vec::new();
    // Read each segment one time. A segment that is there two times would count two times.
    for path in args {
        let path = fs::canonicalize(PathBuf::from(path))?;
        if !paths.insert(path.clone()) {
            return Err(format!("segment supplied twice: {}", path.display()).into());
        }
        segments.push(read(&call, &File::new(path), Freshness::Saved)?);
    }
    if segments.is_empty() {
        return Err(USAGE.into());
    }
    // Compare the two outputs. A difference is an error.
    let count = compare(
        &segments,
        &table,
        Options {
            ignore_intermediate_keys,
            ..Options::default()
        },
        fs::File::open(capture)?,
    )?;
    println!("Matched {count} rows across {} segments", segments.len());
    Ok(())
}

// Merges the segments as tmctl does, and compares each row with the output of tmctl.
fn compare(
    segments: &[Segment],
    table: &str,
    options: Options,
    capture: impl Read,
) -> Result<usize, Box<dyn Error>> {
    let layout = segments
        .iter()
        .find_map(|segment| segment.table(table))
        .ok_or("table absent from all supplied segments")?;
    let merged = merge(segments, table, options)?.ok_or("table absent from the merge")?;
    let columns: BTreeMap<_, _> = merged
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| (column.name.as_str(), index))
        .collect();
    // The two outputs must have the same columns. Their order can be different.
    let mut csv = csv::Reader::from_reader(capture);
    let header = csv.headers()?.clone();
    let positions: BTreeMap<_, _> = header
        .iter()
        .enumerate()
        .map(|(i, name)| (name, i))
        .collect();
    if columns.len() != merged.columns.len()
        || positions.len() != header.len()
        || !positions.keys().eq(columns.keys())
    {
        return Err("tmctl and tmstat must have the same unique column names".into());
    }
    let projection: Vec<_> = columns
        .iter()
        .map(|(name, &index)| {
            let kind = layout
                .column(name)
                .expect("merged column has a definition")
                .kind;
            (index, positions[name], kind)
        })
        .collect();
    // Put the columns in one order, and write each number in one form.
    let mut merged_rows = merged
        .rows
        .iter()
        .map(|row| {
            projection
                .iter()
                .map(|&(i, _, kind)| normalize(&row[i], kind))
                .collect()
        })
        .collect::<Result<Vec<Vec<_>>, _>>()?;
    let mut csv_rows = csv
        .records()
        .map(|record| {
            let record = record?;
            projection
                .iter()
                .map(|&(_, i, kind)| normalize(&record[i], kind))
                .collect()
        })
        .collect::<Result<Vec<Vec<_>>, Box<dyn Error>>>()?;
    let count = merged_rows.len();
    // Row order can differ between the outputs. Keep repeated rows and compare
    // whole rows, so a counter cannot move to another key and still match.
    merged_rows.sort_unstable();
    csv_rows.sort_unstable();
    if merged_rows != csv_rows {
        let first = merged_rows
            .iter()
            .zip(&csv_rows)
            .position(|(merged, captured)| merged != captured)
            .unwrap_or(count.min(csv_rows.len()));
        return Err(format!(
            "table {table} differs at sorted row {} (tmstat: {count} rows, tmctl: {} rows)",
            first + 1,
            csv_rows.len()
        )
        .into());
    }
    Ok(count)
}

// Gives each number the same form, for example without a zero in front.
fn normalize(value: &str, kind: ColumnType) -> Result<String, Box<dyn Error>> {
    let value = match kind {
        ColumnType::Signed => value.parse::<i64>()?.to_string(),
        ColumnType::Unsigned | ColumnType::Counter | ColumnType::Gauge => {
            value.parse::<u64>()?.to_string()
        }
        _ => value.to_owned(),
    };
    Ok(value)
}

#[cfg(all(test, feature = "writer"))]
mod tests {
    use bigip_driver_tmstat::Rule;
    use bigip_driver_tmstat::writer::{Put, SegmentSpec, TableSpec};

    use super::*;

    #[test]
    fn compares_frozen_segments_without_losing_integer_precision_or_row_identity() {
        let make_segment = |id, web, api| {
            let bytes = SegmentSpec::new(id)
                .table(
                    TableSpec::new("virtual")
                        .column("name", 8, ColumnType::Text, Rule::Key)
                        .column("hits", 8, ColumnType::Counter, Rule::Sum)
                        .row(&[Put::Text("web"), Put::Unsigned(web)])
                        .row(&[Put::Text("api"), Put::Unsigned(api)]),
                )
                .encode();
            Segment::parse(&id.to_string(), bytes).unwrap()
        };
        let segments = [
            make_segment(1, 9_007_199_254_740_992, 1),
            make_segment(2, 1, 2),
        ];
        let check = |csv: &str| compare(&segments, "virtual", Options::default(), csv.as_bytes());
        assert_eq!(
            check("hits,name\n03,api\n9007199254740993,web\n").unwrap(),
            2
        );
        assert!(check("hits,name\n3,api\n9007199254740992,web\n").is_err());
        assert!(check("hits,name\n3,web\n9007199254740993,api\n").is_err());
        assert!(check("hits,name\n3,api\n9007199254740993,web\n3,api\n").is_err());
        assert!(check("hits,name,name\n3,api,api\n").is_err());
    }
}

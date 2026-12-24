// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Counts the properties that the catalogue has no type or link for, at every
//! depth. The count of each kind is in `fixtures/typing/open.tsv`, and the test
//! fails if a count goes up. With `BIGIP_WRITE_FIXTURES=1`, the test writes the
//! file, and also a list of the open properties in `target/open-properties.tsv`.
//!
//! The properties are those that the catalogue names. These have no name there
//! yet, so the count does not see them:
//! - a property that only a read of a device, tmsh or an archive shows
//! - the statistics
//! - each kind without properties, which the test prints.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use bigip_adaptor::catalogue;
use bigip_object::catalogue::{Part, Record};

/// A property that stays text, with the reason.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Exception {
    /// The last part of the path of the property.
    property: String,
    /// The kinds. Every kind without them.
    #[serde(default)]
    kinds: Vec<String>,
    reason: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Exceptions {
    exception: Vec<Exception>,
}

fn is_open(record: &Record, blocks: &BTreeSet<&str>) -> bool {
    let mut words = record.get("keywords").unwrap_or("none").split(',');
    match record.get("form").unwrap_or_default() {
        "integer" | "flag" | "address" | "endpoint" | "network" | "list" | "code" => false,
        "link" | "links" | "monitors" | "parts" => record.get("to").is_none(),
        "text" => record.get("content").is_none() && words.all(|word| word == "none"),
        "block" | "blocks" => !blocks.contains(&*record.id),
        _ => true,
    }
}

#[test]
fn no_kind_has_more_properties_without_a_type_or_link() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/typing");
    let text = std::fs::read_to_string(folder.join("exceptions.toml")).unwrap();
    let exceptions: Exceptions = toml::from_str(&text).unwrap();
    assert!(exceptions.exception.iter().all(|e| !e.reason.is_empty()));
    let is_exception = |kind: &str, path: &str| {
        let last = path.rsplit('/').next();
        exceptions.exception.iter().any(|e| {
            last == Some(&e.property) && (e.kinds.is_empty() || e.kinds.iter().any(|k| k == kind))
        })
    };

    let records: Vec<_> = ["field", "member"]
        .into_iter()
        .flat_map(|record| catalogue().records_of(Part::Model, record))
        .collect();
    let blocks: BTreeSet<&str> = records
        .iter()
        .filter_map(|r| r.id.rsplit_once('/').map(|(owner, _)| owner))
        .filter(|owner| owner.contains('#'))
        .collect();
    // A reviewed field can have the same path as a row of a public table.
    let mut properties: BTreeMap<&str, bool> = BTreeMap::new();
    for record in &records {
        let open = is_open(record, &blocks);
        let known = properties.entry(&record.id).or_insert(open);
        *known &= open;
    }
    let mut counts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let (mut nested, mut nested_open) = (0, 0);
    let mut list = String::from("kind\tproperty\n");
    for (id, open) in &properties {
        let (kind, path) = id.split_once('#').unwrap();
        let open = *open && !is_exception(kind, path);
        let count = counts.entry(kind).or_default();
        count.0 += usize::from(open);
        count.1 += 1;
        if path.contains('/') {
            nested += 1;
            nested_open += usize::from(open);
        }
        if open {
            writeln!(list, "{kind}\t{path}").unwrap();
        }
    }
    let open: usize = counts.values().map(|(open, _)| open).sum();
    let kinds = catalogue().kinds();
    let empty: Vec<_> = kinds
        .iter()
        .map(|k| &*k.id)
        .filter(|k| !counts.contains_key(k))
        .collect();
    println!(
        "{} kinds have {} properties: {open} are open, {nested_open} of them nested, of {nested} nested. {} kinds have none: {}",
        counts.len(),
        properties.len(),
        empty.len(),
        empty.join(" ")
    );

    let file = folder.join("open.tsv");
    if std::env::var_os("BIGIP_WRITE_FIXTURES").is_some() {
        let mut text = String::from("kind\topen\tproperties\n");
        for (kind, (open, all)) in &counts {
            writeln!(text, "{kind}\t{open}\t{all}").unwrap();
        }
        std::fs::write(&file, text).unwrap();
        std::fs::write(folder.join("../../target/open-properties.tsv"), list).unwrap();
        return;
    }
    let text = std::fs::read_to_string(&file).unwrap();
    let known: BTreeMap<&str, usize> = text
        .lines()
        .skip(1)
        .map(|line| {
            let mut cells = line.split('\t');
            (
                cells.next().unwrap(),
                cells.next().unwrap().parse().unwrap(),
            )
        })
        .collect();
    let more: Vec<_> = counts
        .iter()
        .map(|(kind, (open, _))| (kind, known.get(kind).copied().unwrap_or(0), open))
        .filter(|(_, before, now)| *now > before)
        .map(|(kind, before, now)| format!("{kind}: {before} before, {now} now"))
        .collect();
    assert!(
        more.is_empty(),
        "more properties have no type or link. Give each a type, or a reason in fixtures/typing/exceptions.toml. \
         If they are new to the catalogue, write the file with BIGIP_WRITE_FIXTURES=1.\n{}",
        more.join("\n")
    );
}

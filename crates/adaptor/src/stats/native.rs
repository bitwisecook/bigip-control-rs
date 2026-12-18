// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rows of iControl REST `/stats` and of tmsh `show` with `field-fmt`.

use bigip_call::{Advice, Class, Problem};
use serde_json::Value as Json;

use super::{Driver, NativeRow, NativeRows, RowsOf};

/// The rows of a REST `/stats` reply. Each `entries` object whose fields have
/// a `value` or a `description` is one row. A field with `nestedStats` holds
/// rows of its own.
#[must_use]
pub fn rest_rows(reply: &Json) -> NativeRows {
    fn walk(value: &Json, out: &mut Vec<NativeRow>) {
        let Some(entries) = value.get("entries").and_then(Json::as_object) else {
            return;
        };
        let mut row = NativeRow::new();
        for (name, field) in entries {
            if let Some(nested) = field.get("nestedStats") {
                walk(nested, out);
            } else if let Some(number) = field.get("value") {
                let text = number
                    .as_u64()
                    .map_or_else(|| number.to_string(), |n| n.to_string());
                row.insert(name.as_str().into(), text.into());
            } else if let Some(text) = field.get("description").and_then(Json::as_str) {
                row.insert(name.as_str().into(), text.into());
            }
        }
        if !row.is_empty() {
            out.push(row);
        }
    }
    let mut rows = Vec::new();
    walk(reply, &mut rows);
    NativeRows {
        driver: Driver::Rest,
        rows,
        rules: std::collections::BTreeMap::new(),
    }
}

/// One block of `field-fmt` output: its header, its lines and its blocks.
#[derive(Debug, Default)]
struct Block {
    header: String,
    lines: Vec<(String, String)>,
    blocks: Vec<Block>,
}

fn not_field_fmt(message: &str) -> Problem {
    let mut problem = Problem::new(
        Class::Invalid,
        "bigip.stats.tmsh",
        format!("the tmsh output is not field-fmt: {message}"),
    );
    problem.retry = Advice::Never;
    problem
}

fn blocks(text: &str) -> Result<Vec<Block>, Problem> {
    let mut stack: Vec<Block> = vec![Block::default()];
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "}" {
            let block = stack.pop().ok_or_else(|| not_field_fmt("a } too many"))?;
            stack
                .last_mut()
                .ok_or_else(|| not_field_fmt("a } too many"))?
                .blocks
                .push(block);
        } else if let Some(header) = line.strip_suffix('{') {
            stack.push(Block {
                header: header.trim().into(),
                ..Block::default()
            });
        } else {
            let (name, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(value);
            stack
                .last_mut()
                .ok_or_else(|| not_field_fmt("a line outside a block"))?
                .lines
                .push((name.into(), value.into()));
        }
    }
    let root = stack.pop().ok_or_else(|| not_field_fmt("no blocks"))?;
    if !stack.is_empty() {
        return Err(not_field_fmt("a block has no }"));
    }
    Ok(root.blocks)
}

/// The rows of tmsh `show` output with `field-fmt`. Each block of the
/// command is one row, with its header name as `@name`. For a kind with a
/// section, such as the members of a pool, each block in the section is one
/// row, with its header as `@name` and the name of the block around it as
/// `@owner`.
///
/// # Errors
/// `invalid` for output whose blocks are not closed.
pub fn tmsh_rows(of: &RowsOf, text: &str) -> Result<NativeRows, Problem> {
    let name = |header: &str| -> Box<str> {
        of.tmsh_header
            .as_deref()
            .and_then(|words| header.strip_prefix(words))
            .unwrap_or(header)
            .trim()
            .into()
    };
    let row = |block: &Block| -> NativeRow {
        block
            .lines
            .iter()
            .map(|(k, v)| (k.as_str().into(), v.as_str().into()))
            .collect()
    };
    let mut rows = Vec::new();
    for block in blocks(text)? {
        if let Some(section) = &of.tmsh_section {
            let owner = name(&block.header);
            for part in block
                .blocks
                .iter()
                .filter(|b| b.header == **section)
                .flat_map(|b| &b.blocks)
            {
                let mut row = row(part);
                row.insert("@name".into(), part.header.as_str().into());
                row.insert("@owner".into(), owner.clone());
                rows.push(row);
            }
        } else {
            let mut row = row(&block);
            row.insert("@name".into(), name(&block.header));
            rows.push(row);
        }
    }
    Ok(NativeRows {
        driver: Driver::Tmsh,
        rows,
        rules: std::collections::BTreeMap::new(),
    })
}

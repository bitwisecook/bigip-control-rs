// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The rows of iControl REST `/stats` and of tmsh `show` with `field-fmt`.

use bigip_call::{Advice, Class, Problem};
use bigip_conf_tree::tmsh::show::{self, Section};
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

fn not_field_fmt(message: &str) -> Problem {
    let mut problem = Problem::new(
        Class::Invalid,
        "bigip.stats.tmsh",
        format!("the tmsh output is not field-fmt: {message}"),
    );
    problem.retry = Advice::Never;
    problem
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
    let show = show::field_fmt(text);
    if !show.complete {
        return Err(not_field_fmt(
            "a line outside a block, or a block without its }",
        ));
    }
    let name = |section: &Section| -> Box<str> {
        of.tmsh_header
            .as_deref()
            .and_then(|kind| section.named(kind))
            .unwrap_or(&section.header)
            .into()
    };
    let row = |section: &Section| -> NativeRow {
        section
            .fields
            .iter()
            .map(|field| (field.path.as_str().into(), field.value.as_str().into()))
            .collect()
    };
    let mut rows = Vec::new();
    for object in &show.sections {
        if let Some(part) = &of.tmsh_section {
            let owner = name(object);
            for member in object
                .sections
                .iter()
                .filter(|section| section.header == **part)
                .flat_map(|section| &section.sections)
            {
                let mut row = row(member);
                row.insert("@name".into(), member.named("").unwrap_or_default().into());
                row.insert("@owner".into(), owner.clone());
                rows.push(row);
            }
        } else {
            let mut row = row(object);
            row.insert("@name".into(), name(object));
            rows.push(row);
        }
    }
    Ok(NativeRows {
        driver: Driver::Tmsh,
        rows,
        rules: std::collections::BTreeMap::new(),
    })
}

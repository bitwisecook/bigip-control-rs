// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Prints, as JSON, the fields of each kind that a plan can create or change,
//! and what a change can do with each one. A generator for a host reads the
//! list and leaves out a kind or a field that is not in it.
//!
//! `cargo run -p bigip-adaptor --example managed_fields > fields.json`

use std::collections::{BTreeMap, BTreeSet};

use bigip_adaptor::{CODE, catalogue, schema};
use bigip_call::secret::is_secret_field;
use bigip_driver_rest::routes::RouteCatalogue;
use bigip_object::catalogue::Part;
use bigip_object::{Form, Kind, KindSchema};
use serde_json::{Map, Value, json};

// The name of each form, and the kinds that a link can have.
fn form(form: &Form) -> (&'static str, Vec<String>) {
    let paths = |kinds: &[Kind]| kinds.iter().map(Kind::path).collect();
    match form {
        Form::Text => ("text", vec![]),
        Form::Integer => ("integer", vec![]),
        Form::Time => ("time", vec![]),
        Form::Flag => ("flag", vec![]),
        Form::Address => ("address", vec![]),
        Form::Endpoint(to) => ("endpoint", paths(to)),
        Form::Network => ("network", vec![]),
        Form::Target => ("target", vec![]),
        Form::Link(to) => ("link", paths(to)),
        Form::List(_) => ("list", vec![]),
        Form::Links(to) => ("links", paths(to)),
        Form::Monitors(to) => ("monitors", paths(to)),
        Form::Parts(kind) => ("parts", vec![kind.path()]),
        Form::Block(kind) => ("block", vec![kind.path()]),
        Form::Blocks(kind) => ("blocks", vec![kind.path()]),
    }
}

/// What REST can do with the objects of a kind: `change`, `create` for a kind
/// that it can only make and delete, or `none`, such as a report or a table of
/// the running system. A kind without a route in the catalogue has its own
/// writer, so it can change.
fn writes(path: &str) -> &'static str {
    let base = format!("/mgmt/tm/{path}");
    let item = format!("{base}/{{");
    let mut known = false;
    let mut methods = BTreeSet::new();
    for endpoint in RouteCatalogue::v21().endpoints() {
        let of_item = endpoint
            .path()
            .strip_prefix(&item)
            .is_some_and(|rest| !rest.contains('/'));
        if endpoint.path() != base && !of_item {
            continue;
        }
        known = true;
        methods.extend(endpoint.captures.values().flat_map(|c| &c.allow));
        methods.extend(endpoint.vendor.iter().flat_map(|v| &v.methods));
        methods.extend(endpoint.templates.iter().flat_map(|t| &t.documented));
    }
    let has = |method: &str| methods.iter().any(|m| *m == method);
    if !known || has("PATCH") || has("PUT") {
        "change"
    } else if has("POST") && has("DELETE") {
        "create"
    } else {
        "none"
    }
}

// One row for each field: its form, its names in tmsh and REST, and what a change can do with it.
fn fields(kind: &KindSchema, writes: &'static str) -> Map<String, Value> {
    let mut out = Map::new();
    for field in &kind.fields {
        let (form, to) = form(&field.form);
        // How a caller writes it: `change` is at any time, and `create` is only in a new object.
        // `none` is for a field that only the device sets. It is also for a field without a lab
        // result that shows that the device keeps the change.
        let read_only = field.device || field.unproven_write || field.form.block().is_some();
        let write = match (read_only, field.fixed) {
            (true, _) => "none",
            (_, true) => "create",
            _ => writes,
        };
        let mut row = json!({
            "form": form,
            "tmsh": field.tmsh,
            "rest": field.rest,
            "write": write,
        });
        if !to.is_empty() {
            row["to"] = json!(to);
        }
        if !field.keywords.is_empty() {
            row["keywords"] = json!(field.keywords);
        }
        if let Some(default) = &field.omitted {
            row["default"] = json!(default);
        }
        if is_secret_field(&field.name) {
            row["secret"] = json!(true);
        }
        out.insert(field.name.to_string(), row);
    }
    if let Some(rest) = &kind.code {
        let row = json!({"form": "code", "rest": rest, "write": writes});
        out.insert(CODE.into(), row);
    }
    out
}

/// Every kind with a field that a plan can create or change, by its path.
#[must_use]
pub fn list() -> Value {
    let described = catalogue().schema();
    let runtime = catalogue().records_of(Part::Model, "runtime");
    let runtime: BTreeSet<_> = runtime.map(|record| &*record.id).collect();
    let blocks: BTreeSet<_> = schema()
        .kinds()
        .flat_map(|kind| kind.fields.iter().filter_map(|field| field.form.block()))
        .collect();
    let kinds: BTreeMap<String, Value> = schema()
        .kinds()
        .filter_map(|kind| {
            let path = kind.kind.path();
            if runtime.contains(&*path) {
                return None;
            }
            // The library itself describes some entries, such as the profiles
            // of a virtual server.
            let reviewed = if let Some(entry) = catalogue().kind(&path) {
                entry.reviewed
            } else if blocks.contains(&kind.kind) {
                // A nested block is a value of its object, and no object.
                return None;
            } else {
                let (owner, entry) = path.rsplit_once('/')?;
                if entry == "step" || !owner.contains('/') {
                    return None;
                }
                described.get(&Kind::new(owner))?;
                true
            };
            let writes = if reviewed { "change" } else { writes(&path) };
            if writes == "none" {
                return None;
            }
            let fields = fields(kind, writes);
            let row = json!({"reviewed": reviewed, "fields": fields});
            (!fields.is_empty()).then_some((path, row))
        })
        .collect();
    json!({"kinds": kinds})
}

#[cfg_attr(test, expect(dead_code))]
fn main() {
    println!("{:#}", list());
}

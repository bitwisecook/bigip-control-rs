// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Prints, as JSON, the fields of each kind that a plan can read, and what a
//! change can do with each one. A generator for a host reads the list and
//! leaves out a field that is not in it, because a plan refuses such a field.
//!
//! `cargo run -p bigip-adaptor --example managed_fields > fields.json`

use std::collections::BTreeMap;

use bigip_adaptor::{CODE, catalogue, schema};
use bigip_call::secret::is_secret_field;
use bigip_object::{Form, KindSchema};
use serde_json::{Map, Value, json};

fn form(form: &Form) -> (&'static str, Vec<String>) {
    let paths = |kinds: &[bigip_object::Kind]| kinds.iter().map(bigip_object::Kind::path).collect();
    match form {
        Form::Text => ("text", vec![]),
        Form::Integer => ("integer", vec![]),
        Form::Flag => ("flag", vec![]),
        Form::Address => ("address", vec![]),
        Form::Endpoint(to) => ("endpoint", paths(to)),
        Form::Network => ("network", vec![]),
        Form::Link(to) => ("link", paths(to)),
        Form::Links(to) => ("links", paths(to)),
        Form::Monitors(to) => ("monitors", paths(to)),
        Form::Parts(kind) => ("parts", vec![kind.path()]),
    }
}

fn fields(kind: &KindSchema) -> Map<String, Value> {
    let mut out = Map::new();
    for field in &kind.fields {
        let (form, to) = form(&field.form);
        // How a caller writes it: `change` at any time, `create` only in a
        // new object, `none` when only the device sets it.
        let write = match (field.device, field.fixed) {
            (true, _) => "none",
            (_, true) => "create",
            _ => "change",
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
        let row = json!({"form": "code", "rest": rest, "write": "change"});
        out.insert(CODE.into(), row);
    }
    out
}

/// Every kind with a field, by its path.
#[must_use]
pub fn list() -> Value {
    let described = catalogue().schema();
    let kinds: BTreeMap<String, Value> = schema()
        .kinds()
        .filter_map(|kind| {
            let path = kind.kind.path();
            described.get(&kind.kind)?;
            let reviewed = catalogue().kind(&path)?.reviewed;
            let fields = fields(kind);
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

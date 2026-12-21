// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Portable results for statistics facets.

use bigip_adaptor::port::{key_json, value_json};
use bigip_control::stats::Facet;
use serde_json::{Map, Value, json};

/// The facet's samples and diagnostics. The view itself stays with the caller.
#[must_use]
pub fn snapshot(facet: &Facet) -> Value {
    snapshot_with(facet, |value| value)
}

/// A facet for consumers whose JSON decoders have fixed-precision numbers.
/// Integer statistic values are represented by `{"integer":"decimal"}`.
#[must_use]
pub fn snapshot_tagged(facet: &Facet) -> Value {
    snapshot_with(facet, tag_integers)
}

fn tag_integers(value: Value) -> Value {
    match value {
        Value::Number(number) => json!({"integer": number.to_string()}),
        Value::Array(items) => Value::Array(items.into_iter().map(tag_integers).collect()),
        other => other,
    }
}

fn snapshot_with(facet: &Facet, encode: impl Fn(Value) -> Value) -> Value {
    let samples: Vec<_> = facet
        .all_samples()
        .map(|sample| {
            let values: Map<_, _> = sample
                .values
                .iter()
                .map(|(id, value)| (id.as_str().to_owned(), encode(value_json(value))))
                .collect();
            json!({
                "object": key_json(&sample.object),
                "source": sample.source.0.as_ref(),
                "epoch": sample.epoch.as_ref().map(|epoch| epoch.0.as_ref()),
                "time_unix_ns": sample.time_unix_ns().map(|time| time.to_string()),
                "values": values,
            })
        })
        .collect();
    let unjoined: Vec<_> = facet
        .unjoined()
        .iter()
        .map(|row| {
            json!({
                "kind": row.kind.path(),
                "keys": row.keys,
                "matches": row.matches.iter().map(key_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    let refused: Vec<_> = facet
        .refused()
        .iter()
        .map(|field| {
            json!({
                "object": key_json(&field.object),
                "statistic": field.statistic.as_str(),
                "text": field.text.as_ref(),
            })
        })
        .collect();
    json!({
        "authority": facet.view().authority(),
        "samples": samples,
        "unjoined": unjoined,
        "refused": refused,
    })
}

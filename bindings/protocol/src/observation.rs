// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Typed field values and exact revision numbers for JSON clients.

use bigip_control::inventory::Classification;
use bigip_control::{FieldState, ObjectRef, Observation, Presence, Value};
use serde_json::{Map, Value as Json, json};

/// Encode the type and value of a field. Integers use decimal strings to
/// preserve every digit for JavaScript clients.
#[must_use]
pub fn value_out(value: &Value) -> Json {
    match value {
        Value::Text(text) => json!({"type": "text", "value": text.as_ref()}),
        Value::Integer(n) => json!({"type": "integer", "value": n.to_string()}),
        Value::Flag(flag) => json!({"type": "flag", "value": flag}),
        Value::Address(address) => json!({"type": "address", "value": address.to_string()}),
        Value::Endpoint(endpoint) => json!({"type": "endpoint", "value": endpoint.to_string()}),
        Value::List(items) => {
            json!({"type": "list", "value": items.iter().map(value_out).collect::<Vec<_>>()})
        }
    }
}

fn key_out(key: &ObjectRef) -> Json {
    json!({"kind": key.kind.path(), "name": key.name.as_deref()})
}

/// Encode the key, presence, source, revision and fields of an observation.
#[must_use]
pub fn observation_out(observation: &Observation) -> Json {
    observation_with_classification(observation, Classification::of(observation))
}

/// Encode a projected observation with the classification of the pinned row.
///
/// The row projection can omit the marker field while retaining its evidence.
#[must_use]
pub fn observation_with_classification(
    observation: &Observation,
    classification: Classification<'_>,
) -> Json {
    let (kind, evidence) = match classification {
        Classification::System(evidence) => ("system", Some(evidence)),
        Classification::User(evidence) => ("user", Some(evidence)),
        _ => ("unknown", None),
    };
    let classification = evidence.map_or_else(
        || json!({"kind": kind}),
        |evidence| {
            let provenance = evidence.provenance();
            json!({
                "kind": kind,
                "field": evidence.field(),
                "source": provenance.source,
                "revision": provenance.revision.map(|revision| revision.to_string()),
            })
        },
    );
    let fields: Map<String, Json> = observation
        .fields
        .iter()
        .map(|(name, state)| {
            let field = match state {
                FieldState::Known { value, .. } => {
                    json!({"state": "known", "value": value_out(value)})
                }
                FieldState::ExplicitNull => json!({"state": "null"}),
                FieldState::Unset => json!({"state": "unset"}),
                FieldState::Unread(_) => json!({"state": "unread"}),
                FieldState::Opaque(raw) => json!({"state": "opaque", "raw": raw}),
            };
            (name.to_string(), field)
        })
        .collect();
    json!({
        "key": key_out(&observation.key),
        "source": observation.provenance.source,
        "presence": match observation.presence {
            Presence::Present => "present",
            Presence::Absent => "absent",
            Presence::Unknown(_) => "unknown",
        },
        "revision": observation.provenance.revision.map(|r| r.to_string()),
        "classification": classification,
        "fields": fields,
        "parts": observation
            .parts
            .iter()
            .map(|(name, part)| json!([name, observation_out(part)]))
            .collect::<Vec<_>>(),
        "blocks": observation
            .blocks
            .iter()
            .map(|(field, blocks)| json!([field, blocks.iter().map(observation_out).collect::<Vec<_>>()]))
            .collect::<Vec<_>>(),
    })
}

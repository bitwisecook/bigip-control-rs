// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Tables: the records of a data group. Each record is one entry with its own
//! edit, so the records of other writers stay.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;
use bigip_object::{ObjectRef, Value};
use bigip_planner::{Desired, Edit};
use serde_json::Value as Json;

use super::invalid;

const GROUP: &str = "ltm/data-group/internal";
/// No device has shown that a record keeps these characters.
const UNPROVEN: [char; 5] = ['\n', '\r', '\0', '"', '\\'];

/// Whether a field of a component states its table and not a native field.
pub(super) fn is_table_field(key: &ObjectRef, field: &str) -> bool {
    key.kind.path() == GROUP && matches!(field, "records" | "unlisted")
}

/// The edits of the records that a component lists. A null record has no data.
pub(super) fn edits(key: &ObjectRef, spec: &BTreeMap<String, Json>) -> Result<Vec<Edit>, Problem> {
    if key.kind.path() != GROUP {
        return Ok(vec![]);
    }
    if let Some(unlisted) = spec.get("unlisted")
        && unlisted != "preserve"
    {
        return Err(invalid(format!(
            "{key} can only preserve the unlisted records"
        )));
    }
    let records = match spec.get("records") {
        None => return Ok(vec![]),
        Some(Json::Object(records)) => records,
        Some(_) => return Err(invalid(format!("{key} needs its records as a map"))),
    };
    let addresses = spec.get("type").is_some_and(|value| value == "ip");
    records
        .iter()
        .map(|(name, data)| {
            if name.is_empty() || name.contains(UNPROVEN) {
                return Err(invalid(format!("{key} has a record with an invalid key")));
            }
            // The device adds the prefix, and then the key is another one.
            if addresses && !name.contains('/') {
                return Err(invalid(format!(
                    "{key} record {name} needs its prefix length, such as {name}/{}",
                    if name.contains(':') { 128 } else { 32 }
                )));
            }
            let data = match data {
                Json::Null => None,
                Json::String(text) if !text.contains(UNPROVEN) => Some(text.clone()),
                Json::Number(number) => Some(number.to_string()),
                Json::Bool(flag) => Some(flag.to_string()),
                _ => {
                    return Err(invalid(format!(
                        "{key} record {name} needs one line of text without quotes, a number or a boolean"
                    )));
                }
            };
            // The group that states no data leaves the data of a record alone.
            let desired: BTreeMap<Box<str>, Desired> = data
                .map(|data| ("data".into(), Desired::Value(Value::Text(data.into()))))
                .into_iter()
                .collect();
            Ok(Edit::Converge {
                key: key.clone().part(format!("{GROUP}/records").as_str(), name),
                managed: desired.keys().cloned().collect::<BTreeSet<_>>(),
                desired,
            })
        })
        .collect()
}

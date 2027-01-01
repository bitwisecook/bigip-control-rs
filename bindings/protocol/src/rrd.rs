// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use bigip_control::{Call, Problem, stats::rrd};
use serde::Deserialize;
use serde_json::Value;

use crate::Failure;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    dataset: rrd::Dataset,
    start: u64,
    end: u64,
    resolution: u32,
}

impl Selection {
    pub(crate) fn query(self) -> Result<rrd::Query, Problem> {
        rrd::Query::new(self.dataset, self.start, self.end, self.resolution)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedHistory {
    query: Selection,
    output: String,
}

pub(crate) fn decode(input: Value) -> Result<Value, Failure> {
    let SavedHistory { query, output } = serde_json::from_value(input)?;
    let decoded = rrd::decode_history(&Call::new(), query.query()?, output.as_bytes())?;
    Ok(serde_json::to_value(decoded)?)
}

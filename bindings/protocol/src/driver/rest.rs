// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bindings for the native REST route catalogue and inspection driver.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use bigip_control::driver::rest::routes::{EndpointPath, bind_catalogued};

use crate::{Failure, refused_input};

pub mod inventory_wire;

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(not(target_family = "wasm"))]
pub use native::inspect_session;
#[cfg(not(target_family = "wasm"))]
pub(crate) use native::{inspect, inventory};

#[cfg(not(target_family = "wasm"))]
mod sampling;
#[cfg(not(target_family = "wasm"))]
pub(crate) use sampling::{connection_lookup, connections, rrd_history, timing};
#[cfg(not(target_family = "wasm"))]
pub use sampling::{
    lookup_connections, sample_connections, sample_rrd_history, sample_rule_timing,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RestBinding {
    route: String,
    #[serde(default)]
    parameters: Vec<String>,
    #[serde(default)]
    query: BTreeMap<String, String>,
}

pub(crate) fn bind_route(
    template: &str,
    parameters: &[String],
    query: &BTreeMap<String, String>,
) -> Result<EndpointPath, Failure> {
    let parameters: Vec<_> = parameters.iter().map(String::as_str).collect();
    let query: Vec<_> = query
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    Ok(bind_catalogued(template, &parameters)
        .map_err(refused_input)?
        .with_query(&query))
}

pub(crate) fn bind(input: Value) -> Result<Value, Failure> {
    let binding: RestBinding = serde_json::from_value(input)?;
    let endpoint = bind_route(&binding.route, &binding.parameters, &binding.query)?;
    Ok(Value::String(endpoint.as_str().into()))
}

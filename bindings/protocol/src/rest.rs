// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use bigip_control::routes::{EndpointPath, bind_catalogued};

use super::{Failure, invalid};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RestBinding {
    route: String,
    #[serde(default)]
    parameters: Vec<String>,
    #[serde(default)]
    query: BTreeMap<String, String>,
}

pub(super) fn bind_route(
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
        .map_err(invalid)?
        .with_query(&query))
}

pub(super) fn bind(input: Value) -> Result<Value, Failure> {
    let binding: RestBinding = serde_json::from_value(input).map_err(invalid)?;
    let endpoint = bind_route(&binding.route, &binding.parameters, &binding.query)?;
    Ok(Value::String(endpoint.as_str().into()))
}

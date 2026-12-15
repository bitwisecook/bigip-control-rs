// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::route_path::{EndpointPath, bind_path};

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

#[cfg(target_family = "wasm")]
fn catalogued(template: &str) -> bool {
    use std::sync::LazyLock;

    static TEMPLATES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
        include_str!(concat!(env!("OUT_DIR"), "/v21-paths.txt"))
            .lines()
            .collect()
    });
    TEMPLATES.binary_search(&template).is_ok()
}

#[cfg(not(target_family = "wasm"))]
fn catalogued(template: &str) -> bool {
    crate::routes::RouteCatalog::v21()
        .endpoint(template)
        .is_some()
}

pub(super) fn bind_route(
    template: &str,
    parameters: &[String],
    query: &BTreeMap<String, String>,
) -> Result<EndpointPath, Failure> {
    if !catalogued(template) {
        return Err(invalid("route is not in the v21 catalogue"));
    }
    let parameters: Vec<_> = parameters.iter().map(String::as_str).collect();
    let query: Vec<_> = query
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    Ok(bind_path(template, &parameters)
        .map_err(invalid)?
        .with_query(&query))
}

pub(super) fn bind(input: Value) -> Result<Value, Failure> {
    let binding: RestBinding = serde_json::from_value(input).map_err(invalid)?;
    let endpoint = bind_route(&binding.route, &binding.parameters, &binding.query)?;
    Ok(Value::String(endpoint.as_str().into()))
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    estate::{Manifest, Plan},
    lifecycle::{ObjectId, Observation},
    managed::{ReadConnection, ReadError, ReadSession},
};

use super::{Failure, invalid};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObserveInput {
    driver: ReadConnection,
    id: ObjectId,
    fields: Vec<String>,
    writer: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectedPreview {
    manifest: Manifest,
    drivers: BTreeMap<String, ReadConnection>,
}

#[derive(Serialize)]
struct Diagnostic {
    id: ObjectId,
    message: String,
    class: Option<String>,
    delivery: Option<String>,
}

pub(super) fn observe(input: Value) -> Result<Value, Failure> {
    let input: ObserveInput = serde_json::from_value(input).map_err(invalid)?;
    let session = ReadSession::open(input.driver).map_err(|error| driver_failure(&error))?;
    let projection = Value::Object(
        input
            .fields
            .into_iter()
            .map(|field| (field, Value::Null))
            .collect(),
    );
    let observation = session
        .observe(input.writer.as_deref(), &input.id, &projection)
        .map_err(|error| driver_failure(&error))?;
    Ok(json!({"writer": session.writer(), "observation": observation}))
}

pub(super) fn preview(input: Value) -> Result<Value, Failure> {
    let ConnectedPreview { manifest, drivers } = serde_json::from_value(input).map_err(invalid)?;
    let writers: BTreeMap<_, _> = manifest
        .authorities
        .iter()
        .map(|(id, authority)| (id.clone(), authority.writer.clone()))
        .collect();
    let plan = Plan::build(manifest).map_err(invalid)?;
    let mut sessions = BTreeMap::new();
    for (id, driver) in drivers {
        let writer = writers
            .get(&id)
            .ok_or_else(|| invalid(format!("unknown authority {id}")))?;
        let session = ReadSession::open(driver).map_err(|error| driver_failure(&error))?;
        if session
            .writer()
            .is_some_and(|registered| registered != writer)
        {
            return Err(invalid(format!(
                "driver for {id} is bound to a different writer"
            )));
        }
        sessions.insert(id, session);
    }
    let mut observed = BTreeMap::new();
    let mut diagnostics = Vec::new();
    for step in plan.steps() {
        let id = &step.object.id;
        let result = sessions
            .get(&id.authority)
            .ok_or_else(|| ReadError::Driver("no driver for this authority".into()))
            .and_then(|session| {
                session.observe(Some(&writers[&id.authority]), id, &step.object.desired)
            });
        let observation = match result {
            Ok(observation) => observation,
            Err(error) => {
                diagnostics.push(Diagnostic {
                    id: id.clone(),
                    message: error.to_string(),
                    class: error.class().map(|kind| format!("{kind:?}")),
                    delivery: error.delivery().map(|delivery| format!("{delivery:?}")),
                });
                Observation::Unknown
            }
        };
        observed.insert(id.clone(), observation);
    }
    Ok(json!({"steps": plan.preview(&observed), "diagnostics": diagnostics}))
}

fn driver_failure(error: &ReadError) -> Failure {
    let code = match error.class() {
        Some(crate::api::Class::Denied) => "denied",
        Some(crate::api::Class::Unauthenticated) => "unauthenticated",
        _ => "driver_error",
    };
    Failure {
        code,
        message: error.to_string(),
    }
}

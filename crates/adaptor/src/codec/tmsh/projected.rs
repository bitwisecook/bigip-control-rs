// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One named tmsh object with the managed wire projection.

use std::collections::BTreeMap;

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_conf_tree::{objects::read_objects, value::ObjectPath};
use bigip_driver_tmsh::query::{Component, Query};
use bigip_object::{ObjectId, ObjectRef};
use bigip_transport::TmshReadCarrier;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    Batch, Native, Reach, Read, assemble,
    projection::{self, Fields, Options, Projected, Revision},
    schema,
};

/// Reads one named object over a tmsh carrier and projects its requested fields.
///
/// `requested` is a JSON object whose keys name the fields. The result is
/// [`Projected::Unknown`] for a kind or a field that the projection does not
/// have, and for a name that is not a full path. The read is one `list`
/// command, so each call can be one login of the carrier.
///
/// # Errors
/// A query failure or output that cannot identify the requested object.
pub fn managed_read(
    call: &Call,
    carrier: &impl TmshReadCarrier,
    id: &ObjectId,
    requested: &Value,
) -> Result<Projected, Problem> {
    let Some(kind) = projection::exact(id.kind()) else {
        return Ok(Projected::Unknown);
    };
    if ObjectPath::parse_qualified(id.name()).is_err() {
        return Ok(Projected::Unknown);
    }
    let Some(fields) = Fields::new(id.kind(), requested).map_err(|error| {
        Problem::new(
            Class::Invalid,
            "bigip.transport.request",
            format!("invalid projection: {error}"),
        )
    })?
    else {
        return Ok(Projected::Unknown);
    };
    if !projection::reads(id.kind(), fields.native()) {
        return Ok(Projected::Unknown);
    }
    let component: Component =
        kind.parse()
            .map_err(|error: bigip_driver_tmsh::query::ComponentError| {
                Problem::new(Class::Invalid, "bigip.transport.request", error.to_string())
            })?;
    let output = Query::list(component)
        .named(id.name())
        .without_defaults()
        .run(call, carrier)?;
    Ok(fields.project(managed_output(id, &output.text, fields.native())?))
}

/// Decodes a named object of tmsh output with the adaptor's text reader.
/// # Errors
/// The output must hold exactly the requested object.
pub fn managed_output(id: &ObjectId, output: &str, fields: &Value) -> Result<Projected, Problem> {
    let unexpected = || {
        Problem::new(
            Class::Integrity,
            "bigip.read.failed",
            "invalid tmsh output: it is not the requested object",
        )
        .delivered(Delivery::Answered)
    };
    let kind = projection::exact(id.kind()).ok_or_else(unexpected)?;
    let key = ObjectRef::new(kind, id.name());
    // Named reads start in /Common and tmsh can give the names there without it.
    let read = read_objects(output, "/Common", schema());
    let [input] = read.inputs.as_slice() else {
        return Err(unexpected());
    };
    if !read.complete || input.kind != key.kind || input.name.as_deref() != Some(id.name()) {
        return Err(unexpected());
    }
    let batch = Batch {
        inputs: vec![Native {
            input: input.clone(),
            revision: None,
        }],
        absent: vec![],
        epochs: BTreeMap::new(),
        source: "tmsh".into(),
        complete: true,
        supplied: false,
        reach: Reach::Kinds,
        activations: BTreeMap::new(),
        joined: crate::Joined::default(),
    };
    let view = assemble(&id.authority, batch, &Read::key(key))?;
    let options = Options {
        revision: Revision::Fixed(format!("tmsh:{}", hex::encode(Sha256::digest(output)))),
        implicit_empty_rules: true,
    };
    Ok(projection::observe_in(&view, id, fields, &options))
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Browser entry point for versioned BIG-IP offline operations.

use bigip_control::{
    archive::{ArchiveDriver, Format},
    lifecycle::ObjectId,
    managed::ReadDriver,
};
use bigip_control_protocol::MAX_REQUEST_BYTES;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

/// Execute one versioned JSON request locally.
///
/// # Errors
/// Returns a JavaScript error when the response cannot be encoded.
#[wasm_bindgen]
pub fn invoke(request: &str) -> Result<String, JsError> {
    bigip_control_protocol::invoke(request).map_err(|error| JsError::new(&error.to_string()))
}

/// An indexed SCF, UCS or `QKView` snapshot loaded from caller-supplied bytes.
#[wasm_bindgen]
pub struct ArchiveReader {
    archive: ArchiveDriver,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchiveObservation {
    id: ObjectId,
    fields: Vec<String>,
}

#[wasm_bindgen]
impl ArchiveReader {
    /// Parse snapshot bytes with the same size limits and parser as native drivers.
    ///
    /// # Errors
    /// An invalid format, malformed snapshot or encrypted UCS returns an error.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8], format: &str) -> Result<ArchiveReader, JsError> {
        let format = match format {
            "scf" => Format::Scf,
            "ucs" => Format::Ucs,
            "qkview" => Format::Qkview,
            _ => return Err(JsError::new("expected scf, ucs or qkview")),
        };
        let archive = ArchiveDriver::from_bytes(bytes, format)
            .map_err(|error| JsError::new(&error.to_string()))?;
        Ok(Self { archive })
    }

    /// Read requested fields of a qualified object from the indexed snapshot.
    ///
    /// # Errors
    /// An invalid observation request or response serialization failure returns an error.
    pub fn observe(&self, request: &str) -> Result<String, JsError> {
        if request.len() > MAX_REQUEST_BYTES {
            return Err(JsError::new(
                "archive observation exceeds its request size limit",
            ));
        }
        let ArchiveObservation { id, fields } =
            serde_json::from_str(request).map_err(|error| JsError::new(&error.to_string()))?;
        let fields = Value::Object(fields.into_iter().map(|name| (name, Value::Null)).collect());
        let observation = ReadDriver::observe(&self.archive, &id.authority, &id, &fields)
            .map_err(|error| JsError::new(&error.to_string()))?;
        serde_json::to_string(&json!({"writer": null, "observation": observation}))
            .map_err(|error| JsError::new(&error.to_string()))
    }
}

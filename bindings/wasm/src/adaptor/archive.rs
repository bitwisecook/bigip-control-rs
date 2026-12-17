// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The reader of a saved configuration in memory.

use bigip_control::{archive::ArchiveDriver, lifecycle::ObjectId, managed::ReadDriver};
use bigip_control_protocol::MAX_REQUEST_BYTES;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::js_error;

/// An SCF, UCS or `QKView` archive that the caller loaded into memory.
#[wasm_bindgen]
#[derive(Debug)]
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
    /// Parses an archive, with the size limits and the parser of the native
    /// drivers.
    ///
    /// # Errors
    /// Returns an error if the format is unknown, the archive is malformed, or
    /// a UCS is encrypted.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8], format: &str) -> Result<ArchiveReader, JsError> {
        let format = format.parse().map_err(js_error)?;
        let archive = ArchiveDriver::from_bytes(bytes, format).map_err(js_error)?;
        Ok(Self { archive })
    }

    /// Reads the requested fields of one object. The object must have a full
    /// path.
    ///
    /// # Errors
    /// Returns an error if the request is too large or not valid, or if the
    /// response cannot be encoded.
    pub fn observe(&self, request: &str) -> Result<String, JsError> {
        if request.len() > MAX_REQUEST_BYTES {
            return Err(JsError::new(
                "archive observation exceeds its request size limit",
            ));
        }
        let ArchiveObservation { id, fields } = serde_json::from_str(request).map_err(js_error)?;
        let fields = Value::Object(fields.into_iter().map(|name| (name, Value::Null)).collect());
        let observation =
            ReadDriver::observe(&self.archive, &id.authority, &id, &fields).map_err(js_error)?;
        serde_json::to_string(&json!({"writer": null, "observation": observation}))
            .map_err(js_error)
    }
}

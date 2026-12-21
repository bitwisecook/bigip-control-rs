// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The reader of a saved configuration in memory.

use bigip_adaptor::{codec::archive::ManagedArchive, projection::Projected};
use bigip_control::{
    Call, ObjectId,
    driver::archive::{self, Open},
    transport::file::Bytes,
};
use bigip_control_protocol::MAX_REQUEST_BYTES;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::js_error;

/// An SCF, UCS or `QKView` archive that the caller loaded into memory.
#[wasm_bindgen]
#[derive(Debug)]
pub struct ArchiveReader {
    archive: ManagedArchive,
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
        let format = archive::parse_format(format).map_err(js_error)?;
        let call = Call::new();
        let opened = archive::open(
            &call,
            &Bytes::new("memory", bytes.to_vec()),
            Open {
                format: Some(format),
                passphrase: None,
            },
        )
        .map_err(|error| {
            if error.code == "bigip.archive.passphrase" {
                JsError::new("the browser archive reader needs a decrypted UCS")
            } else {
                js_error(error)
            }
        })?;
        let archive = ManagedArchive::from_set(&call, opened.set).map_err(js_error)?;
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
        let observation = match self.archive.observe(&id, &fields).map_err(js_error)? {
            Projected::Unknown => json!({"state": "unknown"}),
            Projected::Absent => json!({"state": "absent"}),
            Projected::Present { revision, value } => json!({
                "state": "present", "revision": revision, "value": value,
                "owner": null, "restorable": false,
            }),
        };
        serde_json::to_string(&json!({"writer": null, "observation": observation}))
            .map_err(js_error)
    }
}

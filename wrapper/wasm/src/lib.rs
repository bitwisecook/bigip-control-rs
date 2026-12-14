// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Browser entry point for versioned BIG-IP offline operations.

use wasm_bindgen::prelude::*;

/// Execute one versioned JSON request locally.
///
/// # Errors
/// Returns a JavaScript error when the response cannot be encoded.
#[wasm_bindgen]
pub fn invoke(request: &str) -> Result<String, JsError> {
    tcl_bigip_rest::bindings::invoke(request).map_err(|error| JsError::new(&error.to_string()))
}

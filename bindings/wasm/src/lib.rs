// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Offline BIG-IP operations for a browser.

mod association;
mod front;
mod rrd_archive;

use bigip_control::Report;
use wasm_bindgen::prelude::*;

pub use association::{NativeAssociationIndex, verify_workload_associations};

pub use front::{
    NativeAdaptor, NativeDevice, NativeDriver, NativeDrivers, NativeFixture, NativeKey,
    NativeOutcome, NativeRun, NativeTransaction, NativeView, SavedTmstat, use_browser_clock,
};

pub use rrd_archive::verify_rrd_archive;

fn js_error(error: impl std::error::Error) -> JsError {
    JsError::new(&Report::new(&error).to_string())
}

/// Runs one versioned JSON request in the browser.
///
/// # Errors
/// Returns a JavaScript error if the response cannot be encoded.
#[wasm_bindgen]
pub fn invoke(request: &str) -> Result<String, JsError> {
    bigip_control_protocol::invoke(request).map_err(js_error)
}

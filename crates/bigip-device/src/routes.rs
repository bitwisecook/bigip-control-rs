// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Versioned iControl REST route discovery and native read requests.

#[cfg(not(target_family = "wasm"))]
mod catalogue;
mod path;

#[cfg(not(target_family = "wasm"))]
pub use catalogue::{
    CaptureProfile, Endpoint, InspectMethod, ReadSemantics, RouteCapture, RouteCatalog,
    TemplateEvidence, VendorReference,
};
pub use path::{EndpointPath, PathError, bind_catalogued, bind_uncatalogued};

#[cfg(not(target_family = "wasm"))]
pub(crate) use path::encode_component;

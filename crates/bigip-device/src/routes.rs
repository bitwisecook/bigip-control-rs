// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The iControl REST routes of BIG-IP version 21, and requests that read them.

#[cfg(not(target_family = "wasm"))]
mod catalogue;
mod path;

#[cfg(not(target_family = "wasm"))]
pub use catalogue::{
    CaptureProfile, Endpoint, InspectMethod, MethodError, ReadSemantics, RouteCapture,
    RouteCatalogue, TemplateEvidence, VendorReference,
};
pub use path::{EndpointPath, PathError, bind_catalogued, bind_uncatalogued};

#[cfg(not(target_family = "wasm"))]
pub(crate) use path::encode_component;

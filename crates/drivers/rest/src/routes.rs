// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The iControl REST routes of BIG-IP version 21, and requests that read them.

#[cfg(not(target_family = "wasm"))]
mod catalogue;
mod path;

#[cfg(not(target_family = "wasm"))]
pub use catalogue::{
    CaptureProfile, Endpoint, ReadSemantics, RouteCapture, RouteCatalogue, TemplateEvidence,
    VendorReference,
};
pub use path::{EndpointPath, PathError, bind_catalogued, bind_uncatalogued, encode_object_name};

use std::str::FromStr;

use serde::Deserialize;

/// The methods that can inspect a route.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum InspectMethod {
    /// Reads the body and metadata.
    Get,
    /// Reads the response metadata.
    Head,
    /// Reads the advertised capabilities.
    Options,
}

impl InspectMethod {
    /// The native HTTP verb.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Options => "OPTIONS",
        }
    }
}

/// A method that can change the appliance, or that does not exist.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("an inspection method is GET, HEAD or OPTIONS")]
pub struct MethodError;

impl FromStr for InspectMethod {
    type Err = MethodError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "GET" => Ok(Self::Get),
            "HEAD" => Ok(Self::Head),
            "OPTIONS" => Ok(Self::Options),
            _ => Err(MethodError),
        }
    }
}

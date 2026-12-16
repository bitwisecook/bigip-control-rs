// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The catalogue of routes, and requests that inspect them.

use std::{collections::BTreeMap, sync::LazyLock};

use serde::Deserialize;

use crate::{
    api::{self, Api, DeviceIdentity},
    http::{HeaderMap, Method, Response},
    transport::Transport,
};

use super::path::{EndpointPath, PathError, bind_path};

static V21: LazyLock<RouteCatalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../catalogue/v21-routes.json"))
        .expect("generated BIG-IP v21 route catalog")
});

/// BIG-IP REST paths and resource templates.
#[derive(Debug, Deserialize)]
pub struct RouteCatalog {
    pub profiles: BTreeMap<String, CaptureProfile>,
    routes: Vec<Endpoint>,
}

impl RouteCatalog {
    #[must_use]
    pub fn v21() -> &'static Self {
        &V21
    }

    /// Return capture contexts for the exact release and build.
    pub fn profiles_for<'a>(
        &'a self,
        identity: &'a DeviceIdentity,
    ) -> impl Iterator<Item = (&'a str, &'a CaptureProfile)> {
        self.profiles.iter().filter_map(|(name, profile)| {
            (profile.release == identity.version && profile.build == identity.build)
                .then_some((name.as_str(), profile))
        })
    }

    /// Sorted by the canonical path or template.
    #[must_use]
    pub fn endpoints(&self) -> &[Endpoint] {
        &self.routes
    }

    #[must_use]
    pub fn endpoint(&self, template: &str) -> Option<&Endpoint> {
        let index = self
            .routes
            .binary_search_by_key(&template, |endpoint| endpoint.path.as_str())
            .ok()?;
        self.routes.get(index)
    }
}

/// Recorded context for a suite of authenticated worker requests.
#[derive(Debug, Deserialize)]
pub struct CaptureProfile {
    pub release: String,
    pub build: String,
    pub role: String,
    pub partition: String,
    #[doc(hidden)]
    pub source: String,
}

#[derive(Debug, Deserialize)]
pub struct Endpoint {
    path: String,
    #[serde(default)]
    pub captures: BTreeMap<String, RouteCapture>,
    #[serde(default)]
    #[doc(hidden)]
    pub templates: Vec<TemplateEvidence>,
    #[serde(default)]
    pub vendor: Vec<VendorReference>,
    #[serde(default)]
    #[doc(hidden)]
    pub lab: Vec<String>,
    #[serde(default)]
    pub read_semantics: Vec<ReadSemantics>,
}

#[derive(Debug, Deserialize)]
pub struct RouteCapture {
    pub classification: String,
    pub options_status: Option<u16>,
    pub api_status: Option<String>,
    pub media_type: Option<String>,
    pub allow: Vec<String>,
    pub exercised: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[doc(hidden)]
pub struct TemplateEvidence {
    #[serde(default)]
    pub source: String,
    pub kind: String,
    pub documented: Vec<String>,
    pub advertised: Vec<String>,
    pub exercised: Vec<String>,
    #[serde(default)]
    pub evidence: String,
}

/// Interpretation of an omitted field for an exact release and build.
#[derive(Debug, Deserialize)]
pub struct ReadSemantics {
    pub field: String,
    pub missing: String,
    pub release: String,
    pub build: String,
    #[doc(hidden)]
    pub evidence: String,
}

#[derive(Debug, Deserialize)]
pub struct VendorReference {
    pub kind: String,
    pub methods: Vec<String>,
    pub source: String,
}

impl Endpoint {
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    #[must_use]
    #[doc(hidden)]
    pub fn has_v21_evidence(&self) -> bool {
        !self.captures.is_empty() || !self.templates.is_empty() || !self.lab.is_empty()
    }

    /// Bind one unescaped value per template component, in path order.
    /// Full paths such as `/Common/folder/object` use the BIG-IP object encoding.
    ///
    /// # Errors
    /// Returns an error for an incorrect number of values or an invalid segment.
    pub fn bind(&self, parameters: &[&str]) -> Result<EndpointPath, PathError> {
        bind_path(&self.path, parameters)
    }
}

/// Native requests for inspecting a catalogued route.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum InspectMethod {
    Get,
    Head,
    Options,
}

impl<T: Transport> Api<T> {
    /// Preserve the appliance's status, headers and body for a catalogued route.
    ///
    /// # Errors
    /// Returns request or transport errors. HTTP responses retain their raw status.
    pub fn inspect_endpoint(
        &self,
        endpoint: &EndpointPath,
        method: InspectMethod,
    ) -> Result<Response<Vec<u8>>, api::Error> {
        let method = match method {
            InspectMethod::Get => Method::GET,
            InspectMethod::Head => Method::HEAD,
            InspectMethod::Options => Method::OPTIONS,
        };
        self.request(method, endpoint.as_str(), None, "*/*", HeaderMap::new())
    }
}

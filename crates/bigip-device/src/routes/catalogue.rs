// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The catalogue of REST routes, and requests that inspect them.

use std::{collections::BTreeMap, str::FromStr, sync::LazyLock};

use serde::Deserialize;

use crate::{
    api::{self, Api, DeviceIdentity},
    http::{HeaderMap, Method, Response},
    transport::Transport,
};

use super::path::{EndpointPath, PathError, bind_path};

static V21: LazyLock<RouteCatalogue> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../catalogue/v21-routes.json"))
        .expect("the generated catalogue of v21 routes is valid")
});

/// The paths and resource templates of iControl REST.
#[derive(Debug, Deserialize)]
pub struct RouteCatalogue {
    pub profiles: BTreeMap<String, CaptureProfile>,
    routes: Vec<Endpoint>,
}

impl RouteCatalogue {
    #[must_use]
    pub fn v21() -> &'static Self {
        &V21
    }

    /// Returns the capture profiles for one exact release and build.
    pub fn profiles_for<'a>(
        &'a self,
        identity: &'a DeviceIdentity,
    ) -> impl Iterator<Item = (&'a str, &'a CaptureProfile)> {
        self.profiles.iter().filter_map(|(name, profile)| {
            (profile.release == identity.version && profile.build == identity.build)
                .then_some((name.as_str(), profile))
        })
    }

    /// Returns the endpoints, sorted by path or template.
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

/// The release, role and partition of a set of recorded requests.
#[derive(Debug, Deserialize)]
pub struct CaptureProfile {
    pub release: String,
    pub build: String,
    pub role: String,
    pub partition: String,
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
    pub kind: String,
    pub documented: Vec<String>,
    pub advertised: Vec<String>,
    pub exercised: Vec<String>,
}

/// The meaning of a field that a response leaves out, for one release and
/// build.
#[derive(Debug, Deserialize)]
pub struct ReadSemantics {
    pub field: String,
    pub missing: String,
    pub release: String,
    pub build: String,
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
        !self.captures.is_empty() || !self.templates.is_empty()
    }

    /// Returns the path with one value for each template component, in path
    /// order.
    ///
    /// Do not encode the values. A full path, for example
    /// `/Common/folder/object`, gets the BIG-IP object encoding.
    ///
    /// # Errors
    /// Returns an error if the number of values is wrong or a segment is not
    /// valid.
    pub fn bind(&self, parameters: &[&str]) -> Result<EndpointPath, PathError> {
        bind_path(&self.path, parameters)
    }
}

/// The methods that can inspect a route.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
pub enum InspectMethod {
    Get,
    Head,
    Options,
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

impl<T: Transport> Api<T> {
    /// Returns the status, headers and body that the appliance gives for a
    /// route.
    ///
    /// # Errors
    /// Returns a request or transport error. A response with an HTTP error
    /// status is not an error here.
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Classic iApp names and material that may be shown in a workload preview.

use std::fmt;

use bigip_call::{Class, Problem};
use serde::{Deserialize, Serialize};

/// A partition and name of an existing or proposed iApp.
/// The service lives in the corresponding `.app` folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    partition: String,
    name: String,
}

impl Name {
    /// Parses the application name as `/partition/name`.
    ///
    /// # Errors
    /// An invalid or ambiguous name.
    pub fn parse(path: &str) -> Result<Self, Problem> {
        let split = path.strip_prefix('/').and_then(|path| path.split_once('/'));
        if let Some((partition, name)) = split
            && segment(partition)
            && segment(name)
        {
            return Ok(Self {
                partition: partition.into(),
                name: name.into(),
            });
        }
        Err(Problem::new(
            Class::Invalid,
            "bigip.key.invalid",
            "an iApp name must be /partition/name",
        ))
    }

    /// The natural key returned by the service resource.
    #[must_use]
    pub fn service(&self) -> String {
        format!("{}/{}", self.folder(), self.name)
    }

    /// The native folder the service owns.
    #[must_use]
    pub fn folder(&self) -> String {
        format!("/{}/{}.app", self.partition, self.name)
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "/{}/{}", self.partition, self.name)
    }
}

fn segment(text: &str) -> bool {
    !matches!(text, "" | "." | "..")
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Identifies the exact installed template reviewed for a deployment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedTemplate {
    /// The absolute template path.
    pub path: String,
    /// Its reviewed device generation.
    pub generation: u64,
}

/// The installed template's non-secret metadata. Templates have their own
/// names and generations, separate from the BIG-IP release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    /// Its full path.
    pub path: String,
    /// The device generation when reported.
    pub generation: Option<u64>,
    /// Whether the template reports unmet prerequisites.
    pub prerequisites_failed: Option<bool>,
}

/// Readback of the iApp service and its known footprint. Template inputs may
/// carry secrets and must stay out of this record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Service {
    /// The native service path.
    pub path: String,
    /// The owned folder.
    pub folder: String,
    /// The template used by this service.
    pub template: String,
    /// The service generation when reported.
    pub generation: Option<u64>,
    /// Whether the service prevents direct writes to its objects.
    pub strict_updates: Option<bool>,
    /// Whether the template used to deploy the service changed.
    pub template_modified: Option<bool>,
    /// Whether the service reports unmet prerequisites.
    pub prerequisites_failed: Option<bool>,
}

impl Service {
    /// The service and folder describe the owned scope. Templates can affect
    /// other objects, so this is partial readback.
    #[must_use]
    pub const fn coverage_complete(&self) -> bool {
        false
    }
}

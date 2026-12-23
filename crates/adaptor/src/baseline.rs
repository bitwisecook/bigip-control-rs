// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Readback of the device baseline.

pub mod file_objects;
pub mod first_contact;
pub mod ha;
pub mod license;
pub mod onboarding;
pub mod services;
pub use license::LicenseStatus;

use bigip_call::{Class, Problem};

/// A local engine task identifier, safe to use as a path segment on its device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskId(Box<str>);

impl TaskId {
    /// Parses a local engine task UUID.
    ///
    /// # Errors
    /// `invalid` if the identifier does not have the UUID form accepted by the engine task routes.
    pub fn parse(id: &str) -> Result<Self, Problem> {
        if bigip_call::is_uuid(id) {
            return Ok(Self(id.to_ascii_lowercase().into_boxed_str()));
        }
        Err(Problem::new(
            Class::Invalid,
            "bigip.key.invalid",
            "expected an engine task UUID",
        ))
    }

    /// The UUID in its canonical lowercase form.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The device's local readiness for configuration, licensing and provisioning.
/// A missing or unrecognised field has no reported value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Readiness {
    /// The reported phase of the MCP daemon.
    pub mcp_phase: Option<String>,
    /// Whether BIG-IP can process configuration changes.
    pub config: Option<bool>,
    /// Whether BIG-IP can process licensing commands. It stays true on a
    /// device without a licence.
    pub license: Option<bool>,
    /// Whether BIG-IP can process provisioning commands.
    pub provision: Option<bool>,
}

impl Readiness {
    /// Whether the local configuration gate has passed. Workload operations
    /// may also require a REST endpoint or a module-specific service.
    #[must_use]
    pub fn configuration_ready(&self) -> bool {
        self.mcp_phase.as_deref() == Some("running") && self.config == Some(true)
    }
}

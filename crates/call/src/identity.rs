// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::fmt;

use serde::Serialize;

/// The appliance that answered, and its software.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DeviceIdentity {
    /// The appliance's name in its device group.
    pub member: String,
    /// The BIG-IP version, for example `21.0.0`.
    pub version: String,
    /// The build of that version.
    pub build: String,
}

impl DeviceIdentity {
    /// Returns the revision of an object on this appliance. `of` is a value
    /// that the appliance changes when the object changes.
    ///
    /// Two revisions are equal only for the same appliance and software.
    #[must_use]
    pub fn revision(&self, of: impl fmt::Display) -> String {
        format!("{}:{}:{}:{of}", self.member, self.version, self.build)
    }
}

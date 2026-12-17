// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::{Endpoint, Labels};

/// Traffic at one point of its way.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Flow {
    pub space: String,
    #[serde(default)]
    pub source: Option<IpAddr>,
    pub destination: Endpoint,
    /// The device that has the traffic now.
    #[serde(default)]
    pub at: Option<String>,
    /// The name in the TLS greeting or in the `Host` header.
    #[serde(default)]
    pub host: Option<String>,
    /// Only devices with these labels get the traffic, such as the site where
    /// the client arrives. A device without the label also gets it.
    #[serde(default)]
    pub within: Labels,
}

impl Flow {
    pub fn new(space: impl Into<String>, destination: impl Into<Endpoint>) -> Self {
        Self {
            space: space.into(),
            source: None,
            destination: destination.into(),
            at: None,
            host: None,
            within: Labels::new(),
        }
    }

    #[must_use]
    pub fn source(mut self, source: IpAddr) -> Self {
        self.source = Some(source);
        self
    }

    #[must_use]
    pub fn at(mut self, device: impl Into<String>) -> Self {
        self.at = Some(device.into());
        self
    }

    #[must_use]
    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    #[must_use]
    pub fn within(mut self, label: impl Into<String>, value: impl Into<String>) -> Self {
        self.within.insert(label.into(), value.into());
        self
    }
}

/// What an item does with traffic.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// A translation changes the destination.
    Translates,
    /// A listener on a device gets the traffic.
    Listens,
    /// A route gives the next hop.
    Routes,
    /// The traffic is in its network.
    Reaches,
    /// The traffic goes no further. The item is the reason.
    Stops,
}

/// One point on the way of traffic.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Hop {
    pub space: String,
    pub source: Option<IpAddr>,
    pub destination: Endpoint,
    pub does: Step,
    pub item: String,
    /// The index of the hop before this one. A trace can have branches.
    pub after: Option<usize>,
}

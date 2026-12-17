// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{fmt, ops::Deref};

use serde::{Deserialize, Serialize};

use crate::Endpoint;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Create,
    Modify,
    Delete,
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Create => "create",
            Self::Modify => "modify",
            Self::Delete => "delete",
        })
    }
}

/// A change that a plan wants to make to one object.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub action: Action,
    /// The group or device that gets the change.
    pub unit: String,
    /// The type of the object, such as `ltm pool`.
    pub kind: String,
    pub path: String,
    /// The paths of the objects that the object refers to.
    #[serde(default)]
    pub uses: Vec<String>,
    /// The address that a virtual server gets.
    #[serde(default)]
    pub address: Option<Endpoint>,
    /// The servers of a pool.
    #[serde(default)]
    pub members: Vec<Member>,
    /// The application. The core gives this and the next fields to a rule, and
    /// ignores them in the change that it gets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

impl Change {
    pub fn new(
        action: Action,
        unit: impl Into<String>,
        kind: impl Into<String>,
        path: impl Into<String>,
    ) -> Self {
        Self {
            action,
            unit: unit.into(),
            kind: kind.into(),
            path: path.into(),
            uses: Vec::new(),
            address: None,
            members: Vec::new(),
            application: None,
            role: None,
            space: None,
            folder: None,
        }
    }

    #[must_use]
    pub fn uses<P: Into<String>>(mut self, paths: impl IntoIterator<Item = P>) -> Self {
        self.uses = paths.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn address(mut self, address: Endpoint) -> Self {
        self.address = Some(address);
        self
    }

    #[must_use]
    pub fn members(mut self, members: impl IntoIterator<Item = Endpoint>) -> Self {
        self.members = members.into_iter().map(Into::into).collect();
        self
    }
}

/// A server of a pool, and where it is.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(from = "Server")]
pub struct Member {
    pub endpoint: Endpoint,
    pub space: Option<String>,
    /// The smallest network of the estate that has the address.
    pub network: Option<String>,
}

/// A caller gives only the endpoint. The core adds the space and the network
/// before a rule gets the member.
#[derive(Deserialize)]
#[serde(untagged)]
enum Server {
    Endpoint(Endpoint),
    Located {
        endpoint: Endpoint,
        space: Option<String>,
        network: Option<String>,
    },
}

impl From<Server> for Member {
    fn from(server: Server) -> Self {
        match server {
            Server::Endpoint(endpoint) => endpoint.into(),
            Server::Located {
                endpoint,
                space,
                network,
            } => Self {
                endpoint,
                space,
                network,
            },
        }
    }
}

impl From<Endpoint> for Member {
    fn from(endpoint: Endpoint) -> Self {
        Self {
            endpoint,
            space: None,
            network: None,
        }
    }
}

impl Deref for Member {
    type Target = Endpoint;

    fn deref(&self) -> &Endpoint {
        &self.endpoint
    }
}

/// A fault that a rule found.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Violation {
    /// The rule of the user, or the role that has the rule.
    pub rule: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The path of the object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
}

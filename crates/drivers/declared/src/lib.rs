// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The driver of the BIG-IP 21.1 Declarative API.
//!
//! One [`Declaration`] holds all the resources of one application. The device
//! creates, replaces or deletes the application as a unit. F5 calls this API an
//! early access feature, so its behaviour can change in a later version.
//!
//! [`DeclaredDriver`] mirrors the requests of the API over the session of the
//! iControl REST driver, and returns native replies. It holds no semantic
//! logic: the codec in the adaptor plans, compares and verifies.

/// The native steps of this layer, with their retry classes from the
/// error part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A deploy of a declaration.
    pub const DEPLOY: Step = Step::new("declared:deploy", RetryClass::Once);
    /// The delete of an application.
    pub const DELETE: Step = Step::new("declared:delete", RetryClass::Once);

    /// Every step.
    pub const ALL: &[Step] = &[DEPLOY, DELETE];
}

mod requests;

pub use requests::{APPLICATIONS, DeclaredDriver, application_path};

use std::{collections::BTreeSet, fmt, str::FromStr};

use bigip_call::secret::{self, TokenError};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

/// The fields of a read that a write cannot contain. A field that ends with
/// `Reference` is also one of them.
const READ_ONLY: &[&str] = &[
    "appService",
    "fullPath",
    "generation",
    "kind",
    "selfLink",
    "subPath",
];
const ENVELOPE: &[&str] = &["name", "partition", "resources"];

/// A declaration that the device would refuse, or would not do completely.
///
/// The JSON form has the variant as its `reason`, and the fields of the variant.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, thiserror::Error)]
#[serde(tag = "reason", rename_all = "snake_case")]
#[non_exhaustive]
pub enum DeclarationError {
    #[error("{path:?} is not an application path such as /Common/shop")]
    Path { path: String },
    #[error("{kind:?} is not a resource kind such as tm:ltm:pool")]
    Kind { kind: String },
    #[error("{kind} is the kind of a REST response; use {declared}")]
    ResponseKind { kind: String, declared: String },
    #[error("the properties of {kind} are not an object")]
    Properties { kind: String },
    #[error("{kind} needs a name in its properties, or a path below the application, not {name}")]
    Name { kind: String, name: String },
    #[error("{kind} {name} has the partition {partition}, but the application gives the partition")]
    Partition {
        kind: String,
        name: String,
        partition: String,
    },
    #[error("{kind} {name} has the read-only property {property}")]
    ReadOnly {
        kind: String,
        name: String,
        property: String,
    },
    /// A plan shows its declarations, so they cannot contain the value of a
    /// secret. The error does not have the value.
    #[error("{kind} {name}: {fault}")]
    Secret {
        kind: String,
        name: String,
        #[serde(serialize_with = "as_text")]
        fault: TokenError,
    },
    #[error("{resource} is in the declaration twice")]
    Duplicate {
        #[serde(flatten)]
        resource: Member,
    },
    #[error("{field} is not a setting")]
    Setting { field: String },
}

/// The kind and the name of a resource in one application.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Member {
    pub kind: String,
    pub name: String,
}

impl fmt::Display for Member {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}", self.kind, self.name)
    }
}

/// Whether a name and a partition in a reply are those of an application. A
/// list and a read have the full path of an application. A write has only its
/// name.
#[must_use]
pub fn is_named(application: &ApplicationPath, name: &str, partition: &str) -> bool {
    partition == application.partition()
        && (name == application.name() || name == application.to_string())
}

fn as_text<S: Serializer>(value: &impl fmt::Display, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

/// The partition and the name of an application, for example `/Common/shop`.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct ApplicationPath {
    partition: String,
    name: String,
}

impl ApplicationPath {
    /// Makes a path from its two parts.
    ///
    /// # Errors
    /// Returns an error if a part is empty or has a character that a path
    /// cannot contain.
    pub fn new(partition: &str, name: &str) -> Result<Self, DeclarationError> {
        if is_segment(partition) && is_segment(name) {
            return Ok(Self {
                partition: partition.into(),
                name: name.into(),
            });
        }
        Err(DeclarationError::Path {
            path: format!("/{partition}/{name}"),
        })
    }

    #[must_use]
    pub fn partition(&self) -> &str {
        &self.partition
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl FromStr for ApplicationPath {
    type Err = DeclarationError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.strip_prefix('/')
            .and_then(|path| path.split_once('/'))
            .and_then(|(partition, name)| Self::new(partition, name).ok())
            .ok_or_else(|| DeclarationError::Path { path: text.into() })
    }
}

impl TryFrom<String> for ApplicationPath {
    type Error = DeclarationError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<ApplicationPath> for String {
    fn from(path: ApplicationPath) -> Self {
        path.to_string()
    }
}

impl fmt::Display for ApplicationPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "/{}/{}", self.partition, self.name)
    }
}

fn is_segment(text: &str) -> bool {
    !matches!(text, "" | "." | "..")
        && !text.chars().any(|letter| {
            matches!(letter, '/' | '~') || letter.is_whitespace() || letter.is_control()
        })
}

/// One BIG-IP object in a declaration.
///
/// The kind is the path of its iControl REST collection, for example
/// `tm:ltm:profile:http`. The properties are the body of a REST request for
/// that object.
///
/// A field for a secret, such as `password`, contains a
/// [`SecretToken`](bigip_model::secret::SecretToken) and not a value.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Resource {
    kind: String,
    properties: Map<String, Value>,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

impl Resource {
    /// Makes a resource from a kind and a JSON object that has a `name`.
    ///
    /// # Errors
    /// Returns an error for a kind or a name that is not valid, for a property
    /// that only a read can have, and for the value of a secret.
    pub fn new(kind: &str, properties: Value) -> Result<Self, DeclarationError> {
        check_kind(kind)?;
        let secrets = secret::tokens(&properties);
        let Value::Object(properties) = properties else {
            return Err(DeclarationError::Properties { kind: kind.into() });
        };
        let name = properties.get("name").unwrap_or(&Value::Null);
        let Some(name) = name.as_str().filter(|name| is_object_name(name)) else {
            return Err(DeclarationError::Name {
                kind: kind.into(),
                name: name.to_string(),
            });
        };
        if let Some(property) = properties
            .keys()
            .find(|key| READ_ONLY.contains(&key.as_str()) || key.ends_with("Reference"))
        {
            return Err(DeclarationError::ReadOnly {
                kind: kind.into(),
                name: name.into(),
                property: property.clone(),
            });
        }
        if let Err(fault) = secrets {
            return Err(DeclarationError::Secret {
                kind: kind.into(),
                name: name.into(),
                fault,
            });
        }
        Ok(Self {
            kind: kind.into(),
            properties,
            settings: Map::new(),
        })
    }

    /// Adds the optional fields of this resource, beside its kind and its
    /// properties.
    ///
    /// `fromData` gives the content of an iRule or a file, and
    /// `serviceDiscovery` gives the sources of the members of a pool. The
    /// device does not report these fields, so a comparison never confirms them.
    ///
    /// # Errors
    /// Returns an error for another field, because it can be a property in the
    /// wrong place, and for the value of a secret.
    pub fn with_settings(self, settings: Map<String, Value>) -> Result<Self, DeclarationError> {
        if let Some(field) = settings
            .keys()
            .find(|field| !matches!(field.as_str(), "fromData" | "serviceDiscovery"))
        {
            return Err(DeclarationError::Setting {
                field: field.clone(),
            });
        }
        let settings = Value::Object(settings);
        if let Err(fault) = secret::tokens(&settings) {
            return Err(DeclarationError::Secret {
                name: self.name().into(),
                kind: self.kind,
                fault,
            });
        }
        let Value::Object(settings) = settings else {
            unreachable!("the value is an object")
        };
        Ok(Self { settings, ..self })
    }

    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    #[must_use]
    pub fn name(&self) -> &str {
        self.properties["name"].as_str().unwrap_or_default()
    }

    #[must_use]
    pub fn properties(&self) -> &Map<String, Value> {
        &self.properties
    }

    /// Returns the fields that [`Resource::with_settings`] adds.
    #[must_use]
    pub fn settings(&self) -> &Map<String, Value> {
        &self.settings
    }

    #[must_use]
    pub fn member(&self) -> Member {
        Member {
            kind: self.kind.clone(),
            name: self.name().into(),
        }
    }
}

fn check_kind(kind: &str) -> Result<(), DeclarationError> {
    let segments: Vec<_> = kind.split(':').collect();
    let valid = segments.len() >= 3
        && segments[0] == "tm"
        && segments.iter().all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        });
    if !valid {
        return Err(DeclarationError::Kind { kind: kind.into() });
    }
    // REST adds a segment such as `poolstate` or `poolcollectionstate` to the
    // kind in a response.
    if let [.., owner, last] = segments.as_slice()
        && last
            .strip_prefix(owner)
            .is_some_and(|suffix| matches!(suffix, "state" | "collectionstate"))
    {
        return Err(DeclarationError::ResponseKind {
            kind: kind.into(),
            declared: segments[..segments.len() - 1].join(":"),
        });
    }
    Ok(())
}

/// An object can be in a folder of the application, such as `Drafts/checkout`.
fn is_object_name(name: &str) -> bool {
    name.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && !part
                .chars()
                .any(|letter| letter == '~' || letter.is_control())
    })
}

/// All the resources that one application must have.
///
/// A declaration without resources empties an application that exists. The device
/// does not create an application without resources.
///
/// The JSON form is the request of the Declarative API, so a declaration can
/// come from a file that you also send with another tool. The declaration must
/// name its partition.
///
/// ```
/// use bigip_driver_declared::Declaration;
///
/// let shop: Declaration = serde_json::from_str(r#"{
///     "name": "shop", "partition": "Common",
///     "resources": [{"kind": "tm:ltm:pool", "properties": {"name": "web"}}]
/// }"#)?;
/// assert_eq!(shop.application().to_string(), "/Common/shop");
/// # Ok::<_, serde_json::Error>(())
/// ```
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "Wire", into = "Wire")]
pub struct Declaration {
    application: ApplicationPath,
    resources: Vec<Resource>,
    settings: Map<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct Wire {
    name: String,
    partition: String,
    resources: Vec<WireResource>,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct WireResource {
    kind: String,
    properties: Value,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

impl Declaration {
    /// Makes a declaration.
    ///
    /// # Errors
    /// Returns an error if two resources have the same kind and name, or if a
    /// resource has a different partition.
    pub fn new(
        application: ApplicationPath,
        resources: Vec<Resource>,
    ) -> Result<Self, DeclarationError> {
        let mut members = BTreeSet::new();
        for resource in &resources {
            if let Some(partition) = resource.properties.get("partition")
                && partition.as_str() != Some(application.partition())
            {
                return Err(DeclarationError::Partition {
                    kind: resource.kind.clone(),
                    name: resource.name().into(),
                    partition: partition.to_string(),
                });
            }
            // The device accepts a duplicate, and then the last one wins.
            if !members.insert((resource.kind(), resource.name())) {
                return Err(DeclarationError::Duplicate {
                    resource: resource.member(),
                });
            }
        }
        Ok(Self {
            application,
            resources,
            settings: Map::new(),
        })
    }

    /// Adds fields of the request that this library does not know. The device
    /// gets them without a change.
    ///
    /// # Errors
    /// Returns an error for `name`, `partition` or `resources`.
    pub fn with_settings(self, settings: Map<String, Value>) -> Result<Self, DeclarationError> {
        if let Some(field) = settings.keys().find(|key| ENVELOPE.contains(&key.as_str())) {
            return Err(DeclarationError::Setting {
                field: field.clone(),
            });
        }
        Ok(Self { settings, ..self })
    }

    #[must_use]
    pub fn application(&self) -> &ApplicationPath {
        &self.application
    }

    /// Returns the resources in the order of the request.
    #[must_use]
    pub fn resources(&self) -> &[Resource] {
        &self.resources
    }

    /// Returns the fields that [`Declaration::with_settings`] adds.
    #[must_use]
    pub fn settings(&self) -> &Map<String, Value> {
        &self.settings
    }

    /// The resource of a member, by its kind and name.
    #[must_use]
    pub fn resource(&self, member: &Member) -> Option<&Resource> {
        self.resources
            .iter()
            .find(|resource| resource.kind == member.kind && resource.name() == member.name)
    }
}

impl TryFrom<Wire> for Declaration {
    type Error = DeclarationError;

    fn try_from(wire: Wire) -> Result<Self, Self::Error> {
        let resources = wire
            .resources
            .into_iter()
            .map(|resource| {
                Resource::new(&resource.kind, resource.properties)?.with_settings(resource.settings)
            })
            .collect::<Result<_, _>>()?;
        Self::new(
            ApplicationPath::new(&wire.partition, &wire.name)?,
            resources,
        )?
        .with_settings(wire.settings)
    }
}

impl From<Declaration> for Wire {
    fn from(declaration: Declaration) -> Self {
        Self {
            name: declaration.application.name,
            partition: declaration.application.partition,
            resources: declaration
                .resources
                .into_iter()
                .map(|resource| WireResource {
                    kind: resource.kind,
                    properties: Value::Object(resource.properties),
                    settings: resource.settings,
                })
                .collect(),
            settings: declaration.settings,
        }
    }
}

#[cfg(test)]
mod tests;

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;

use bigip_application::declared::{ApplicationPath, Declaration, Member, is_named};
use bigip_call::{DeviceIdentity, secret};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{Plan, ResourceAction};

/// The applications of one device.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Applications {
    pub device: DeviceIdentity,
    /// The full paths, for example `/Common/shop`.
    pub applications: Vec<String>,
}

/// One application, or its absence, and the device that reported it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ApplicationRead {
    pub device: DeviceIdentity,
    pub application: Option<ObservedApplication>,
}

/// One resource that the device reports for an application.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ObservedResource {
    pub kind: String,
    /// The full path of the object, for example `/Common/shop/web`.
    pub path: String,
    /// The properties that the device has now. They include defaults and
    /// read-only fields, so they are not a declaration.
    pub properties: Map<String, Value>,
}

/// An application as the device reports it now.
///
/// This is not the declaration that made the application. It shows a later
/// change to an object, and it can include objects that the device made.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ObservedApplication {
    pub application: ApplicationPath,
    pub resources: Vec<ObservedResource>,
    /// The other fields of the response.
    pub settings: Map<String, Value>,
    /// The device could not list the objects of the application. The driver read
    /// each declared object by its own path, so other objects can exist.
    pub incomplete: bool,
}

/// Why a read did not confirm a declared property.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doubt {
    /// The read does not contain the property. The device accepts a property
    /// that it does not know, and ignores it.
    NotReported,
    /// The read has a different value. Some values are only written in a
    /// different form.
    Different,
    /// The read has all the declared entries and also other entries.
    Additional,
    /// The replacement omits the property, and the read still has the previous
    /// value. This value can also be the default.
    Kept,
}

/// A declared property that a read did not confirm.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Unconfirmed {
    #[serde(flatten)]
    pub resource: Member,
    pub property: String,
    pub doubt: Doubt,
}

/// The difference between a declaration and what the device reports.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Comparison {
    /// Declared resources that the device does not report.
    pub missing: Vec<Member>,
    /// Reported resources that are not in the declaration. The device makes some
    /// objects itself, for example a node for a pool member.
    pub unexpected: Vec<Member>,
    pub unconfirmed: Vec<Unconfirmed>,
    /// The device could not list the objects of the application. Thus
    /// `unexpected` is empty, but other objects can exist.
    pub incomplete: bool,
}

impl Comparison {
    /// Returns true if the read confirmed each declared resource and property,
    /// and the device listed no other resource.
    #[must_use]
    pub fn is_confirmed(&self) -> bool {
        !self.incomplete
            && self.missing.is_empty()
            && self.unexpected.is_empty()
            && self.unconfirmed.is_empty()
    }
}

#[derive(Deserialize)]
struct Wire {
    name: String,
    partition: String,
    resources: Vec<WireResource>,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

#[derive(Deserialize)]
struct WireResource {
    kind: String,
    properties: Map<String, Value>,
}

impl ObservedApplication {
    /// Reads the response of the device for one application. Returns `None` if
    /// the response is for a different application or has a different form. A
    /// response without resources is not an empty application.
    #[must_use]
    pub fn from_response(application: &ApplicationPath, response: &Value) -> Option<Self> {
        let wire = Wire::deserialize(response).ok()?;
        if !is_named(application, &wire.name, &wire.partition) {
            return None;
        }
        let resources = wire
            .resources
            .into_iter()
            .map(|resource| {
                Some(ObservedResource {
                    path: resource.properties.get("fullPath")?.as_str()?.into(),
                    kind: resource.kind,
                    properties: resource.properties,
                })
            })
            .collect::<Option<_>>()?;
        Some(Self {
            application: application.clone(),
            resources,
            settings: wire.settings,
            incomplete: false,
        })
    }

    /// Compares a declaration with this application.
    #[must_use]
    pub fn compare(&self, declared: &Declaration) -> Comparison {
        let mut result = Comparison {
            incomplete: self.incomplete,
            ..Comparison::default()
        };
        let mut matched = BTreeSet::new();
        for resource in declared.resources() {
            let member = resource.member();
            let Some(index) = self.position(&member) else {
                result.missing.push(member);
                continue;
            };
            matched.insert(index);
            let observed = &self.resources[index].properties;
            // The path of the object already proves its name.
            let properties = resource.properties().iter();
            for (property, value) in properties.filter(|(property, _)| *property != "name") {
                if let Some(doubt) = self.doubt(property, value, observed) {
                    result.unconfirmed.push(Unconfirmed {
                        resource: member.clone(),
                        property: property.clone(),
                        doubt,
                    });
                }
            }
            for setting in resource.settings().keys() {
                result.unconfirmed.push(Unconfirmed {
                    resource: member.clone(),
                    property: setting.clone(),
                    doubt: Doubt::NotReported,
                });
            }
        }
        // The device also reports the folder of the application, and the
        // folders that contain a declared object.
        let own_folder = self.application.to_string();
        let holds_declared = |resource: &ObservedResource| {
            resource.kind == "tm:sys:folder"
                && matched.iter().any(|index| {
                    self.resources[*index]
                        .path
                        .strip_prefix(resource.path.trim_end_matches('/'))
                        .is_some_and(|rest| rest.starts_with('/'))
                })
        };
        result.unexpected = self
            .resources
            .iter()
            .enumerate()
            .filter(|(index, resource)| {
                !matched.contains(index) && resource.path != own_folder && !holds_declared(resource)
            })
            .map(|(_, resource)| Member {
                kind: resource.kind.clone(),
                name: self.name_of(&resource.path).into(),
            })
            .collect();
        result
    }

    /// Finds a resource by the kind and the name of its declaration.
    #[doc(hidden)]
    #[must_use]
    pub fn position(&self, member: &Member) -> Option<usize> {
        self.resources.iter().position(|observed| {
            observed.kind == member.kind && self.name_of(&observed.path) == member.name
        })
    }

    /// Finds each property that a plan omits and the device still has. The
    /// device gives most omitted properties their default, but keeps some lists.
    #[doc(hidden)]
    #[must_use]
    pub fn kept(&self, plan: &Plan) -> Vec<Unconfirmed> {
        let mut kept = Vec::new();
        for change in plan.changes() {
            if change.action != ResourceAction::Update {
                continue;
            }
            let before = plan
                .previous()
                .and_then(|old| old.resource(&change.resource));
            let after = plan
                .desired()
                .and_then(|new| new.resource(&change.resource));
            let (Some(before), Some(after), Some(index)) =
                (before, after, self.position(&change.resource))
            else {
                continue;
            };
            let observed = &self.resources[index].properties;
            for (property, value) in before.properties() {
                if !after.properties().contains_key(property)
                    && self.doubt(property, value, observed).is_none()
                {
                    kept.push(Unconfirmed {
                        resource: change.resource.clone(),
                        property: property.clone(),
                        doubt: Doubt::Kept,
                    });
                }
            }
        }
        kept
    }

    /// Returns true if both reads show the same configuration. A field that
    /// shows the state of an object can be different.
    #[cfg(not(target_family = "wasm"))]
    #[doc(hidden)]
    #[must_use]
    pub fn same_configuration(&self, other: &Self) -> bool {
        self.resources.len() == other.resources.len()
            && self.settings == other.settings
            && self.resources.iter().all(|resource| {
                other
                    .resources
                    .iter()
                    .any(|candidate| resource.same_revision(candidate))
            })
    }

    /// Returns the name of an object in this application, or its full path if
    /// the object is in a different place.
    fn name_of<'a>(&self, path: &'a str) -> &'a str {
        self.folders()
            .iter()
            .find_map(|folder| path.strip_prefix(folder.as_str()))
            .unwrap_or(path)
    }

    /// The folder of the application, and then its partition.
    fn folders(&self) -> [String; 2] {
        [
            format!("{}/", self.application),
            format!("/{}/", self.application.partition()),
        ]
    }

    fn doubt(
        &self,
        property: &str,
        declared: &Value,
        observed: &Map<String, Value>,
    ) -> Option<Doubt> {
        // The device gives the encrypted form of a secret, or nothing.
        let field = json!({ property: declared });
        if secret::tokens(&field).is_ok_and(|found| !found.is_empty()) {
            return Some(Doubt::NotReported);
        }
        if let Some(value) = observed.get(property) {
            return (!self.agrees(declared, value)).then_some(Doubt::Different);
        }
        // REST reports a list of objects, such as pool members, as a
        // subcollection with a different name.
        let Some(items) = observed.get(&format!("{property}Reference")) else {
            return Some(Doubt::NotReported);
        };
        let empty = Vec::new();
        let items = items["items"].as_array().unwrap_or(&empty);
        let Some(entries) = declared.as_array() else {
            return Some(Doubt::Different);
        };
        if !entries
            .iter()
            .all(|entry| items.iter().any(|item| self.is_entry(entry, item)))
        {
            return Some(Doubt::Different);
        }
        let own = |item: &&Value| property == "profiles" && is_security_profile(item, observed);
        let made = items
            .iter()
            .filter(own)
            .filter(|item| !entries.iter().any(|entry| self.is_entry(entry, item)))
            .count();
        (items.len() - made != entries.len()).then_some(Doubt::Additional)
    }

    /// Compares an entry of a list with an object that the device reports. The
    /// declaration can give only the name of an entry.
    ///
    /// The device can put the folder of the application before the name of an
    /// entry. That is a different name, for example for a data group record.
    fn is_entry(&self, entry: &Value, item: &Value) -> bool {
        let part = |field: &str| item[field].as_str();
        let path = part("partition")
            .zip(part("name"))
            .map(|(partition, name)| {
                let folder = part("subPath").map_or(String::new(), |folder| format!("{folder}/"));
                Value::String(format!("/{partition}/{folder}{name}"))
            });
        let named = |name: &Value| {
            [&item["fullPath"], &item["name"]]
                .into_iter()
                .chain(&path)
                .any(|observed| self.agrees(name, observed))
        };
        match entry {
            Value::Object(fields) => fields.iter().all(|(field, value)| match field.as_str() {
                "name" => named(value),
                field => match item.as_object() {
                    Some(item) => self.doubt(field, value, item).is_none(),
                    None => false,
                },
            }),
            name => named(name),
        }
    }

    /// The device completes a short name with a folder, and adds defaults to an
    /// object.
    fn agrees(&self, declared: &Value, observed: &Value) -> bool {
        match (declared, observed) {
            (Value::String(declared), Value::String(observed)) => {
                let observed = observed.trim_end();
                declared == observed
                    || self
                        .folders()
                        .iter()
                        .any(|folder| observed.strip_prefix(folder.as_str()) == Some(declared))
            }
            (Value::Array(declared), Value::Array(observed)) => {
                declared.len() == observed.len()
                    && declared
                        .iter()
                        .zip(observed)
                        .all(|(declared, observed)| self.agrees(declared, observed))
            }
            (Value::Object(_) | Value::String(_), Value::Object(_)) => {
                self.is_entry(declared, observed)
            }
            // REST accepts a number as text, and reports some numbers as text.
            (Value::String(text), Value::Number(number))
            | (Value::Number(number), Value::String(text)) => *text == number.to_string(),
            _ => declared == observed,
        }
    }
}

/// True for the profile `ASM_<policy>`, which the device itself puts on a
/// virtual server when an LTM policy of it names a WAF policy. A profile of
/// `ltm/profile` with such a name is from a user.
fn is_security_profile(item: &Value, server: &Map<String, Value>) -> bool {
    let named = item["name"]
        .as_str()
        .and_then(|name| name.strip_prefix("ASM_"))
        .is_some_and(|policy| !policy.is_empty());
    let has_policy = server
        .get("policiesReference")
        .and_then(|policies| policies["items"].as_array())
        .is_some_and(|policies| !policies.is_empty());
    let from_user = item["nameReference"]["link"]
        .as_str()
        .is_some_and(|link| link.contains("/ltm/profile/"));
    named && has_policy && !from_user
}

#[cfg(not(target_family = "wasm"))]
impl ObservedResource {
    fn same_revision(&self, other: &Self) -> bool {
        if self.kind != other.kind || self.path != other.path {
            return false;
        }
        // Some kinds have no generation, and REST then reports zero.
        let generation = |resource: &Self| {
            resource
                .properties
                .get("generation")
                .and_then(Value::as_u64)
                .filter(|generation| *generation != 0)
        };
        match (generation(self), generation(other)) {
            (None, None) => self.properties == other.properties,
            (before, after) => before == after,
        }
    }
}

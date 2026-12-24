// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A Declarative Onboarding declaration, from typed objects or from JSON.
//!
//! ```
//! use bigip_application::onboarding::{Declaration, SelfIp, Vlan, VlanInterface};
//!
//! let mut internal = Vlan::new(vec![VlanInterface::new("1.1")]);
//! internal.tag = Some(10);
//! let address = SelfIp::new("192.0.2.5/24".parse()?, "internal");
//!
//! let mut declaration = Declaration::new("1.47.0");
//! declaration.insert("internal", internal);
//! declaration.insert("internal-self", address);
//! assert!(declaration.warnings().is_empty());
//!
//! // Follow the link from the self IP to its VLAN.
//! let link = declaration.link("internal-self", "vlan").unwrap();
//! let (name, vlan) = declaration.follow::<Vlan>(&link)?.unwrap();
//! assert_eq!((name.as_str(), vlan.tag), ("internal", Some(10)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#[expect(clippy::large_enum_variant, reason = "a program holds few objects")]
mod classes;
mod values;

use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::document::{Finding, Level, Link, Rule, Schema, Target};

pub use classes::*;
pub use values::{Address, Secret};

/// A class that the tenant of a declaration can hold.
pub trait Class: Into<Object> {
    /// The word in `class`.
    const NAME: &'static str;

    /// The object, if it has this class.
    fn from_object(object: Object) -> Option<Self>;
}

/// The declaration, or an object of it, does not follow the types. The text
/// has paths and rules, and never a value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Invalid {
    /// What does not follow the types. This can be empty for an object with a
    /// value that is correct for the engine but that Rust cannot hold.
    pub findings: Vec<Finding>,
}

impl fmt::Display for Invalid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the DO declaration does not follow its types")?;
        for (at, finding) in self.findings.iter().enumerate() {
            let sign = if at == 0 { ": " } else { "; " };
            write!(formatter, "{sign}{finding}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Invalid {}

/// A declaration where each known property has the type of the catalogue.
///
/// The declaration keeps each property that the types do not know, and
/// [`Self::warnings`] names it. DO makes the final check with its own schema.
#[derive(Clone, PartialEq)]
pub struct Declaration {
    document: Value,
}

/// A declaration can have secrets, so this shows only its version.
impl fmt::Debug for Declaration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Declaration")
            .field("schema_version", &self.device()["schemaVersion"])
            .finish_non_exhaustive()
    }
}

impl Declaration {
    /// A declaration without objects, for this version of the schema.
    #[must_use]
    pub fn new(schema_version: &str) -> Self {
        Self {
            document: json!({
                "class": "Device",
                "schemaVersion": schema_version,
                "Common": {"class": "Tenant"},
            }),
        }
    }

    /// A declaration from JSON, also one inside the envelope of class `DO`.
    ///
    /// # Errors
    /// The document is not a declaration, or a known property has a wrong type.
    pub fn from_json(document: Value) -> Result<Self, Invalid> {
        check(&document)?;
        Ok(Self { document })
    }

    /// The document that DO takes. It can have secrets.
    #[must_use]
    pub const fn as_json(&self) -> &Value {
        &self.document
    }

    /// As [`Self::as_json`].
    #[must_use]
    pub fn into_json(self) -> Value {
        self.document
    }

    /// What the types do not know, and what they find missing. None of these
    /// stops a deployment, because the device can have another version of DO.
    #[must_use]
    pub fn warnings(&self) -> Vec<Finding> {
        Schema::onboarding().check(&self.document)
    }

    /// The properties of the declaration itself, without the tenant.
    ///
    /// # Errors
    /// These types cannot hold a value.
    pub fn settings(&self) -> Result<Device, Invalid> {
        self.read("", "Device")
    }

    /// Sets the properties of the declaration itself. The tenant stays.
    pub fn set_settings(&mut self, settings: &Device) {
        merge(self.device_mut(), settings, &["Common", "class"]);
    }

    /// The properties of the tenant itself, such as the host name.
    ///
    /// # Errors
    /// These types cannot hold a value.
    pub fn tenant(&self) -> Result<Tenant, Invalid> {
        self.read("/Common", "Tenant")
    }

    /// Sets the host name of the device.
    pub fn set_hostname(&mut self, name: &str) {
        self.common_mut().insert("hostname".into(), name.into());
    }

    /// The envelope that sends the declaration to another device.
    ///
    /// # Errors
    /// These types cannot hold a value.
    pub fn envelope(&self) -> Result<Option<Do>, Invalid> {
        if self.document["class"] == "DO" {
            return hold(&self.document, "", "DO", &self.document).map(Some);
        }
        Ok(None)
    }

    /// The name and the class of each object. The name of an SNMP community is
    /// a secret.
    pub fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        let common = self.device()["Common"].as_object();
        let objects = common.into_iter().flatten();
        objects.filter_map(|(name, object)| Some((name.as_str(), object.get("class")?.as_str()?)))
    }

    /// One object, or none if the declaration does not have the name.
    ///
    /// # Errors
    /// The types do not know the class, or cannot hold a value.
    pub fn object(&self, name: &str) -> Result<Option<Object>, Invalid> {
        let Some(class) = self.device()["Common"][name]["class"].as_str() else {
            return Ok(None);
        };
        self.read(&format!("/Common/{}", escaped(name)), class)
            .map(Some)
    }

    /// One object of a class. An object of another class gives none.
    ///
    /// # Errors
    /// These types cannot hold a value of the object.
    pub fn get<T: Class>(&self, name: &str) -> Result<Option<T>, Invalid> {
        if self.device()["Common"][name]["class"] != T::NAME {
            return Ok(None);
        }
        Ok(self.object(name)?.and_then(T::from_object))
    }

    /// Each object of a class, with its name.
    ///
    /// # Errors
    /// These types cannot hold a value of one of them.
    pub fn of<T: Class>(&self) -> Result<Vec<(String, T)>, Invalid> {
        let names = self.names().filter(|(_, class)| *class == T::NAME);
        let one = |(name, _): (&str, &str)| Ok(self.get(name)?.map(|one| (name.to_owned(), one)));
        names.map(one).filter_map(Result::transpose).collect()
    }

    /// Adds an object, or replaces the one with this name.
    pub fn insert(&mut self, name: &str, object: impl Into<Object>) {
        let object = json(&object.into());
        self.common_mut().insert(name.to_owned(), object);
    }

    /// Removes an object. False if the declaration does not have the name.
    ///
    /// **DO then deletes the object from the device** if the declaration still
    /// has another object of its class.
    pub fn remove(&mut self, name: &str) -> bool {
        let common = self.common_mut();
        common.get(name).is_some_and(|one| one["class"].is_string())
            && common.remove(name).is_some()
    }

    /// Each property that names another object, with what it names. The paths
    /// start at the declaration.
    #[must_use]
    pub fn links(&self) -> Vec<Link> {
        Schema::onboarding().links(self.device())
    }

    /// The link of one property of an object. `property` is the name in the
    /// document, such as `vlan`, or a path such as `rules/0/source/vlans/1`.
    #[must_use]
    pub fn link(&self, name: &str, property: &str) -> Option<Link> {
        let path = format!("/Common/{}/{property}", escaped(name));
        self.links().into_iter().find(|link| link.path == path)
    }

    /// The object of this declaration that a link names. A link to the device,
    /// to nothing or to an object of another class gives none.
    ///
    /// # Errors
    /// These types cannot hold a value of the object.
    pub fn follow<T: Class>(&self, link: &Link) -> Result<Option<(String, T)>, Invalid> {
        let Target::Document { path, .. } = &link.target else {
            return Ok(None);
        };
        let name = path.strip_prefix("/Common/").unwrap_or_default();
        let name = name.replace("~1", "/").replace("~0", "~");
        Ok(self.get(&name)?.map(|object| (name, object)))
    }

    fn device(&self) -> &Value {
        inner(&self.document)
    }

    fn device_mut(&mut self) -> &mut Value {
        if self.document["class"] == "DO" {
            &mut self.document["declaration"]
        } else {
            &mut self.document
        }
    }

    fn common_mut(&mut self) -> &mut Map<String, Value> {
        let common = &mut self.device_mut()["Common"];
        if !common.is_object() {
            *common = json!({"class": "Tenant"});
        }
        common.as_object_mut().expect("the tenant is an object")
    }

    fn read<T: DeserializeOwned>(&self, path: &str, class: &str) -> Result<T, Invalid> {
        let device = self.device();
        let value = device.pointer(path).unwrap_or(&Value::Null);
        hold(value, path, class, device)
    }
}

/// The declaration, which can be in an envelope.
fn inner(document: &Value) -> &Value {
    if document["class"] == "DO" {
        &document["declaration"]
    } else {
        document
    }
}

/// Checks a document as [`Declaration::from_json`] does.
///
/// # Errors
/// The document is not a declaration, or a known property has a wrong type.
pub fn check(document: &Value) -> Result<(), Invalid> {
    let mut findings = Schema::onboarding().check(document);
    findings.retain(|finding| finding.level() == Level::Error);
    let device = inner(document);
    if findings.is_empty() && device["class"] != "Device" {
        let path = if std::ptr::eq(device, document) {
            ""
        } else {
            "/declaration"
        };
        findings.push(Finding {
            path: path.into(),
            rule: Rule::Type {
                expected: vec!["a block of class Device".into()],
            },
        });
    }
    if findings.is_empty() {
        Ok(())
    } else {
        Err(Invalid { findings })
    }
}

/// Reads a value as its class. The error of serde can show a value, so the
/// check gives the reason in its place.
fn hold<T: DeserializeOwned>(
    value: &Value,
    path: &str,
    class: &str,
    root: &Value,
) -> Result<T, Invalid> {
    let schema = Schema::onboarding();
    let Some(shape) = schema.classes.get(class) else {
        return Err(Invalid { findings: vec![] });
    };
    let plain = schema.plain(shape, value, root);
    serde_json::from_value(plain).map_err(|_| {
        let mut findings = Vec::new();
        schema.value(shape, value, path, &mut findings);
        Invalid { findings }
    })
}

/// Writes the properties of a block over those of a document. A property that
/// the block leaves out goes away, if the types know it.
fn merge(document: &mut Value, block: &impl Serialize, kept: &[&str]) {
    let known = &Schema::onboarding().classes["Device"].properties;
    let Value::Object(map) = document else {
        return;
    };
    map.retain(|name, _| kept.contains(&name.as_str()) || !known.contains_key(name));
    if let Value::Object(own) = json(block) {
        map.extend(own);
    }
}

fn json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).expect("the types of a document have a form in JSON")
}

fn escaped(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

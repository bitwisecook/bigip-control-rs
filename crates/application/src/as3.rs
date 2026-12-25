// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An AS3 declaration, from typed objects or from JSON.
//!
//! ```
//! use bigip_application::as3::{Declaration, Place, Pool, PoolMember, Reference, ServiceHttp};
//!
//! let mut member = PoolMember::new(80);
//! member.server_addresses = Some(vec!["192.0.2.10".parse()?]);
//! let mut pool = Pool::default();
//! pool.members = Some(vec![member]);
//! let mut service = ServiceHttp::default();
//! service.pool = Some(Reference::Use("web-pool".into()).into());
//!
//! let mut declaration = Declaration::new("3.56.0");
//! let place = Place::new("shop", "web", "serviceMain");
//! declaration.insert(&place, service);
//! declaration.insert(&place.beside("web-pool"), pool);
//!
//! // Follow the link from the service to its pool.
//! let link = declaration.link(&place, "pool").unwrap();
//! let (found, pool) = declaration.follow::<Pool>(&link)?.unwrap();
//! assert_eq!(found.to_string(), "/shop/web/web-pool");
//! assert_eq!(pool.members.unwrap()[0].service_port, 80);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#[expect(clippy::large_enum_variant, reason = "a program holds few objects")]
mod classes;
pub mod deployment;

use std::fmt;
use std::str::FromStr;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::document::typed::{Typed, escaped, unescaped};
use crate::document::{Finding, Level, Link, Rule, Schema, Target};

pub use crate::document::{Address, Hidden, Invalid, Secret};
pub use classes::*;

/// A class that an application can hold.
pub trait Class: Into<Object> {
    /// The word in `class`.
    const NAME: &'static str;

    /// The object, if it has this class.
    fn from_object(object: Object) -> Option<Self>;
}

/// The name of an object, as AS3 writes it.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub enum Reference {
    /// An object of the declaration: a name in the same application, or a path
    /// such as `/tenant/application/object`.
    #[serde(rename = "use")]
    Use(String),
    /// The full path of an object that the device already has.
    #[serde(rename = "bigip")]
    Bigip(String),
}

/// Where an object is in a declaration.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Place {
    pub tenant: String,
    pub application: String,
    pub name: String,
}

impl Place {
    #[must_use]
    pub fn new(tenant: &str, application: &str, name: &str) -> Self {
        Self {
            tenant: tenant.into(),
            application: application.into(),
            name: name.into(),
        }
    }

    /// Another object of the same application.
    #[must_use]
    pub fn beside(&self, name: &str) -> Self {
        Self::new(&self.tenant, &self.application, name)
    }

    fn pointer(&self) -> String {
        let [tenant, application, name] =
            [&self.tenant, &self.application, &self.name].map(|part| escaped(part));
        format!("/{tenant}/{application}/{name}")
    }

    fn from_pointer(pointer: &str) -> Option<Self> {
        let mut parts = pointer.strip_prefix('/')?.split('/').map(unescaped);
        let place = Self {
            tenant: parts.next()?,
            application: parts.next()?,
            name: parts.next()?,
        };
        parts.next().is_none().then_some(place)
    }
}

/// The form of AS3, such as `/tenant/application/object`.
impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "/{}/{}/{}",
            self.tenant, self.application, self.name
        )
    }
}

/// The text is not a path such as `/tenant/application/object`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("expected a path such as /tenant/application/object")]
pub struct NotAPlace;

impl FromStr for Place {
    type Err = NotAPlace;

    fn from_str(text: &str) -> Result<Self, NotAPlace> {
        let parts: Vec<_> = text.split('/').collect();
        match parts[..] {
            ["", tenant, application, name] if ![tenant, application, name].contains(&"") => {
                Ok(Self::new(tenant, application, name))
            }
            _ => Err(NotAPlace),
        }
    }
}

/// A declaration where each known property has the type of the catalogue.
///
/// The declaration keeps each property that the types do not know, and
/// [`Self::warnings`] names it. AS3 makes the final check with its own schema.
#[derive(Clone, PartialEq)]
pub struct Declaration {
    document: Value,
}

/// A declaration can have secrets, so this shows only its version.
impl fmt::Debug for Declaration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Declaration")
            .field("schema_version", &self.adc()["schemaVersion"])
            .finish_non_exhaustive()
    }
}

impl Declaration {
    /// A declaration without tenants, for this version of the schema.
    #[must_use]
    pub fn new(schema_version: &str) -> Self {
        Self {
            document: json!({"class": "ADC", "schemaVersion": schema_version}),
        }
    }

    /// A declaration from JSON, also one inside a request of class `AS3`.
    ///
    /// # Errors
    /// The document is not a declaration, or a known property has a wrong type.
    pub fn from_json(document: Value) -> Result<Self, Invalid> {
        check(&document)?;
        Ok(Self { document })
    }

    /// The document that AS3 takes. It can have secrets.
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
    /// stops a deployment, because the device can have another version of AS3.
    #[must_use]
    pub fn warnings(&self) -> Vec<Finding> {
        Schema::as3().check(&self.document)
    }

    /// The properties of the request around the declaration, if it has one.
    ///
    /// # Errors
    /// These types cannot hold a value.
    pub fn request(&self) -> Result<Option<As3>, Invalid> {
        if self.document["class"] == "AS3" {
            return engine()
                .read(&self.document, "", "AS3", &self.document)
                .map(Some);
        }
        Ok(None)
    }

    /// The properties of the declaration itself, without the tenants.
    ///
    /// # Errors
    /// These types cannot hold a value.
    pub fn settings(&self) -> Result<Adc, Invalid> {
        self.read("", "ADC")
    }

    /// Sets the properties of the declaration itself. The tenants stay.
    pub fn set_settings(&mut self, settings: &Adc) {
        engine().merge(self.adc_mut(), settings, "ADC", &["Common", "class"]);
    }

    /// The name of each tenant.
    pub fn tenants(&self) -> impl Iterator<Item = &str> {
        blocks(self.adc(), "Tenant")
    }

    /// The properties of a tenant, without its applications.
    ///
    /// # Errors
    /// These types cannot hold a value.
    pub fn tenant(&self, name: &str) -> Result<Option<Tenant>, Invalid> {
        self.block(&format!("/{}", escaped(name)), "Tenant")
    }

    /// Sets the properties of a tenant, or adds one. The applications stay.
    pub fn set_tenant(&mut self, name: &str, tenant: &Tenant) {
        let block = entry(self.adc_mut(), name, "Tenant");
        engine().merge(block, tenant, "Tenant", &["Shared", "class"]);
    }

    /// The name of each application of a tenant.
    pub fn applications(&self, tenant: &str) -> impl Iterator<Item = &str> {
        blocks(&self.adc()[tenant], "Application")
    }

    /// The properties of an application, without its objects.
    ///
    /// # Errors
    /// These types cannot hold a value.
    pub fn application(&self, tenant: &str, name: &str) -> Result<Option<Application>, Invalid> {
        let path = format!("/{}/{}", escaped(tenant), escaped(name));
        self.block(&path, "Application")
    }

    /// Sets the properties of an application, or adds one. The objects stay.
    pub fn set_application(&mut self, tenant: &str, name: &str, application: &Application) {
        let block = entry(self.adc_mut(), tenant, "Tenant");
        let block = entry(block, name, "Application");
        engine().merge(block, application, "Application", &["serviceMain", "class"]);
    }

    /// The place and the class of each object.
    #[must_use]
    pub fn objects(&self) -> Vec<(Place, &str)> {
        let settings = &Schema::as3().classes["Application"].properties;
        let mut found = Vec::new();
        for tenant in self.tenants() {
            for application in self.applications(tenant) {
                let block = &self.adc()[tenant][application];
                for (name, object) in block.as_object().into_iter().flatten() {
                    if let Some(class) = object["class"].as_str()
                        && (name == "serviceMain" || !settings.contains_key(name))
                    {
                        found.push((Place::new(tenant, application, name), class));
                    }
                }
            }
        }
        found
    }

    /// One object, or none if the declaration does not have the place.
    ///
    /// # Errors
    /// The types do not know the class, or cannot hold a value.
    pub fn object(&self, place: &Place) -> Result<Option<Object>, Invalid> {
        let path = place.pointer();
        let object = self.adc().pointer(&path);
        let Some(word) = object.and_then(|object| object["class"].as_str()) else {
            return Ok(None);
        };
        let others = Schema::as3().classes["Application"].others.as_ref();
        let class = others.and_then(|others| others.classes.get(word));
        self.read(&path, class.map_or(word, String::as_str))
            .map(Some)
    }

    /// One object of a class. An object of another class gives none.
    ///
    /// # Errors
    /// These types cannot hold a value of the object.
    pub fn get<T: Class>(&self, place: &Place) -> Result<Option<T>, Invalid> {
        let object = self.adc().pointer(&place.pointer());
        if object.is_none_or(|object| object["class"] != T::NAME) {
            return Ok(None);
        }
        Ok(self.object(place)?.and_then(T::from_object))
    }

    /// Each object of a class, with its place.
    ///
    /// # Errors
    /// These types cannot hold a value of one of them.
    pub fn of<T: Class>(&self) -> Result<Vec<(Place, T)>, Invalid> {
        let objects = self.objects().into_iter();
        let objects = objects.filter(|(_, class)| *class == T::NAME);
        let one = |(place, _)| Ok(self.get(&place)?.map(|object| (place, object)));
        objects.map(one).filter_map(Result::transpose).collect()
    }

    /// Adds an object, or replaces the one at this place. This also adds the
    /// tenant and the application, if they are not there.
    pub fn insert(&mut self, place: &Place, object: impl Into<Object>) {
        let object = engine().write_object(&object.into(), "Application");
        let tenant = entry(self.adc_mut(), &place.tenant, "Tenant");
        let application = entry(tenant, &place.application, "Application");
        application[place.name.as_str()] = object;
    }

    /// Removes an object. False if the declaration does not have the place.
    ///
    /// **AS3 then deletes the object from the device.** An application without
    /// objects stays, and AS3 refuses it.
    pub fn remove(&mut self, place: &Place) -> bool {
        let path = format!(
            "/{}/{}",
            escaped(&place.tenant),
            escaped(&place.application)
        );
        let application = self.adc_mut().pointer_mut(&path);
        application
            .and_then(Value::as_object_mut)
            .and_then(|application| application.remove(&place.name))
            .is_some()
    }

    /// Removes a tenant from the declaration.
    ///
    /// AS3 leaves the tenant on the device, except with the update mode
    /// `complete`. To delete it, declare the tenant without applications.
    pub fn remove_tenant(&mut self, name: &str) -> bool {
        map(self.adc_mut()).remove(name).is_some()
    }

    /// Each property that names another object, with what it names. The paths
    /// start at the declaration.
    #[must_use]
    pub fn links(&self) -> Vec<Link> {
        Schema::as3().links(self.adc())
    }

    /// The link of one property of an object. `property` is the name in the
    /// document, such as `pool`, or a path such as `members/0/monitors/1`.
    #[must_use]
    pub fn link(&self, place: &Place, property: &str) -> Option<Link> {
        let path = format!("{}/{property}", place.pointer());
        let named = [path.clone(), format!("{path}/use"), format!("{path}/bigip")];
        self.links()
            .into_iter()
            .find(|link| named.contains(&link.path))
    }

    /// The object of this declaration that a link names. A link to the device,
    /// to nothing or to an object of another class gives none.
    ///
    /// # Errors
    /// These types cannot hold a value of the object.
    pub fn follow<T: Class>(&self, link: &Link) -> Result<Option<(Place, T)>, Invalid> {
        let Target::Document { path, .. } = &link.target else {
            return Ok(None);
        };
        let Some(place) = Place::from_pointer(path) else {
            return Ok(None);
        };
        Ok(self.get(&place)?.map(|object| (place, object)))
    }

    fn adc(&self) -> &Value {
        inner(&self.document)
    }

    fn adc_mut(&mut self) -> &mut Value {
        if self.document["class"] == "AS3" {
            &mut self.document["declaration"]
        } else {
            &mut self.document
        }
    }

    fn block<T: DeserializeOwned>(&self, path: &str, class: &str) -> Result<Option<T>, Invalid> {
        if self
            .adc()
            .pointer(path)
            .is_none_or(|block| block["class"] != class)
        {
            return Ok(None);
        }
        self.read(path, class).map(Some)
    }

    fn read<T: DeserializeOwned>(&self, path: &str, class: &str) -> Result<T, Invalid> {
        let adc = self.adc();
        let value = adc.pointer(path).unwrap_or(&Value::Null);
        engine().read(value, path, class, adc)
    }
}

/// The declaration, which can be in a request.
fn inner(document: &Value) -> &Value {
    if document["class"] == "AS3" {
        &document["declaration"]
    } else {
        document
    }
}

/// The names of the blocks with a class.
fn blocks<'a>(holder: &'a Value, class: &'static str) -> impl Iterator<Item = &'a str> {
    let entries = holder.as_object().into_iter().flatten();
    entries
        .filter(move |(_, block)| block["class"] == class)
        .map(|(name, _)| name.as_str())
}

fn map(value: &mut Value) -> &mut Map<String, Value> {
    if !value.is_object() {
        *value = json!({});
    }
    value.as_object_mut().expect("the value is an object")
}

/// The block with a name, which this adds if it is not there.
fn entry<'a>(holder: &'a mut Value, name: &str, class: &str) -> &'a mut Value {
    map(holder)
        .entry(name)
        .or_insert_with(|| json!({"class": class}))
}

/// Checks a document as [`Declaration::from_json`] does.
///
/// # Errors
/// The document is not a declaration, or a known property has a wrong type.
pub fn check(document: &Value) -> Result<(), Invalid> {
    let mut findings = Schema::as3().check(document);
    findings.retain(|finding| finding.level() == Level::Error);
    let adc = inner(document);
    if findings.is_empty() && adc["class"] != "ADC" {
        let request = !std::ptr::eq(adc, document);
        findings.push(Finding {
            path: if request { "/declaration" } else { "" }.into(),
            rule: Rule::Type {
                expected: vec!["a block of class ADC".into()],
            },
        });
    }
    if findings.is_empty() {
        Ok(())
    } else {
        Err(engine().invalid(findings))
    }
}

fn engine() -> Typed {
    Typed {
        schema: Schema::as3(),
        document: "AS3 declaration",
    }
}

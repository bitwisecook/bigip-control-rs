// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The types of a whole document of an engine, such as an AS3 declaration, a
//! check of a document against them, and the links in a document.
//!
//! The engine makes the final check with the schema of its own version. Thus a
//! property or a word that is not in the catalogue is a warning here.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

mod check;
mod deployed;
mod links;
mod outline;
mod plain;
pub mod read;
pub(crate) mod typed;
mod values;

pub use check::{Finding, Level, Rule, property};
pub use deployed::{Deployed, DeployedName, DeployedObject, DeployedProperty, Given, Unmapped};
pub use links::{Link, Native, Target};
pub use outline::Block;
pub use typed::Invalid;
pub use values::{Address, Hidden, NotAnAddress, Secret};

/// The types of one document, from `catalogue/documents/`.
#[derive(Clone, Debug, Deserialize)]
pub struct Schema {
    /// The engine that takes the document, such as `as3`.
    pub document: String,
    /// The version of the engine that the types are from.
    pub version: String,
    /// The address of the source.
    pub source: String,
    /// The licence of the source.
    pub license: String,
    /// The source of the native object and field of each class and property.
    pub native: Option<NativeSource>,
    /// How a name without `by` names an object.
    #[serde(default)]
    pub names: Names,
    /// The engine also takes a number or a flag as a text.
    #[serde(default)]
    pub coerces: bool,
    /// The type of a whole document.
    pub root: Shape,
    /// The named classes.
    pub classes: BTreeMap<String, Shape>,
}

/// Where the native objects and fields of a document come from.
#[derive(Clone, Debug, Deserialize)]
pub struct NativeSource {
    pub source: String,
    pub license: String,
}

impl Schema {
    /// Reads a file of `catalogue/documents/`.
    ///
    /// # Errors
    /// The text is not such a file.
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// The type of a document that is only one object of a class, such as a
    /// `Pool` or a reply of the engine.
    #[must_use]
    pub fn root_of(&self, class: &str) -> Option<Shape> {
        let block = serde_json::json!({ "type": "block", "class": class });
        self.classes
            .contains_key(class)
            .then(|| serde_json::from_value(block).ok())?
    }

    /// The path of each value that has no type, such as `Tenant.verifiers.*`.
    /// An entry of a list or a map is `*`, and a variant has its word.
    #[must_use]
    pub fn untyped(&self) -> Vec<String> {
        fn walk(shape: &Shape, path: &str, found: &mut Vec<String>) {
            if shape.sort == Type::Any {
                found.push(path.to_owned());
            }
            for each in shape.of.shapes() {
                let entry = shape.sort != Type::Choice;
                walk(
                    each,
                    &format!("{path}{}", if entry { ".*" } else { "" }),
                    found,
                );
            }
            for (name, one) in &shape.properties {
                walk(one, &format!("{path}.{name}"), found);
            }
            if let Some(others) = &shape.others {
                walk(others, &format!("{path}.*"), found);
            }
            for (word, one) in shape.variants.iter().flat_map(|variants| &variants.of) {
                walk(one, &format!("{path}[{word}]"), found);
            }
        }
        let mut found = Vec::new();
        for (name, class) in &self.classes {
            walk(class, name, &mut found);
        }
        found.dedup();
        found
    }

    /// The class that a block with the value has, if the types name one.
    #[must_use]
    pub fn class_of<'a>(&'a self, shape: &'a Shape, value: &Map<String, Value>) -> Option<&'a str> {
        match (&shape.class, &shape.by) {
            (Some(name), _) => Some(name),
            (None, Some(by)) => {
                let word = value.get(by)?.as_str()?;
                shape.classes.get(word).map(String::as_str)
            }
            (None, None) => None,
        }
    }

    /// Each block that gives properties to the value: the block, the class that
    /// it names, and the variants that the words in the value select.
    fn blocks<'a>(&'a self, shape: &'a Shape, value: &Map<String, Value>) -> Vec<&'a Shape> {
        let mut found = Vec::new();
        self.add_blocks(shape, value, &mut found);
        let mut at = 0;
        while let Some(block) = found.get(at).copied() {
            if let Some(variants) = &block.variants {
                let word = Self::word(&found, &variants.by, value);
                if let Some(variant) = word.and_then(|word| variants.of.get(word)) {
                    self.add_blocks(variant, value, &mut found);
                }
            }
            at += 1;
        }
        found
    }

    /// The word that selects a variant. A word that is not there has the default
    /// of its property.
    fn word<'a>(blocks: &[&'a Shape], by: &str, value: &'a Map<String, Value>) -> Option<&'a str> {
        value.get(by).and_then(Value::as_str).or_else(|| {
            let mut given = blocks.iter().filter_map(|one| one.properties.get(by));
            given.find_map(|one| one.default.as_ref()?.as_str())
        })
    }

    fn add_blocks<'a>(
        &'a self,
        shape: &'a Shape,
        value: &Map<String, Value>,
        found: &mut Vec<&'a Shape>,
    ) {
        let named = self
            .class_of(shape, value)
            .and_then(|name| self.classes.get(name));
        let own = shape.class.is_none() && shape.by.is_none() || !shape.properties.is_empty();
        for block in named.into_iter().chain(own.then_some(shape)) {
            if !found.iter().any(|one| std::ptr::eq(*one, block)) {
                found.push(block);
            }
        }
    }
}

/// A function that reads the types of one engine once.
macro_rules! engines {
    ($($(#[$text:meta])* $name:ident = $file:literal;)*) => {
        impl Schema {
            $($(#[$text])*
            #[must_use]
            pub fn $name() -> &'static Self {
                static SCHEMA: std::sync::LazyLock<Schema> = std::sync::LazyLock::new(|| {
                    Schema::parse(include_str!(concat!("../../../catalogue/documents/", $file)))
                        .expect("the catalogue has the types of each engine")
                });
                &SCHEMA
            })*
        }
    };
}

engines! {
    /// A document of Declarative Onboarding.
    onboarding = "do.json";
}

#[cfg(feature = "document-types")]
engines! {
    /// An AS3 declaration or request.
    as3 = "as3.json";
    /// A request, a reply and the settings of FAST, with the parameters of each
    /// template that F5 supplies.
    fast = "fast.json";
    /// The parameters of a classic iApp, its service and its template.
    iapps = "iapps.json";
    /// A block of iApps LX.
    iapps_lx = "iapps-lx.json";
    /// An application of the Declarative API. The catalogue of the native kinds
    /// has the types of its resources, see [`Schema::natives`].
    declarative_api = "declarative-api.json";
}

#[cfg(feature = "document-types")]
impl Schema {
    /// The types of the documents of an engine: `as3`, `do`, `fast`, `iapps`,
    /// `iapps-lx` or `declarative-api`.
    #[must_use]
    pub fn of(engine: &str) -> Option<&'static Self> {
        match engine {
            "as3" => Some(Self::as3()),
            "do" => Some(Self::onboarding()),
            "fast" => Some(Self::fast()),
            "iapps" => Some(Self::iapps()),
            "iapps-lx" => Some(Self::iapps_lx()),
            "declarative-api" => Some(Self::declarative_api()),
            _ => None,
        }
    }
}

/// How a text without `by` names an object.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Names {
    /// The tenant that has the objects with a short name. Without it, this is
    /// the tenant that has the link.
    pub partition: Option<String>,
    /// A text that starts with `/` can be the path of an object of the device.
    #[serde(default)]
    pub path: bool,
    /// A text that starts with `/` can be a pointer to a value of the document.
    #[serde(default)]
    pub pointer: bool,
}

/// The sort of a value.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Type {
    Text,
    /// One of the `words`. Without them, a word that the source does not list.
    Word,
    Integer,
    Number,
    Flag,
    Address,
    /// A name or an address.
    Host,
    Hostname,
    Url,
    Email,
    /// A date and a time in the form of RFC 3339.
    Time,
    Base64,
    /// An object with `properties`, or with a named class.
    Block,
    List,
    /// An object where the user gives each name.
    Map,
    /// One of the types in `of`.
    Choice,
    /// JSON `null`.
    Nothing,
    /// The source gives no type.
    Any,
}

impl fmt::Display for Type {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.serialize(formatter)
    }
}

/// The type of one value, with its facts.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a mark of the catalogue file"
)]
pub struct Shape {
    #[serde(rename = "type")]
    pub sort: Type,

    /// Of a block: the class that has its properties.
    pub class: Option<String>,
    /// Of a block: the property whose word selects one of `classes`.
    pub by: Option<String>,
    #[serde(default)]
    pub classes: BTreeMap<String, String>,
    #[serde(default)]
    pub properties: BTreeMap<String, Shape>,
    /// Of a block: the type of each other name.
    pub others: Option<Box<Shape>>,
    /// The source gives all the properties of a block, or all the words. Without
    /// it, there can be others.
    #[serde(default)]
    pub closed: bool,
    /// Of a block: the properties that are necessary. Those of a variant can
    /// be properties of the block that has the variant.
    #[serde(default)]
    pub required: Vec<String>,
    /// Of a block: a name, and the older name of the same property.
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
    /// Of a block: the properties that depend on a word.
    pub variants: Option<Variants>,
    /// Of a block: it has the properties of a native object. The word in this
    /// property beside the block is the kind, such as `tm:ltm:pool`.
    pub native: Option<String>,
    /// Of a class: a document has only one object of it.
    #[serde(default)]
    pub single: bool,
    /// Of a class or a variant: the native objects that it sets, the main one
    /// first. A variant also names those of its class.
    #[serde(default)]
    pub objects: Vec<ObjectFacts>,
    /// The native field that the property sets, such as `net/vlan#mtu`, or more
    /// than one. `#name` is the name of the object. In a class for a block, a
    /// field with `/` first continues the field of the property that has it.
    #[serde(default, deserialize_with = "one_or_more")]
    pub field: Vec<String>,
    /// Of a flag: the native words for true and false.
    #[serde(default)]
    pub flag: Vec<String>,
    /// The words that are another word on the device.
    #[serde(default, rename = "as")]
    pub native_words: BTreeMap<String, String>,
    /// The native field has the value inside another text.
    #[serde(default)]
    pub packed: bool,
    /// The text between the entries of a list, which is one text on the device.
    #[serde(default)]
    pub join: Option<String>,
    /// The device has the number divided by this one, such as minutes for
    /// seconds.
    #[serde(default)]
    pub divide: Option<u32>,
    /// The device gets the text before this one, such as an address without its
    /// prefix length.
    #[serde(default)]
    pub cut: Option<String>,

    /// Of a list or a map: the type of each entry. Of a choice: each type.
    #[serde(default)]
    pub of: Of,

    /// Of a word: the words that the source gives.
    #[serde(default)]
    pub words: Vec<String>,
    /// The only value.
    pub constant: Option<Value>,
    pub default: Option<Value>,

    pub minimum: Option<serde_json::Number>,
    pub maximum: Option<serde_json::Number>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub pattern: Option<String>,
    pub unit: Option<String>,

    /// Of an address: `optional` or `required`.
    pub prefix: Option<String>,
    #[serde(default)]
    pub route_domain: bool,

    pub link: Option<LinkFacts>,
    /// The text can also be a JSON pointer to a value of the same document.
    #[serde(default)]
    pub pointer: bool,

    /// The property applies only beside some values of the others.
    #[serde(default)]
    pub conditional: bool,
    /// Only the engine sets the value.
    #[serde(default)]
    pub read_only: bool,
    /// The value never goes into a preview, a journal or an error.
    #[serde(default)]
    pub secret: bool,
    /// Of a class: the name of its object is a secret too, as for an SNMP
    /// community. A path has `*` in its place.
    #[serde(default)]
    pub secret_name: bool,
}

/// A native object that a class sets.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectFacts {
    /// The kind, such as `net/vlan`.
    pub kind: String,
    pub name: NameSource,
    /// The fixed name, or the property that has the name.
    pub from: Option<String>,
    /// The text that the engine adds to the name.
    pub suffix: Option<String>,
    /// The part of the class that sets the object, such as `radius.servers`. The
    /// document has no such object without it.
    pub at: Option<String>,
    /// The list of the native object in which the class is one entry.
    pub entry: Option<String>,
    /// A flag of the class, and the folder of the object if it is true.
    #[serde(default)]
    pub folders: BTreeMap<String, String>,
}

/// How a native object gets its name.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NameSource {
    /// The name of the object in the document.
    Key,
    /// The kind has only one object.
    Only,
    /// The device itself.
    Device,
    /// The text in `from`.
    Fixed,
    /// The value of the property in `from`.
    Value,
    /// The name of each property that has no type of its own.
    Property,
}

fn one_or_more<'de, D: Deserializer<'de>>(source: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Names {
        One(String),
        More(Vec<String>),
    }
    Ok(match Names::deserialize(source)? {
        Names::One(name) => vec![name],
        Names::More(names) => names,
    })
}

/// The properties that a block has only for some words of one property.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variants {
    /// The property with the word.
    pub by: String,
    /// For each word, a block with the properties that it adds.
    pub of: BTreeMap<String, Shape>,
}

/// The type of the entries of a list or a map, or the types of a choice.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(untagged)]
pub enum Of {
    #[default]
    None,
    Each(Box<Shape>),
    Choice(Vec<Shape>),
}

impl Of {
    /// The types, in the order of the source.
    #[must_use]
    pub fn shapes(&self) -> &[Shape] {
        match self {
            Self::None => &[],
            Self::Each(shape) => std::slice::from_ref(shape),
            Self::Choice(shapes) => shapes,
        }
    }
}

/// What a link can name.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkFacts {
    /// How the link names its object. Empty for a name in the same document.
    #[serde(default)]
    pub by: Vec<By>,
    /// Classes of the same document.
    #[serde(default)]
    pub classes: Vec<String>,
    /// Kinds of objects of the device. `ltm/monitor/*` is each monitor.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// The entry of the same object that the text names.
    pub within: Option<String>,
    /// The evidence, if it is weaker than a reviewed example: `description`.
    pub source: Option<String>,
    /// Words that the text can also be, such as `none`.
    #[serde(default)]
    pub words: Vec<String>,
}

/// How a link names its object.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum By {
    /// A block with a pointer in the document in `use`.
    Use,
    /// A block with the path of an object of the device in `bigip`.
    Bigip,
    /// A block with the path of an object of a BIG-IQ in `cm`.
    Cm,
    /// A block with the address of an object of the REST service in `link`.
    Link,
    /// The path of an object of the device.
    Path,
    /// A pointer in the document.
    Pointer,
}

impl By {
    /// The property of the block that has the name.
    #[must_use]
    pub const fn property(self) -> Option<&'static str> {
        match self {
            Self::Use => Some("use"),
            Self::Bigip => Some("bigip"),
            Self::Cm => Some("cm"),
            Self::Link => Some("link"),
            Self::Path | Self::Pointer => None,
        }
    }
}

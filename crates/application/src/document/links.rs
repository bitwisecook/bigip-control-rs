// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The links in a document, and the objects that they name.

use serde::Serialize;
use serde_json::Value;

use super::check::{join, property};
use super::{By, LinkFacts, Names, Schema, Shape, Type};

/// One link of a document.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Link {
    /// The JSON pointer of the value that names the object.
    pub path: String,
    /// The name as the document gives it.
    pub name: String,
    pub target: Target,
}

/// What a link names.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "in", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Target {
    /// An object of the same document, by its JSON pointer.
    Document {
        path: String,
        class: Option<String>,
        /// The class is one that the link can name.
        expected: bool,
    },
    /// An object of the device, which has one of these kinds.
    Device { path: String, kinds: Vec<String> },
    /// A word, such as `none`, and not a name.
    Word,
    /// The document does not have the object.
    Missing,
}

/// A native object in a document, such as a resource of the Declarative API.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Native {
    /// The JSON pointer of the block with its properties.
    pub path: String,
    /// The kind in the catalogue, such as `ltm/pool`.
    pub kind: String,
}

/// What a walk through a document finds.
#[derive(Default)]
struct Found {
    secrets: Vec<String>,
    links: Vec<Link>,
    natives: Vec<Native>,
}

/// A place in the document, from the root to the value.
struct Place<'a> {
    root: &'a Value,
    rules: &'a Names,
    names: Vec<String>,
}

impl Place<'_> {
    fn path(&self) -> String {
        let names = self.names.iter();
        names.fold(String::new(), |path, name| join(&path, name))
    }

    fn at(&self, names: &[String]) -> Option<&Value> {
        names.iter().try_fold(self.root, |value, name| match value {
            Value::Object(map) => map.get(name),
            Value::Array(values) => values.get(name.parse::<usize>().ok()?),
            _ => None,
        })
    }

    fn class(&self, names: &[String]) -> Option<&str> {
        self.at(names)?.get("class")?.as_str()
    }

    /// The names of the nearest declaration above the value. A request of AS3
    /// can have the declaration inside it.
    fn base(&self) -> usize {
        (0..=self.names.len())
            .rev()
            .find(|&length| matches!(self.class(&self.names[..length]), Some("ADC" | "Device")))
            .unwrap_or(0)
    }

    fn found(&self, names: &[String], link: &LinkFacts) -> Option<Target> {
        let value = self.at(names)?;
        let class = value.get("class").and_then(Value::as_str);
        Some(Target::Document {
            path: names
                .iter()
                .fold(String::new(), |path, name| join(&path, name)),
            class: class.map(str::to_owned),
            expected: link.classes.is_empty()
                || class.is_some_and(|class| link.classes.iter().any(|one| one == class)),
        })
    }

    /// The object that an AS3 pointer names. The pointer starts at the
    /// declaration, at the nearest object with a class (`@/`), at a number of
    /// steps up (`2/`) or at the application. A later `@` is the name at the
    /// same depth of the value.
    fn pointer(&self, text: &str, link: &LinkFacts) -> Option<Target> {
        let text = text.strip_suffix('#').unwrap_or(text);
        let base = self.base();
        let own = &self.names[base..];
        let steps: Vec<&str> = text.split('/').collect();
        let (mut names, rest) = match steps[0] {
            "" => (Vec::new(), &steps[1..]),
            "@" => {
                let depth = (1..own.len())
                    .take_while(|&depth| self.class(&self.names[..base + depth]).is_some())
                    .last()
                    .unwrap_or(0);
                (own[..depth].to_vec(), &steps[1..])
            }
            up if up.bytes().all(|byte| byte.is_ascii_digit()) => {
                // The block with `use` stands for the property that has it.
                let last = own.last().map(String::as_str);
                let skipped = usize::from(matches!(last, Some("use" | "copyFrom" | "reuseFrom")));
                let kept = own.len().checked_sub(skipped + up.parse::<usize>().ok()?)?;
                (own[..kept].to_vec(), &steps[1..])
            }
            _ => {
                // A document for one tenant has its applications at the top.
                let depth = (1..own.len().min(2))
                    .find(|&depth| self.class(&self.names[..base + depth]) == Some("Application"));
                (own.get(..depth.unwrap_or(2))?.to_vec(), &steps[..])
            }
        };
        for step in rest {
            let name = match *step {
                "@" => own.get(names.len())?.clone(),
                name => name.replace("~1", "/").replace("~0", "~"),
            };
            names.push(name);
        }
        let full: Vec<String> = self.names[..base].iter().cloned().chain(names).collect();
        self.found(&full, link)
    }

    /// The entry of a list in the same object, such as
    /// `RoutingBGP.peerGroups[].name`, or `columnNames[]` for the texts of
    /// the nearest block that has this list.
    fn entry(&self, within: &str, text: &str, link: &LinkFacts) -> Option<Target> {
        let (list, key) = within.split_once("[]")?;
        let split = list.split_once('.');
        let (class, list) = split.map_or((None, list), |(class, list)| (Some(class), list));
        let length = (0..=self.names.len()).rev().find(|&length| {
            let names = &self.names[..length];
            match class {
                Some(class) => self.class(names) == Some(class),
                None => self
                    .at(names)
                    .is_some_and(|block| block.get(list).is_some()),
            }
        })?;
        let mut names = self.names[..length].to_vec();
        names.extend(list.split('.').map(str::to_owned));
        let entries = self.at(&names)?.as_array()?;
        let key = key.strip_prefix('.');
        let is_it = |entry: &Value| {
            let name = key.map_or(Some(entry), |key| entry.get(key));
            name.and_then(Value::as_str) == Some(text)
        };
        names.push(entries.iter().position(is_it)?.to_string());
        self.found(&names, link)
    }

    /// The object that a text without `by` names.
    fn name(&self, text: &str, link: &LinkFacts) -> Option<Target> {
        if let Some(within) = &link.within {
            return self.entry(within, text, link);
        }
        let base = &self.names[..self.base()];
        let below = |names: &[&str]| -> Vec<String> {
            let names = names.iter().map(|name| (*name).to_owned());
            base.iter().cloned().chain(names).collect()
        };
        if let Some(path) = text.strip_prefix('/') {
            let names: Vec<&str> = path.split('/').collect();
            return self
                .found(&below(&names), link)
                .filter(|_| self.rules.pointer);
        }
        let tenant = match &self.rules.partition {
            Some(partition) => partition.as_str(),
            None => self.names.get(base.len())?,
        };
        self.found(&below(&[tenant, text]), link)
    }

    fn target(&self, by: Option<By>, text: &str, link: &LinkFacts) -> Target {
        if link.words.iter().any(|word| word == text) {
            return Target::Word;
        }
        let device = || Target::Device {
            path: text.to_owned(),
            kinds: link.kinds.clone(),
        };
        match by {
            Some(By::Use | By::Pointer) => self.pointer(text, link).unwrap_or(Target::Missing),
            Some(By::Bigip | By::Cm | By::Link | By::Path) => device(),
            None => self.name(text, link).unwrap_or_else(|| {
                if link.kinds.is_empty() {
                    Target::Missing
                } else {
                    device()
                }
            }),
        }
    }
}

impl Schema {
    /// Each link of a document, in the order of the document.
    #[must_use]
    pub fn links(&self, document: &Value) -> Vec<Link> {
        self.links_as(&self.root, document)
    }

    /// The same for a document of another type, such as [`Schema::root_of`].
    #[must_use]
    pub fn links_as(&self, root: &Shape, document: &Value) -> Vec<Link> {
        self.walk(root, document).links
    }

    /// Each native object of a document. The types and the links of its
    /// properties are those of its kind.
    #[must_use]
    pub fn natives(&self, document: &Value) -> Vec<Native> {
        self.walk(&self.root, document).natives
    }

    /// The JSON pointer of each value that the types mark as a secret.
    #[must_use]
    pub fn secrets(&self, document: &Value) -> Vec<String> {
        self.walk(&self.root, document).secrets
    }

    fn walk(&self, root: &Shape, document: &Value) -> Found {
        let mut found = Found::default();
        let mut place = Place {
            root: document,
            rules: &self.names,
            names: Vec::new(),
        };
        self.follow(root, document, &mut place, &mut found);
        found
    }

    fn follow(&self, shape: &Shape, value: &Value, place: &mut Place<'_>, found: &mut Found) {
        if shape.secret {
            let path = place.path();
            // Each alternative of a choice can have the mark too.
            if found.secrets.last() != Some(&path) {
                found.secrets.push(path);
            }
        }
        if let Some(link) = &shape.link {
            let number;
            let (name, by) = match value {
                Value::Object(map) => {
                    let Some((name, by, text)) = link.by.iter().find_map(|by| {
                        let name = by.property()?;
                        Some((name, *by, map.get(name)?.as_str()?))
                    }) else {
                        return;
                    };
                    place.names.push(name.to_owned());
                    (text, Some(by))
                }
                Value::String(text) => (text.as_str(), link.by.first().copied()),
                // The interface `1.1` can be a number in the document.
                Value::Number(name) if self.coerces => {
                    number = name.to_string();
                    (number.as_str(), link.by.first().copied())
                }
                _ => return,
            };
            found.links.push(Link {
                path: place.path(),
                name: name.to_owned(),
                target: place.target(by, name, link),
            });
            if value.is_object() {
                place.names.pop();
            }
            return;
        }
        let mut enter = |shape: &Shape, name: String, value: &Value| {
            place.names.push(name);
            self.follow(shape, value, place, found);
            place.names.pop();
        };
        match (shape.sort, value) {
            (Type::Choice, _) => {
                if let Some(shape) = self.chosen(shape.of.shapes(), value) {
                    self.follow(shape, value, place, found);
                }
            }
            (Type::List, Value::Array(values)) => {
                for (at, value) in values.iter().enumerate() {
                    for each in shape.of.shapes() {
                        enter(each, at.to_string(), value);
                    }
                }
            }
            (Type::Map, Value::Object(map)) => {
                for (name, value) in map {
                    for each in shape.of.shapes() {
                        enter(each, name.clone(), value);
                    }
                }
            }
            (Type::Block, Value::Object(map)) => {
                let blocks = self.blocks(shape, map);
                for (name, value) in map {
                    let others = blocks.iter().find_map(|block| block.others.as_deref());
                    if let Some(shape) = property(&blocks, name).or(others) {
                        let kind = shape.native.as_ref().and_then(|by| map.get(by)?.as_str());
                        place.names.push(name.clone());
                        match kind {
                            Some(kind) => found.natives.push(Native {
                                path: place.path(),
                                kind: kind.trim_start_matches("tm:").replace(':', "/"),
                            }),
                            None => self.follow(shape, value, place, found),
                        }
                        place.names.pop();
                    }
                }
            }
            _ => {}
        }
    }
}

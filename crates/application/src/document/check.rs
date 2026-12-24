// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The check of a document. A finding never has a value of the document.

use std::fmt;
use std::net::IpAddr;

use serde::Serialize;
use serde_json::{Map, Value};

use super::{Schema, Shape, Type};

/// Whether a finding stops a deployment.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// The document can be correct for another version of the engine.
    Warning,
    /// The value has another type than the property.
    Error,
}

/// What the document does not follow.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "rule", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Rule {
    /// The value has none of these types.
    Type { expected: Vec<String> },
    /// The types do not have the property.
    UnknownProperty,
    /// The types do not have the class or the variant.
    UnknownClass { property: String },
    /// The property is necessary and is not there.
    Missing { property: String },
    /// The word is not one of the words that the source gives.
    UnknownWord,
    /// The number or the length is not in the limits.
    Limit,
    /// Only the engine sets the property.
    ReadOnly,
}

/// One place in a document that does not follow the types.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Finding {
    /// The JSON pointer of the value.
    pub path: String,
    #[serde(flatten)]
    pub rule: Rule,
}

impl Finding {
    /// Only a wrong type is an error.
    #[must_use]
    pub const fn level(&self) -> Level {
        match self.rule {
            Rule::Type { .. } => Level::Error,
            _ => Level::Warning,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = if self.path.is_empty() {
            "the document"
        } else {
            &self.path
        };
        match &self.rule {
            Rule::Type { expected } => {
                write!(formatter, "{path}: expected {}", expected.join(" or "))
            }
            Rule::UnknownProperty => write!(formatter, "{path}: the property is not known"),
            Rule::UnknownClass { property } => {
                write!(formatter, "{path}: the word in {property} is not known")
            }
            Rule::Missing { property } => write!(formatter, "{path}: {property} is missing"),
            Rule::UnknownWord => write!(formatter, "{path}: the word is not known"),
            Rule::Limit => write!(formatter, "{path}: the value is not in the limits"),
            Rule::ReadOnly => write!(formatter, "{path}: only the engine sets the property"),
        }
    }
}

/// Adds one name to a JSON pointer.
pub(super) fn join(path: &str, name: &str) -> String {
    format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"))
}

impl Schema {
    /// Compares a document with the types. The findings are in the order of
    /// the document, and none of them has a value of the document.
    #[must_use]
    pub fn check(&self, document: &Value) -> Vec<Finding> {
        self.check_as(&self.root, document)
    }

    /// The same for a document of another type, such as [`Schema::root_of`].
    #[must_use]
    pub fn check_as(&self, root: &Shape, document: &Value) -> Vec<Finding> {
        let mut found = Vec::new();
        self.value(root, document, "", &mut found);
        found
    }

    pub(crate) fn value(&self, shape: &Shape, value: &Value, path: &str, found: &mut Vec<Finding>) {
        let at = |rule| Finding {
            path: path.to_owned(),
            rule,
        };
        if shape.read_only {
            found.push(at(Rule::ReadOnly));
        }
        match (shape.sort, value) {
            (Type::Any, _) | (Type::Nothing, Value::Null) | (Type::Flag, Value::Bool(_)) => {}
            (Type::Choice, _) => self.choice(shape, value, path, found),
            (Type::Block, Value::Object(map)) if shape.link.is_some() => {
                let link = shape.link.iter().flat_map(|link| &link.by);
                let named: Vec<&str> = link.filter_map(|by| by.property()).collect();
                let (own, more): (Vec<_>, Vec<_>) = map
                    .iter()
                    .partition(|(name, _)| named.contains(&name.as_str()));
                for (name, value) in more {
                    let path = join(path, name);
                    match shape.properties.get(name) {
                        Some(shape) => self.value(shape, value, &path, found),
                        None => found.push(Finding {
                            path,
                            rule: Rule::UnknownProperty,
                        }),
                    }
                }
                if !matches!(own[..], [(_, Value::String(_))]) {
                    let expected = named.iter().map(|name| format!("a block with {name}"));
                    found.push(at(Rule::Type {
                        expected: expected.collect(),
                    }));
                }
            }
            // The catalogue of the native kinds has the types of these properties.
            (Type::Block, Value::Object(_)) if shape.native.is_some() => {}
            (Type::Block, Value::Object(map)) => self.block(shape, map, path, found),
            (Type::Map, Value::Object(map)) => {
                for (name, value) in map {
                    for each in shape.of.shapes() {
                        self.value(each, value, &join(path, name), found);
                    }
                }
            }
            (Type::List, Value::Array(values)) => {
                for (at, value) in values.iter().enumerate() {
                    for each in shape.of.shapes() {
                        self.value(each, value, &join(path, &at.to_string()), found);
                    }
                }
            }
            (Type::Integer | Type::Number, Value::Number(number)) => {
                if shape.sort == Type::Integer && number.as_f64().is_some_and(|n| n.fract() != 0.0)
                {
                    found.push(at(wrong(shape)));
                } else if !in_limits(shape, number.as_f64()) {
                    found.push(at(Rule::Limit));
                }
            }
            // The engine takes the value from another place of the document.
            (_, Value::String(text)) if self.names.pointer && text.starts_with('/') => {}
            (sort, Value::String(text)) if is_text(sort) => {
                if let Some(rule) = text_rule(shape, text) {
                    found.push(at(rule));
                }
            }
            (Type::Integer | Type::Number | Type::Flag, Value::String(text))
                if self.coerces && coerced(shape.sort, text) => {}
            (sort, Value::Number(_) | Value::Bool(_)) if self.coerces && is_text(sort) => {}
            _ => found.push(at(wrong(shape))),
        }
    }

    /// The alternatives that the value can mean: those with its constants, such
    /// as its `class`, or else all of them.
    fn meant<'a>(
        &self,
        shapes: impl IntoIterator<Item = &'a Shape>,
        value: &Value,
    ) -> Vec<&'a Shape> {
        let all: Vec<&Shape> = shapes.into_iter().collect();
        let mut own = all.clone();
        own.retain(|shape| self.has_constants(shape, value) == Some(true));
        if own.is_empty() { all } else { own }
    }

    /// The alternative that the value fits best.
    pub(super) fn chosen<'a>(
        &self,
        shapes: impl IntoIterator<Item = &'a Shape>,
        value: &Value,
    ) -> Option<&'a Shape> {
        let errors = |shape: &&Shape| {
            let mut own = Vec::new();
            self.value(shape, value, "", &mut own);
            let errors = own.iter().filter(|one| one.level() == Level::Error);
            let whole = errors.clone().any(|one| one.path.is_empty());
            (whole, errors.count(), own.len())
        };
        self.meant(shapes, value).into_iter().min_by_key(errors)
    }

    /// The alternative with no error, or the block when only that can be meant.
    fn choice(&self, shape: &Shape, value: &Value, path: &str, found: &mut Vec<Finding>) {
        let mut best: Option<Vec<Finding>> = None;
        let mut blocks = Vec::new();
        for each in self.meant(shape.of.shapes(), value) {
            let mut own = Vec::new();
            self.value(each, value, path, &mut own);
            if own.iter().all(|one| one.level() == Level::Warning) {
                if best.as_ref().is_none_or(|best| own.len() < best.len()) {
                    best = Some(own);
                }
            } else if own.iter().all(|one| one.path != path) {
                blocks.push(own);
            }
        }
        if let Some(best) = best {
            found.extend(best);
        } else if blocks.len() == 1 {
            found.extend(blocks.remove(0));
        } else {
            found.push(Finding {
                path: path.to_owned(),
                rule: wrong(shape),
            });
        }
    }

    /// Whether the value has each constant of a block, such as its `class`. A
    /// type without a constant that the value has gives nothing.
    fn has_constants(&self, shape: &Shape, value: &Value) -> Option<bool> {
        let map = value.as_object()?;
        let blocks = self.blocks(shape, map);
        let properties = blocks.iter().flat_map(|block| &block.properties);
        properties
            .filter_map(|(name, one)| Some(one.constant.as_ref()? == map.get(name)?))
            .reduce(|all, one| all && one)
    }

    fn block(&self, shape: &Shape, map: &Map<String, Value>, path: &str, found: &mut Vec<Finding>) {
        let blocks = self.blocks(shape, map);
        if blocks.is_empty() {
            let property = shape.by.clone().unwrap_or_default();
            let rule = if map.contains_key(&property) {
                Rule::UnknownClass { property }
            } else {
                Rule::Missing { property }
            };
            found.push(Finding {
                path: path.to_owned(),
                rule,
            });
            return;
        }
        for (name, value) in map {
            let known = property(&blocks, name);
            let others = blocks.iter().find_map(|block| block.others.as_deref());
            let hidden = others
                .filter(|_| known.is_none())
                .and_then(|others| self.class_of(others, value.as_object()?))
                .is_some_and(|class| self.classes[class].secret_name);
            let path = join(path, if hidden { "*" } else { name });
            if let Some(shape) = known.or(others) {
                self.value(shape, value, &path, found);
            } else {
                found.push(Finding {
                    path,
                    rule: Rule::UnknownProperty,
                });
            }
        }
        for block in &blocks {
            for name in &block.required {
                let old = block.aliases.get(name);
                // The engine adds a default before it looks for the property.
                let known = property(&blocks, name);
                if known.is_none_or(|known| known.default.is_none())
                    && !map.contains_key(name)
                    && !old.is_some_and(|old| map.contains_key(old))
                {
                    found.push(Finding {
                        path: path.to_owned(),
                        rule: Rule::Missing {
                            property: name.clone(),
                        },
                    });
                }
            }
        }
    }
}

/// The type of a property, by its name or its older name. The type of a variant
/// goes before the one of the block, except when it has no form.
#[must_use]
pub fn property<'a>(blocks: &[&'a Shape], name: &str) -> Option<&'a Shape> {
    let known = blocks.iter().rev().filter_map(|block| {
        let old = block.aliases.iter().find(|(_, old)| *old == name);
        block.properties.get(old.map_or(name, |(new, _)| new))
    });
    let free = |shape: &&Shape| match shape.sort {
        Type::Any => true,
        Type::Map => shape.of.shapes().iter().all(|one| one.sort == Type::Any),
        _ => false,
    };
    known
        .clone()
        .find(|shape| !free(shape))
        .or_else(|| known.clone().next())
}

fn wrong(shape: &Shape) -> Rule {
    let mut expected: Vec<String> = match shape.sort {
        Type::Choice => shape
            .of
            .shapes()
            .iter()
            .map(|one| one.sort.to_string())
            .collect(),
        sort => vec![sort.to_string()],
    };
    expected.dedup();
    Rule::Type { expected }
}

pub(super) const fn is_text(sort: Type) -> bool {
    matches!(
        sort,
        Type::Text
            | Type::Word
            | Type::Address
            | Type::Host
            | Type::Hostname
            | Type::Url
            | Type::Email
            | Type::Time
            | Type::Base64
    )
}

pub(super) fn coerced(sort: Type, text: &str) -> bool {
    match sort {
        Type::Flag => matches!(text, "true" | "false"),
        Type::Integer => text.parse::<i64>().is_ok(),
        _ => text.parse::<f64>().is_ok(),
    }
}

fn in_limits(shape: &Shape, number: Option<f64>) -> bool {
    let limit =
        |number: &Option<serde_json::Number>| number.as_ref().and_then(serde_json::Number::as_f64);
    number.is_none_or(|number| {
        limit(&shape.minimum).is_none_or(|minimum| number >= minimum)
            && limit(&shape.maximum).is_none_or(|maximum| number <= maximum)
    })
}

fn text_rule(shape: &Shape, text: &str) -> Option<Rule> {
    let length = text.chars().count();
    if shape.min_length.is_some_and(|least| length < least)
        || shape.max_length.is_some_and(|most| length > most)
    {
        return Some(Rule::Limit);
    }
    match shape.sort {
        Type::Word if shape.closed => {
            (!shape.words.iter().any(|word| word == text)).then_some(Rule::UnknownWord)
        }
        // An empty text and a pointer are not addresses, and the engine takes them.
        Type::Address if !text.is_empty() && !shape.pointer => {
            (!is_address(text)).then(|| wrong(shape))
        }
        _ => None,
    }
}

/// An address, with a route domain and a prefix or a mask if they are there.
fn is_address(text: &str) -> bool {
    let (address, prefix) = text
        .split_once('/')
        .map_or((text, None), |(a, p)| (a, Some(p)));
    let (address, domain) = address
        .split_once('%')
        .map_or((address, None), |(a, d)| (a, Some(d)));
    let Ok(address) = address.parse::<IpAddr>() else {
        return false;
    };
    let most = if address.is_ipv4() { 32 } else { 128 };
    domain.is_none_or(|domain| domain.parse::<u16>().is_ok())
        && prefix.is_none_or(|prefix| {
            prefix.parse::<u8>().is_ok_and(|bits| bits <= most) || prefix.parse::<IpAddr>().is_ok()
        })
}

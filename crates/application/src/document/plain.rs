// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A value in the form of its types.

use serde_json::{Map, Value};

use super::check::{coerced, is_text, property};
use super::{Schema, Shape, Type};

/// A pointer can lead to another one. More steps than this are a circle.
const STEPS: usize = 8;

impl Schema {
    /// Writes the words that the Rust types leave out, such as the class of a
    /// block that can have no other class.
    pub(crate) fn fill(&self, shape: &Shape, value: &mut Value) {
        self.complete(shape, value, false);
    }

    fn complete(&self, shape: &Shape, value: &mut Value, reading: bool) {
        match (shape.sort, value) {
            (Type::Choice, value) => {
                if let Some(shape) = self.chosen(shape.of.shapes(), value) {
                    if let (true, Value::Object(map)) = (reading, &mut *value) {
                        // The word tells the Rust types which block this is.
                        for block in self.blocks(shape, map) {
                            add(block, map, |_, one| one.closed && one.words.len() == 1);
                        }
                    }
                    self.complete(shape, value, reading);
                }
            }
            (Type::List, Value::Array(values)) => {
                for (value, shape) in values.iter_mut().zip(shape.of.shapes().iter().cycle()) {
                    self.complete(shape, value, reading);
                }
            }
            (Type::Map, Value::Object(map)) => {
                for (value, shape) in map.values_mut().zip(shape.of.shapes().iter().cycle()) {
                    self.complete(shape, value, reading);
                }
            }
            (Type::Block, Value::Object(map)) => self.complete_block(shape, map, reading),
            _ => {}
        }
    }

    fn complete_block(&self, shape: &Shape, map: &mut Map<String, Value>, reading: bool) {
        for block in self.blocks(shape, map) {
            if reading {
                for (new, old) in &block.aliases {
                    if !map.contains_key(new)
                        && let Some(value) = map.remove(old)
                    {
                        map.insert(new.clone(), value);
                    }
                }
                if let Some(by) = block.variants.as_ref().map(|variants| &variants.by) {
                    add(block, map, |name, one| {
                        name == by && one.sort == Type::Word && one.default.is_some()
                    });
                }
            }
            add(block, map, |name, one| {
                let necessary = name == "class" || block.required.iter().any(|own| own == name);
                necessary && (one.constant.is_some() || one.closed && one.words.len() == 1)
            });
        }
        let blocks = self.blocks(shape, map);
        let others = blocks.iter().find_map(|block| block.others.as_deref());
        for (name, value) in map.iter_mut() {
            if let Some(shape) = property(&blocks, name).or(others) {
                self.complete(shape, value, reading);
            }
        }
    }

    /// The value in the form that the Rust types read.
    pub(crate) fn readable(&self, shape: &Shape, value: &Value, root: &Value) -> Value {
        let mut value = self.plain(shape, value, root);
        self.complete(shape, &mut value, true);
        value
    }

    /// The value with each pointer to a number, a flag or a text followed, and
    /// with a number or a flag in place of its text. `root` is the declaration.
    fn plain(&self, shape: &Shape, value: &Value, root: &Value) -> Value {
        let value = self.led_to(value, root);
        match (shape.sort, value) {
            (Type::Choice, _) => match self.chosen(shape.of.shapes(), value) {
                Some(shape) => self.plain(shape, value, root),
                None => value.clone(),
            },
            (Type::List, Value::Array(values)) => {
                let each = shape.of.shapes().first();
                let one = |value| each.map_or(Value::clone(value), |s| self.plain(s, value, root));
                Value::Array(values.iter().map(one).collect())
            }
            (Type::Map, Value::Object(map)) => {
                let each = shape.of.shapes().first();
                let one = |value| each.map_or(Value::clone(value), |s| self.plain(s, value, root));
                let entries = map.iter().map(|(name, value)| (name.clone(), one(value)));
                Value::Object(entries.collect())
            }
            (Type::Block, Value::Object(map)) => {
                let blocks = self.blocks(shape, map);
                // An empty text is no address.
                let given = map.iter().filter(|(name, value)| {
                    let shape = property(&blocks, name);
                    *value != "" || shape.is_none_or(|shape| shape.sort != Type::Address)
                });
                let entries = given.map(|(name, value)| {
                    let others = blocks.iter().find_map(|block| block.others.as_deref());
                    let value = match property(&blocks, name).or(others) {
                        Some(shape) => self.plain(shape, value, root),
                        None => value.clone(),
                    };
                    (name.clone(), value)
                });
                Value::Object(entries.collect())
            }
            (Type::Integer | Type::Number | Type::Flag, Value::String(text))
                if self.coerces && coerced(shape.sort, text) =>
            {
                serde_json::from_str(text).unwrap_or_else(|_| value.clone())
            }
            (sort, Value::Number(_) | Value::Bool(_)) if self.coerces && is_text(sort) => {
                Value::String(value.to_string())
            }
            _ => value.clone(),
        }
    }

    fn led_to<'a>(&self, value: &'a Value, root: &'a Value) -> &'a Value {
        let mut value = value;
        for _ in 0..STEPS {
            let text = value.as_str().filter(|text| text.starts_with('/'));
            let next = text
                .filter(|_| self.names.pointer)
                .and_then(|text| root.pointer(text));
            match next {
                // A pointer to an object is the name of that object.
                Some(next) if !next.is_object() && !next.is_array() => value = next,
                _ => break,
            }
        }
        value
    }
}

/// Adds each property that has one word or a default, and that is not there.
fn add(block: &Shape, map: &mut Map<String, Value>, wanted: impl Fn(&str, &Shape) -> bool) {
    for (name, one) in &block.properties {
        if !map.contains_key(name) && wanted(name, one) {
            let word = || one.words.first().map(|word| word.as_str().into());
            let value = one.constant.clone().or_else(|| one.default.clone());
            if let Some(value) = value.or_else(word) {
                map.insert(name.clone(), value);
            }
        }
    }
}

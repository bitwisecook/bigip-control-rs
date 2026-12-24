// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A value in the form of its types.

use serde_json::Value;

use super::check::{coerced, is_text, property};
use super::{Schema, Shape, Type};

/// A pointer can lead to another one. More steps than this are a circle.
const STEPS: usize = 8;

impl Schema {
    /// The value with each pointer to a number, a flag or a text followed, and
    /// with a number or a flag in place of its text. `root` is the declaration.
    pub(crate) fn plain(&self, shape: &Shape, value: &Value, root: &Value) -> Value {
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
                let entries = map.iter().map(|(name, value)| {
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

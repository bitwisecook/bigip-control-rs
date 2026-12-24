// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The class of each block in a document.

use std::collections::HashMap;
use std::ptr;

use serde::Serialize;
use serde_json::Value;

use super::check::{join, property};
use super::{Schema, Shape, Type};

/// One block of a document. A link to an object is not a block.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Block {
    /// The JSON pointer of the block.
    pub path: String,
    /// The ID of its class: a name of [`Schema::classes`], or the place of a
    /// block without a name, such as `SelfIp.peers`. A word after `:` selects a
    /// variant, as in `License:regKey`.
    pub class: String,
}

/// The ID of each block of the types.
type Ids = HashMap<*const Shape, String>;

impl Schema {
    /// The ID of the class of each block that has properties of its own. An
    /// entry of a list or a map has the ID of the property that holds it.
    pub(super) fn ids(&self) -> Ids {
        fn walk(shape: &Shape, id: &str, ids: &mut Ids) {
            if shape.sort == Type::Block && shape.class.is_none() && shape.by.is_none() {
                ids.insert(ptr::from_ref(shape), id.to_owned());
            }
            for (name, one) in &shape.properties {
                walk(one, &format!("{id}.{name}"), ids);
            }
            if let Some(others) = &shape.others {
                walk(others, &format!("{id}.*"), ids);
            }
            for one in shape.of.shapes() {
                walk(one, id, ids);
            }
            for (word, one) in shape.variants.iter().flat_map(|variants| &variants.of) {
                walk(one, &format!("{id}:{word}"), ids);
            }
        }
        let mut ids = Ids::new();
        for (name, class) in &self.classes {
            walk(class, name, &mut ids);
        }
        walk(&self.root, &self.document, &mut ids);
        ids
    }

    /// Each block of a document with its class, in the order of the document.
    /// A block whose class is not known is not in the list.
    #[must_use]
    pub fn outline(&self, document: &Value) -> Vec<Block> {
        self.outline_as(&self.root, document)
    }

    /// The same for a document of another type, such as [`Schema::root_of`].
    #[must_use]
    pub fn outline_as(&self, root: &Shape, document: &Value) -> Vec<Block> {
        let mut found = Vec::new();
        self.visit(root, document, "", &self.ids(), &mut found);
        found
    }

    fn visit(&self, shape: &Shape, value: &Value, path: &str, ids: &Ids, found: &mut Vec<Block>) {
        if shape.link.is_some() || shape.native.is_some() {
            return;
        }
        match (shape.sort, value) {
            (Type::Choice, _) => {
                if let Some(shape) = self.chosen(shape.of.shapes(), value) {
                    self.visit(shape, value, path, ids, found);
                }
            }
            (Type::List, Value::Array(values)) => {
                for (at, value) in values.iter().enumerate() {
                    for each in shape.of.shapes() {
                        self.visit(each, value, &join(path, &at.to_string()), ids, found);
                    }
                }
            }
            (Type::Map, Value::Object(map)) => {
                for (name, value) in map {
                    for each in shape.of.shapes() {
                        self.visit(each, value, &join(path, name), ids, found);
                    }
                }
            }
            (Type::Block, Value::Object(map)) => {
                let blocks = self.blocks(shape, map);
                let Some(first) = blocks.first() else { return };
                let mut class = ids[&ptr::from_ref(*first)].clone();
                // Each word selects a variant of the class with the words before it.
                let mut chosen = Vec::new();
                for block in &blocks {
                    let Some(variants) = &block.variants else {
                        continue;
                    };
                    if chosen.contains(&&variants.by) {
                        continue;
                    }
                    if let Some(word) = Self::word(&blocks, &variants.by, map)
                        && variants.of.contains_key(word)
                    {
                        class = format!("{class}:{word}");
                        chosen.push(&variants.by);
                    }
                }
                found.push(Block {
                    path: path.to_owned(),
                    class,
                });
                let others = blocks.iter().find_map(|block| block.others.as_deref());
                for (name, value) in map {
                    if let Some(shape) = property(&blocks, name).or(others) {
                        self.visit(shape, value, &join(path, name), ids, found);
                    }
                }
            }
            _ => {}
        }
    }
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What the typed documents of all engines have in common.

use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{Finding, Level, Schema};

/// A document, or an object of it, does not follow the types. The text has
/// paths and rules, and never a value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Invalid {
    /// The name of the document, such as `DO declaration`.
    pub document: &'static str,
    /// What does not follow the types. This can be empty for an object with a
    /// value that is correct for the engine but that Rust cannot hold.
    pub findings: Vec<Finding>,
}

impl fmt::Display for Invalid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the {} does not follow its types", self.document)?;
        for (at, finding) in self.findings.iter().enumerate() {
            let sign = if at == 0 { ": " } else { "; " };
            write!(formatter, "{sign}{finding}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Invalid {}

/// The types of an engine, with the name of its document.
#[derive(Clone, Copy)]
pub(crate) struct Typed {
    pub schema: &'static Schema,
    pub document: &'static str,
}

impl Typed {
    pub(crate) const fn invalid(self, findings: Vec<Finding>) -> Invalid {
        Invalid {
            document: self.document,
            findings,
        }
    }

    /// Reads a value as its class. The error of serde can show a value, so the
    /// check gives the reason in its place.
    pub(crate) fn read<T: DeserializeOwned>(
        self,
        value: &Value,
        path: &str,
        class: &str,
        root: &Value,
    ) -> Result<T, Invalid> {
        let Some(shape) = self.schema.classes.get(class) else {
            return Err(self.invalid(vec![]));
        };
        let plain = self.schema.readable(shape, value, root);
        serde_json::from_value(plain).map_err(|_| {
            let mut findings = Vec::new();
            self.schema.value(shape, value, path, &mut findings);
            findings.retain(|finding| finding.level() == Level::Error);
            self.invalid(findings)
        })
    }

    /// Writes a block as its class, with each word that the types leave out.
    pub(crate) fn write(self, block: &impl Serialize, class: &str) -> Value {
        let mut value =
            serde_json::to_value(block).expect("the types of a document have a form in JSON");
        if let Some(shape) = self.schema.classes.get(class) {
            self.schema.fill(shape, &mut value);
        }
        value
    }

    /// Writes an object with its class, as an entry of a block of `holder`.
    pub(crate) fn write_object(self, object: &impl Serialize, holder: &str) -> Value {
        let mut value =
            serde_json::to_value(object).expect("the types of a document have a form in JSON");
        if let Some(shape) = &self.schema.classes[holder].others {
            self.schema.fill(shape, &mut value);
        }
        value
    }

    /// Writes the properties of a block over those of a document. A property
    /// that the block leaves out goes away, if the types know it.
    pub(crate) fn merge(
        self,
        document: &mut Value,
        block: &impl Serialize,
        class: &str,
        kept: &[&str],
    ) {
        let known = &self.schema.classes[class].properties;
        let Value::Object(map) = document else {
            return;
        };
        map.retain(|name, _| kept.contains(&name.as_str()) || !known.contains_key(name));
        if let Value::Object(own) = self.write(block, class) {
            map.extend(own);
        }
    }
}

/// A name as a part of a JSON pointer.
pub(crate) fn escaped(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// The name that a part of a JSON pointer has.
pub(crate) fn unescaped(part: &str) -> String {
    part.replace("~1", "/").replace("~0", "~")
}

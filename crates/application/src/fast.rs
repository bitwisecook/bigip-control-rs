// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The requests, the replies and the settings of FAST, with the parameters of
//! each template that F5 supplies.
//!
//! ```
//! use bigip_application::fast::{
//!     Document, FastApplicationDefinition, FastApplicationDefinitionName, SimpleTcpParameters,
//! };
//!
//! let parameters = SimpleTcpParameters::new(
//!     "web", vec!["192.0.2.10".into()], 80, "shop", "198.51.100.10", 80,
//! );
//! let template = FastApplicationDefinitionName::ExamplesSimpleTcp(parameters);
//! let request = FastApplicationDefinition::new(template).to_json();
//! assert_eq!(request["name"], "examples/simple_tcp");
//! assert_eq!(request["parameters"]["virtual_port"], 80);
//! ```

#[expect(
    clippy::too_many_lines,
    clippy::struct_excessive_bools,
    reason = "a template has as many parameters and flags as F5 gives it"
)]
mod classes;
pub mod deployment;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::document::typed::Typed;
use crate::document::{Finding, Level, Schema};

pub use crate::document::{Address, Hidden, Invalid, Secret};
pub use classes::*;

/// A document of FAST, or a part of one.
pub trait Document: Serialize + DeserializeOwned {
    /// The name in the API of FAST, or of the template.
    const NAME: &'static str;

    /// Reads the document from JSON.
    ///
    /// # Errors
    /// A known property has a wrong type, or these types cannot hold a value.
    fn from_json(document: &Value) -> Result<Self, Invalid> {
        let mut findings = Self::findings(document);
        findings.retain(|finding| finding.level() == Level::Error);
        if findings.is_empty() {
            engine().read(document, "", Self::NAME, document)
        } else {
            Err(engine().invalid(findings))
        }
    }

    /// The document that FAST takes. It can have secrets.
    fn to_json(&self) -> Value {
        engine().write(self, Self::NAME)
    }

    /// What the types do not know in this JSON, what they find missing, and each
    /// known property with a wrong type.
    #[must_use]
    fn findings(document: &Value) -> Vec<Finding> {
        let mut findings = Vec::new();
        let schema = Schema::fast();
        schema.value(&schema.classes[Self::NAME], document, "", &mut findings);
        findings
    }
}

fn engine() -> Typed {
    Typed {
        schema: Schema::fast(),
        document: "FAST document",
    }
}

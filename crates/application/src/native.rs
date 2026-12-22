// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The concrete, placed form of a native application document.

mod compile;
mod dimensions;
mod packs;

use std::collections::BTreeMap;
use std::fmt;

use bigip_call::{Class, Problem};
use bigip_object::{ObjectRef, Schema};
use bigip_planner::Edit;
use serde::Deserialize;
use serde_json::Value as Json;

pub use packs::{Origin, Pack, Packs};

/// A native workload document with explicitly named components.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    version: u32,
    application: String,
    owner: String,
    /// The version of each pack whose composite kinds the components use.
    #[serde(default)]
    packs: BTreeMap<String, u32>,
    #[serde(default)]
    dimensions: BTreeMap<String, Dimension>,
    components: BTreeMap<String, Component>,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("version", &self.version)
            .field("application", &self.application)
            .field("owner", &self.owner)
            .field("packs", &self.packs)
            .field("dimensions", &self.dimensions.keys().collect::<Vec<_>>())
            .field("components", &self.components.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Clone, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Dimension {
    Literal {
        values: Vec<String>,
    },
    Derived {
        from: DimensionSource,
        /// The inventory label with the values. The default is the name of
        /// the dimension.
        label: Option<String>,
    },
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
enum DimensionSource {
    /// The `site` label of each selected unit.
    Placement,
    /// Another label that the inventory gives each selected unit.
    Inventory,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    kind: String,
    role: Option<String>,
    name: Option<String>,
    /// A boolean parameter of the composite kind that has this component.
    when: Option<String>,
    #[serde(default)]
    for_each: Vec<String>,
    #[serde(default)]
    management: Management,
    #[serde(default)]
    spec: BTreeMap<String, Json>,
    #[serde(default)]
    uses: BTreeMap<String, References>,
    #[serde(skip)]
    origin: Option<Origin>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Management {
    #[default]
    Managed,
    Borrowed,
    ObserveOnly,
    StaticReference,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum References {
    One(String),
    Many(Vec<String>),
}

impl References {
    fn names(&self) -> &[String] {
        match self {
            Self::One(name) => std::slice::from_ref(name),
            Self::Many(names) => names,
        }
    }
}

/// The role bindings chosen by the estate or by the caller.
pub type Placement = BTreeMap<String, String>;

/// Selected targets for each workload role, in placement order.
pub type SitePlacement = BTreeMap<String, Vec<SiteTarget>>;

/// One selected unit resolved to a workload authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteTarget {
    /// The authority that may write the unit's configuration.
    pub authority: String,
    /// The inventory labels of the selected unit, such as its site.
    pub labels: BTreeMap<String, String>,
}

/// A component's resolved position and its dependencies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    /// The component instance identifier, including any dimension bindings.
    pub component: String,
    /// The role that resolved to this authority, when specified.
    pub role: Option<String>,
    /// The native object key on the authority.
    pub key: ObjectRef,
    /// Whether this application writes the resource.
    pub managed: bool,
    /// The provider instance identifiers after dimension alignment.
    pub requires: Vec<String>,
    /// The composite kind that produced the component, if one did.
    pub origin: Option<Origin>,
}

/// The ordered resources and semantic edits of one authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workload {
    application: String,
    owner: String,
    authority: String,
    resources: Vec<Resource>,
    dimensions: BTreeMap<String, dimensions::Bindings>,
    edits: Vec<Edit>,
}

impl Workload {
    /// The application identifier.
    #[must_use]
    pub fn application(&self) -> &str {
        &self.application
    }

    /// The owner identity checked by the device transaction.
    #[must_use]
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// The authority selected by placement.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// Resources in dependency order. The transaction reads these before applying.
    #[must_use]
    pub fn resources(&self) -> &[Resource] {
        &self.resources
    }

    /// Dimension values bound to a resource's component instance identifier.
    #[must_use]
    pub fn dimensions(&self, component: &str) -> Option<&BTreeMap<String, String>> {
        self.dimensions.get(component)
    }

    /// Edits for the checked planner, including read-only dependencies.
    #[must_use]
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }
}

impl Document {
    /// Reads a versioned native application document in YAML or JSON.
    ///
    /// # Errors
    /// The input is malformed or uses an unsupported element of the document.
    pub fn parse(text: &str) -> Result<Self, Problem> {
        serde_yaml_ng::from_str(text).map_err(|error| {
            let location = error.location().map_or_else(String::new, |location| {
                format!(" at line {}, column {}", location.line(), location.column())
            });
            invalid(format!("invalid native workload document{location}"))
        })
    }

    /// The application identifier used to match a reviewed estate placement.
    #[must_use]
    pub fn application(&self) -> &str {
        &self.application
    }

    /// The specified roles of the components, in component order.
    pub fn roles(&self) -> impl Iterator<Item = &str> {
        self.components
            .values()
            .filter_map(|component| component.role.as_deref())
    }

    /// Resolves catalogue fields and references, and compiles the resources
    /// of the document into a checked device transaction's input.
    ///
    /// # Errors
    /// Placement, fields, references, dependencies or the version are invalid.
    pub fn compile(
        &self,
        schema: &Schema,
        authority: &str,
        placement: &Placement,
    ) -> Result<Workload, Problem> {
        compile::compile(self, schema, authority, placement)
    }

    /// Compiles one checked workload per authority named by the document's role bindings.
    ///
    /// Roleless borrowed resources are resolved on each authority that references them.
    /// Catalogue links in the concrete form require both ends on the same authority.
    ///
    /// # Errors
    /// The document has invalid placement, native keys, fields or dependencies.
    pub fn compile_estate(
        &self,
        schema: &Schema,
        placement: &Placement,
    ) -> Result<BTreeMap<String, Workload>, Problem> {
        compile::compile_estate(self, schema, compile::PlacementInput::Explicit(placement))
    }

    /// Replaces each component of a composite kind with the components of its
    /// pack. A document without composite kinds does not change.
    ///
    /// # Errors
    /// A pack or its version is not supplied, a parameter is not valid, or the
    /// expansion is recursive or too large.
    pub fn expand(&self, packs: &Packs) -> Result<Self, Problem> {
        packs::expand(self, packs)
    }

    /// Compiles workloads using the selected units of each role.
    /// A derived dimension expands over the inventory labels of the role's units.
    ///
    /// # Errors
    /// The placement lacks a needed label or authority, is ambiguous, or the document is invalid.
    pub fn compile_sites(
        &self,
        schema: &Schema,
        placement: &SitePlacement,
    ) -> Result<BTreeMap<String, Workload>, Problem> {
        compile::compile_estate(self, schema, compile::PlacementInput::Sites(placement))
    }
}

fn reference(value: &Json) -> Option<&str> {
    expression(value, "ref")
}

/// The operand of a value such as `{dimension: site}`.
fn expression<'a>(value: &'a Json, operator: &str) -> Option<&'a str> {
    let map = value.as_object()?;
    if map.len() != 1 {
        return None;
    }
    map.get(operator)?.as_str()
}

fn invalid(message: impl Into<String>) -> Problem {
    Problem::new(Class::Invalid, "bigip.preview.path", message)
}

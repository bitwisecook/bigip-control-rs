// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The concrete, placed form of a native application document.

mod bridges;
mod compile;
mod dimensions;
mod facts;
mod inputs;
mod naming;
mod packs;
mod rules;
mod tables;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use bigip_call::{Class, Problem};
use bigip_object::{ObjectRef, Schema};
use bigip_planner::Edit;
use serde::Deserialize;
use serde_json::Value as Json;

pub use bridges::{Bridge, authority_order};
pub use facts::{
    BridgeFacts, ComponentFacts, EntryName, TableFacts, WordFacts, component, rule_words,
};
pub use naming::{
    NameBinding, NameFacts, NameMatch, NameRequest, NameSource, Names, NamingPolicy, ProposedName,
};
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
    #[serde(skip)]
    names: Names,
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
            .field("names", &self.names)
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
    activation: Option<ComponentActivation>,
    #[serde(default)]
    spec: BTreeMap<String, Json>,
    #[serde(default)]
    uses: BTreeMap<String, References>,
    document: Option<Content>,
    #[serde(default)]
    bridges: Vec<bridges::Declared>,
    #[serde(skip)]
    origin: Option<Origin>,
}

/// A content artefact, by the digest of its bytes.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    artifact: String,
    format: String,
    #[serde(skip)]
    text: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ComponentActivation {
    Draft,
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
    /// Another form, such as a rule of at least N monitors. It is kept so that
    /// the compiler can name the slot that has it.
    Other(serde::de::IgnoredAny),
}

impl References {
    fn names(&self) -> &[String] {
        match self {
            Self::One(name) => std::slice::from_ref(name),
            Self::Many(names) => names,
            Self::Other(_) => &[],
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
    /// The folder for the objects of the application on this unit.
    pub folder: Option<String>,
    /// Why no component can change the unit, such as `static`.
    pub read_only: Option<String>,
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
    /// The digest of the content artefact, such as `sha256:…`.
    pub artefact: Option<String>,
}

/// The ordered resources and semantic edits of one authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workload {
    application: String,
    owner: String,
    authority: String,
    resources: Vec<Resource>,
    dimensions: BTreeMap<String, dimensions::Bindings>,
    bridges: Vec<Bridge>,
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

    /// The objects between a component of this authority and a component that
    /// can be on another one. The plan requires each of them, and makes an
    /// absent one for a managed bridge.
    #[must_use]
    pub fn bridges(&self) -> &[Bridge] {
        &self.bridges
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

    /// Gives each component on an authority its name. A bound name stays, then
    /// an explicit name applies, and the policy names the rest. Expand the
    /// composite kinds first. This makes no write.
    ///
    /// # Errors
    /// No rule applies, a name is not valid or is outside its folder, two
    /// components get one name, an explicit name differs from the bound one, or
    /// a problem of the placement or of the policy.
    pub fn names(
        &self,
        schema: &Schema,
        placement: &SitePlacement,
        policy: &dyn NamingPolicy,
        facts: &NameFacts,
        bound: &Names,
    ) -> Result<Names, Problem> {
        naming::names(self, schema, placement, policy, facts, bound)
    }

    /// Uses names from [`Document::names`] for the components without an
    /// explicit name.
    #[must_use]
    pub fn with_names(&self, names: Names) -> Self {
        Self {
            names,
            ..self.clone()
        }
    }

    /// The digests of the content artefacts that the components name.
    pub fn artefacts(&self) -> impl Iterator<Item = &str> {
        self.components
            .values()
            .filter_map(|component| Some(component.document.as_ref()?.artifact.as_str()))
    }

    /// Gives each component the text of its content artefact. `verified` must
    /// return only text whose digest it checked.
    ///
    /// # Errors
    /// A digest is malformed, or a problem of `verified`.
    pub fn with_artefacts(
        &self,
        verified: impl Fn(&str) -> Result<String, Problem>,
    ) -> Result<Self, Problem> {
        inputs::with_artefacts(self, verified)
    }

    /// The names of the inputs that a host supplies later, in order.
    #[must_use]
    pub fn deferred(&self) -> BTreeSet<String> {
        inputs::deferred(self)
    }

    /// Gives deferred inputs their values. The other inputs stay deferred, and
    /// a transaction with one is refused before a write.
    ///
    /// # Errors
    /// An input that the document does not defer, or a value that is not text,
    /// a number or a boolean. The problem does not have the value.
    pub fn supply(&self, values: &BTreeMap<String, Json>) -> Result<Self, Problem> {
        inputs::supply(self, values)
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

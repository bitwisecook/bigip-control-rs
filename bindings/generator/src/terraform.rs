// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Terraform schema of each kind that the library can manage, from the
//! compiled catalogue.
//!
//! [`files`] renders it into a provider: one Go file of
//! `terraform-plugin-framework` schemas for each module, in
//! `internal/schema/`, and `zz_catalogue.go` with the digest of the
//! catalogue and the field of each attribute. The generator gives the files to
//! `gofmt`, so the target needs the Go tools. The runtime of the provider is
//! written by hand in the provider.
//!
//! - A kind that the library manages, and that is not a part of another kind,
//!   is a resource. Its schema version is the version of the kind.
//! - A field is an attribute. The device sets a field that is computed. A
//!   field with a default is optional and computed, with that default, as a
//!   resource manages all the fields of its schema. A field that only a
//!   replacement changes requires a replacement.
//! - A field of a part with a default is optional and computed, without that
//!   default. The plugin framework can put a default of a set entry in place of
//!   the configured value.
//! - A parts field is a nested block, a set with the key `name`. Terraform
//!   has no computed block, so a renderer gives a computed block as a
//!   computed nested attribute.
//! - A default that the type cannot hold is not in the schema. It is in
//!   [`Schema::unfit`].

use std::collections::BTreeSet;
use std::fmt::Write as _;

use bigip_control_generator::{Access, Field, Form, Interface, Kind, Shape};

use crate::hosts::{self, Scope};

/// The names that a Terraform resource keeps: the meta-arguments, and `id`
/// and `name`, which identify the object.
const RESERVED: &[&str] = &[
    "id",
    "name",
    "count",
    "depends_on",
    "for_each",
    "lifecycle",
    "provider",
    "provisioner",
    "connection",
    "timeouts",
];

/// The names that a nested block keeps: `name`, the key of the part.
const PART_RESERVED: &[&str] = &["name"];

/// The schema of the resources.
#[derive(Debug)]
pub(crate) struct Schema {
    /// The digest of the catalogue.
    pub(crate) digest: String,
    /// The resources, in the order of their kinds.
    pub(crate) resources: Vec<Resource>,
    /// The defaults that the type of the attribute cannot hold: the kind, the
    /// field and the default.
    pub(crate) unfit: Vec<(Box<str>, Box<str>, Box<str>)>,
}

/// The resource of one kind.
#[derive(Debug)]
pub(crate) struct Resource {
    /// The kind, such as `ltm/pool`.
    pub(crate) kind: Box<str>,
    /// The type name without the prefix of the provider, such as `ltm_pool`.
    pub(crate) name: String,
    /// The schema version: the version of the kind.
    pub(crate) version: u32,
    /// The description.
    pub(crate) description: String,
    /// The attributes and nested blocks.
    pub(crate) block: Block,
}

/// Attributes and nested blocks.
#[derive(Debug, Default)]
pub(crate) struct Block {
    /// The attributes, in the order of the fields.
    pub(crate) attributes: Vec<Attribute>,
    /// The nested blocks, in the order of the fields.
    pub(crate) blocks: Vec<NestedBlock>,
}

/// The type of an attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    /// `types.String`.
    String,
    /// `types.Int64`.
    Int64,
    /// `types.Bool`.
    Bool,
    /// A list of strings: the links of a field, in their order.
    StringList,
}

/// Whether the configuration gives an attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presence {
    /// The configuration must give it.
    Required,
    /// The configuration can give it, and null clears it.
    Optional,
    /// The configuration can give it, and the default applies when it does
    /// not.
    OptionalComputed,
    /// Only the provider sets it.
    Computed,
}

/// A default value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    /// A string.
    String(Box<str>),
    /// An integer.
    Int64(i64),
    /// True or false.
    Bool(bool),
    /// The words of a list.
    List(Vec<Box<str>>),
}

/// One attribute.
#[derive(Debug)]
pub(crate) struct Attribute {
    /// The name.
    pub(crate) name: String,
    /// The catalogue field, or `None` for the key of a part.
    pub(crate) field: Option<Box<str>>,
    /// The catalogue form of an attribute that has a field.
    pub(crate) form: Option<Form>,
    /// The type.
    pub(crate) ty: Type,
    /// Whether the configuration gives it.
    pub(crate) presence: Presence,
    /// A change replaces the object.
    pub(crate) requires_replace: bool,
    /// The default.
    pub(crate) default: Option<Value>,
    /// The description.
    pub(crate) description: String,
}

/// One nested block: the parts of a kind.
#[derive(Debug)]
pub(crate) struct NestedBlock {
    /// The name.
    pub(crate) name: String,
    /// The catalogue field.
    pub(crate) field: Box<str>,
    /// The part kind, such as `ltm/pool/members`.
    pub(crate) kind: Box<str>,
    /// Only the provider sets it: the device sets the field, or the library
    /// does not manage the part kind.
    pub(crate) computed: bool,
    /// The description.
    pub(crate) description: String,
    /// The attributes of each part, with the key `name` first.
    pub(crate) block: Block,
}

/// The schema of every kind that the library can manage.
pub(crate) fn schema(interface: &Interface) -> Result<Schema, String> {
    let mut schema = Schema {
        digest: interface.digest.clone(),
        resources: Vec::new(),
        unfit: Vec::new(),
    };
    let mut names = Scope::new("the resources");
    for module in &interface.modules {
        for kind in &module.kinds {
            if kind.access != Access::Manage || kind.part_of.is_some() {
                continue;
            }
            let name = names.add(&kind.id, hosts::snake(&kind.id))?;
            let block = block(interface, kind, false, false, &mut schema.unfit)?;
            schema.resources.push(Resource {
                kind: kind.id.clone(),
                name,
                version: kind.version,
                description: hosts::kind_text(kind),
                block,
            });
        }
    }
    Ok(schema)
}

fn block(
    interface: &Interface,
    kind: &Kind,
    computed: bool,
    part: bool,
    unfit: &mut Vec<(Box<str>, Box<str>, Box<str>)>,
) -> Result<Block, String> {
    let reserved = if part { PART_RESERVED } else { RESERVED };
    let mut names = Scope::new(&kind.id);
    let mut out = Block::default();
    if part {
        out.attributes.push(Attribute {
            name: names.add("the key", "name".into())?,
            field: None,
            form: None,
            ty: Type::String,
            presence: if computed {
                Presence::Computed
            } else {
                Presence::Required
            },
            requires_replace: false,
            default: None,
            description: "The name of the part.".into(),
        });
    }
    for field in &hosts::fields(kind) {
        // These values belong to the secret resolver. Terraform persists
        // ordinary attribute values in its plan and state.
        if field.secret {
            continue;
        }
        let name = names.add(&field.id, hosts::field(&field.label, reserved))?;
        let computed = computed || !field.editable();
        if field.form == Form::Parts {
            let part = hosts::part(interface, field)?;
            let computed = computed || part.access != Access::Manage;
            out.blocks.push(NestedBlock {
                name,
                field: field.id.clone(),
                kind: part.id.clone(),
                computed,
                description: hosts::field_text(field),
                block: block(interface, part, computed, true, unfit)?,
            });
            continue;
        }
        let mut attribute = attribute(kind, field, name, computed, unfit);
        if part {
            // The plugin framework finds an entry of a set by its full value.
            // It misses the entry after it fills in another field, and then it
            // plans the default in place of the configured value.
            attribute.default = None;
            // The replacement is of the resource, so a new entry would delete
            // the object. The library refuses the change of such a field.
            if attribute.requires_replace {
                attribute.requires_replace = false;
                attribute.description.push(' ');
                attribute.description.push_str(hosts::NEW_PART_ONLY);
            }
        }
        out.attributes.push(attribute);
    }
    Ok(out)
}

fn attribute(
    kind: &Kind,
    field: &Field,
    name: String,
    computed: bool,
    unfit: &mut Vec<(Box<str>, Box<str>, Box<str>)>,
) -> Attribute {
    let ty = match field.form {
        // Terraform and the library both read a number in a text.
        Form::Integer if field.shape() == Shape::IntegerOrWord => Type::String,
        Form::Integer => Type::Int64,
        Form::Flag => Type::Bool,
        Form::Links | Form::List => Type::StringList,
        Form::Text
        | Form::Address
        | Form::Endpoint
        | Form::Network
        | Form::Target
        | Form::Link
        | Form::Monitors
        | Form::Parts
        | Form::Block
        | Form::Blocks { .. }
        | Form::Code
        | Form::Structure => Type::String,
    };
    let default = if computed {
        None
    } else {
        field.default.as_ref().and_then(|text| {
            let value = value(&ty, text);
            if value.is_none() {
                unfit.push((kind.id.clone(), field.id.clone(), text.clone()));
            }
            value
        })
    };
    let presence = match (computed, &default) {
        (true, _) => Presence::Computed,
        (false, Some(_)) => Presence::OptionalComputed,
        (false, None) => Presence::Optional,
    };
    Attribute {
        name,
        field: Some(field.id.clone()),
        form: Some(field.form),
        ty,
        presence,
        requires_replace: field.replace_only && !computed,
        default,
        description: hosts::field_text(field),
    }
}

/// The default as a value of the type, or `None` if the type cannot hold it.
fn value(ty: &Type, text: &str) -> Option<Value> {
    match ty {
        Type::String => Some(Value::String(text.into())),
        Type::Int64 => text.parse().ok().map(Value::Int64),
        Type::Bool => match text {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        Type::StringList => {
            let words = text.split_whitespace().filter(|word| *word != "none");
            Some(Value::List(words.map(Into::into).collect()))
        }
    }
}

/// A Go string literal.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A Go identifier from a snake name, such as `ltmPool` from `ltm_pool`.
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for ch in name.chars() {
        if ch == '_' || ch == '-' || ch == '/' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// The imports that one file uses.
#[derive(Default)]
struct Imports(BTreeSet<&'static str>);

impl Imports {
    fn use_(&mut self, path: &'static str) -> &'static str {
        self.0.insert(path);
        path.rsplit('/').next().unwrap_or(path)
    }
}

const SCHEMA: &str = "github.com/hashicorp/terraform-plugin-framework/resource/schema";
const PLAN: &str = "github.com/hashicorp/terraform-plugin-framework/resource/schema/planmodifier";
const ATTR: &str = "github.com/hashicorp/terraform-plugin-framework/attr";
const TYPES: &str = "github.com/hashicorp/terraform-plugin-framework/types";

/// The name of the type of an attribute in the schema package, and the
/// packages of its plan modifier and its default.
fn kinds(ty: &Type) -> (&'static str, &'static str, &'static str, &'static str) {
    match ty {
        Type::String => (
            "StringAttribute",
            "String",
            "github.com/hashicorp/terraform-plugin-framework/resource/schema/stringplanmodifier",
            "github.com/hashicorp/terraform-plugin-framework/resource/schema/stringdefault",
        ),
        Type::Int64 => (
            "Int64Attribute",
            "Int64",
            "github.com/hashicorp/terraform-plugin-framework/resource/schema/int64planmodifier",
            "github.com/hashicorp/terraform-plugin-framework/resource/schema/int64default",
        ),
        Type::Bool => (
            "BoolAttribute",
            "Bool",
            "github.com/hashicorp/terraform-plugin-framework/resource/schema/boolplanmodifier",
            "github.com/hashicorp/terraform-plugin-framework/resource/schema/booldefault",
        ),
        Type::StringList => (
            "ListAttribute",
            "List",
            "github.com/hashicorp/terraform-plugin-framework/resource/schema/listplanmodifier",
            "github.com/hashicorp/terraform-plugin-framework/resource/schema/listdefault",
        ),
    }
}

fn render_attribute(out: &mut String, imports: &mut Imports, attribute: &Attribute) {
    let schema = imports.use_(SCHEMA);
    let (name, modifier, plan, defaults) = kinds(&attribute.ty);
    let _ = writeln!(out, "{}: {schema}.{name}{{", quote(&attribute.name));
    if attribute.ty == Type::StringList {
        let types = imports.use_(TYPES);
        let _ = writeln!(out, "ElementType: {types}.StringType,");
    }
    match attribute.presence {
        Presence::Required => {
            let _ = writeln!(out, "Required: true,");
        }
        Presence::Optional => {
            let _ = writeln!(out, "Optional: true,");
        }
        Presence::OptionalComputed => {
            let _ = writeln!(out, "Optional: true,\nComputed: true,");
        }
        Presence::Computed => {
            let _ = writeln!(out, "Computed: true,");
        }
    }
    let _ = writeln!(out, "Description: {},", quote(&attribute.description));
    if let Some(value) = &attribute.default {
        let package = imports.use_(defaults);
        let text = match value {
            Value::String(text) => format!("{package}.StaticString({})", quote(text)),
            Value::Int64(number) => format!("{package}.StaticInt64({number})"),
            Value::Bool(flag) => format!("{package}.StaticBool({flag})"),
            Value::List(words) => {
                let (attr, types) = (imports.use_(ATTR), imports.use_(TYPES));
                let words = words
                    .iter()
                    .map(|word| format!("{types}.StringValue({})", quote(word)));
                let words = words.collect::<Vec<_>>().join(", ");
                format!(
                    "{package}.StaticValue({types}.ListValueMust({types}.StringType, []{attr}.Value{{{words}}}))"
                )
            }
        };
        let _ = writeln!(out, "Default: {text},");
    }
    if attribute.requires_replace {
        // An omitted field is left to the device. An import has its value in
        // the state, and without this condition the plan would replace it.
        let planmodifier = imports.use_(PLAN);
        let package = imports.use_(plan);
        let _ = writeln!(
            out,
            "PlanModifiers: []{planmodifier}.{modifier}{{{package}.RequiresReplaceIfConfigured()}},"
        );
    }
    let _ = writeln!(out, "}},");
}

/// The attributes of a block, with each computed nested block as a nested
/// attribute when `computed` blocks go into the attributes.
fn render_attributes(
    out: &mut String,
    imports: &mut Imports,
    block: &Block,
    nested_as_attributes: bool,
) {
    let schema = imports.use_(SCHEMA);
    for attribute in &block.attributes {
        render_attribute(out, imports, attribute);
    }
    for nested in &block.blocks {
        if !(nested.computed || nested_as_attributes) {
            continue;
        }
        let _ = writeln!(
            out,
            "{}: {schema}.SetNestedAttribute{{\nComputed: true,\nDescription: {},\nNestedObject: {schema}.NestedAttributeObject{{\nAttributes: map[string]{schema}.Attribute{{",
            quote(&nested.name),
            quote(&nested.description)
        );
        render_attributes(out, imports, &nested.block, true);
        let _ = writeln!(out, "}},\n}},\n}},");
    }
}

fn render_blocks(out: &mut String, imports: &mut Imports, block: &Block) {
    let schema = imports.use_(SCHEMA);
    for nested in block.blocks.iter().filter(|b| !b.computed) {
        let _ = writeln!(
            out,
            "{}: {schema}.SetNestedBlock{{\nDescription: {},\nNestedObject: {schema}.NestedBlockObject{{\nAttributes: map[string]{schema}.Attribute{{",
            quote(&nested.name),
            quote(&nested.description)
        );
        render_attributes(out, imports, &nested.block, false);
        let _ = writeln!(out, "}},");
        if nested.block.blocks.iter().any(|b| !b.computed) {
            let _ = writeln!(out, "Blocks: map[string]{schema}.Block{{");
            render_blocks(out, imports, &nested.block);
            let _ = writeln!(out, "}},");
        }
        let _ = writeln!(out, "}},\n}},");
    }
}

/// The field of each attribute and block of a block, as Go.
fn render_fields(out: &mut String, block: &Block) {
    for attribute in &block.attributes {
        if let (Some(field), Some(form)) = (&attribute.field, attribute.form) {
            let _ = writeln!(
                out,
                "{}: {{ID: {}, Form: {}}},",
                quote(&attribute.name),
                quote(field),
                quote(form.as_str())
            );
        }
    }
    for nested in &block.blocks {
        let _ = writeln!(
            out,
            "{}: {{ID: {}, Kind: {}, Parts: map[string]Field{{",
            quote(&nested.name),
            quote(&nested.field),
            quote(&nested.kind)
        );
        render_fields(out, &nested.block);
        let _ = writeln!(out, "}}}},");
    }
}

const HEADER: &str = "// Code generated by bigip-control-generate from the catalogue. DO NOT EDIT.\n// SPDX-License-Identifier: MIT\n\n";

/// The files of the schema, in the folders of a provider.
pub(crate) fn files(interface: &Interface) -> Result<crate::Files, String> {
    let schema = schema(interface)?;
    let mut by_module = std::collections::BTreeMap::<&str, Vec<&Resource>>::new();
    for resource in &schema.resources {
        let module = resource.kind.split('/').next().unwrap_or(&resource.kind);
        by_module.entry(module).or_default().push(resource);
    }
    let mut files = crate::Files::new();
    let mut registry = String::new();
    for (module, resources) in &by_module {
        let mut imports = Imports::default();
        let mut body = String::new();
        for resource in resources {
            let schema_package = imports.use_(SCHEMA);
            let function = camel(&resource.name);
            let _ = writeln!(
                body,
                "// {function} is the schema of `{}`.\nfunc {function}() {schema_package}.Schema {{\nreturn {schema_package}.Schema{{\nVersion: {},\nDescription: {},\nAttributes: map[string]{schema_package}.Attribute{{",
                resource.kind,
                resource.version,
                quote(&resource.description)
            );
            let plan = imports.use_(PLAN);
            let modifier = imports.use_("github.com/hashicorp/terraform-plugin-framework/resource/schema/stringplanmodifier");
            let _ = writeln!(
                body,
                "\"id\": {schema_package}.StringAttribute{{\nComputed: true,\nDescription: \"The key of the object: its authority and full path.\",\nPlanModifiers: []{plan}.String{{{modifier}.UseStateForUnknown()}},\n}},\n\"name\": {schema_package}.StringAttribute{{\nRequired: true,\nDescription: \"The full path of the object, such as /Common/web.\",\nPlanModifiers: []{plan}.String{{{modifier}.RequiresReplace()}},\n}},"
            );
            render_attributes(&mut body, &mut imports, &resource.block, false);
            let _ = writeln!(body, "}},");
            if resource.block.blocks.iter().any(|b| !b.computed) {
                let _ = writeln!(body, "Blocks: map[string]{schema_package}.Block{{");
                render_blocks(&mut body, &mut imports, &resource.block);
                let _ = writeln!(body, "}},");
            }
            let _ = writeln!(body, "}}\n}}\n");
            let _ = writeln!(
                registry,
                "{{Kind: {}, Name: {}, Schema: {function}, Fields: map[string]Field{{",
                quote(&resource.kind),
                quote(&resource.name)
            );
            render_fields(&mut registry, &resource.block);
            let _ = writeln!(registry, "}}}},");
        }
        let mut text = String::from(HEADER);
        text.push_str("package schema\n\nimport (\n");
        for path in &imports.0 {
            let _ = writeln!(text, "{}", quote(path));
        }
        text.push_str(")\n\n");
        text.push_str(&body);
        files.insert(format!("internal/schema/zz_{module}.go").into(), text);
    }
    let mut text = String::from(HEADER);
    let _ = write!(
        text,
        "// Package schema holds the schema of each resource, from the catalogue.\npackage schema\n\nimport {}\n\n\
         // Catalogue is the digest of the catalogue that the schemas come from.\nconst Catalogue = {}\n\n\
         // Field is the catalogue field of an attribute or a block. A block also\n// has its part kind and the field of each attribute of a part.\n\
         type Field struct {{\nID string\nForm string\nKind string\nParts map[string]Field\n}}\n\n\
         // Resource is one kind that the provider manages.\ntype Resource struct {{\nKind string\nName string\nSchema func() schema.Schema\nFields map[string]Field\n}}\n\n\
         // Resources are the resources, in the order of their kinds.\nvar Resources = []Resource{{\n{registry}}}\n",
        quote(SCHEMA),
        quote(&schema.digest)
    );
    files.insert("internal/schema/zz_catalogue.go".into(), text);
    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn built() -> Schema {
        let interface = Interface::without_blocks();
        schema(&interface).unwrap_or_else(|conflict| panic!("{conflict}"))
    }

    fn attribute<'b>(block: &'b Block, name: &str) -> &'b Attribute {
        block
            .attributes
            .iter()
            .find(|a| a.name == name)
            .unwrap_or_else(|| panic!("no attribute {name}"))
    }

    #[test]
    fn the_pool_has_its_default_its_members_block_and_the_facts_of_the_device() {
        let schema = built();
        assert!(schema.digest.starts_with("sha256:"));
        let pool = schema
            .resources
            .iter()
            .find(|r| &*r.kind == "ltm/pool")
            .unwrap();
        assert_eq!(pool.name, "ltm_pool");
        assert_eq!(pool.version, 1);
        assert_eq!(pool.description, "Pool.");
        let mode = attribute(&pool.block, "load_balancing_mode");
        assert_eq!(mode.field.as_deref(), Some("load-balancing-mode"));
        assert_eq!(mode.ty, Type::String);
        assert_eq!(mode.presence, Presence::OptionalComputed);
        assert_eq!(mode.default, Some(Value::String("round-robin".into())));
        assert!(!mode.requires_replace);
        let description = attribute(&pool.block, "description");
        assert_eq!(description.presence, Presence::Optional);
        assert_eq!(description.default, None);
        let slow = attribute(&pool.block, "slow_ramp_time");
        assert_eq!(slow.ty, Type::Int64);
        assert_eq!(slow.default, Some(Value::Int64(10)));
        // The planner cannot read this field back, so no attribute offers it.
        assert!(pool.block.attributes.iter().all(|a| a.name != "profiles"));

        let [members] = &pool.block.blocks[..] else {
            panic!("the pool has one block");
        };
        assert_eq!(members.name, "members");
        assert_eq!(&*members.kind, "ltm/pool/members");
        assert!(!members.computed);
        let key = &members.block.attributes[0];
        assert_eq!((key.name.as_str(), key.field.as_deref()), ("name", None));
        assert_eq!(key.presence, Presence::Required);
        let ratio = attribute(&members.block, "ratio");
        assert_eq!(ratio.presence, Presence::OptionalComputed);
        assert_eq!(ratio.default, None);
        let address = attribute(&members.block, "address");
        // A replacement would be of the pool, and not of the member.
        assert!(!address.requires_replace);
        assert!(address.description.ends_with(hosts::NEW_PART_ONLY));
        let parts = schema.resources.iter().flat_map(|r| &r.block.blocks);
        assert!(
            parts
                .flat_map(|part| &part.block.attributes)
                .all(|a| !a.requires_replace)
        );
        assert_eq!(address.presence, Presence::Optional);
    }

    #[test]
    fn a_block_that_the_device_sets_is_computed_to_its_leaves() {
        let schema = built();
        let cert = schema
            .resources
            .iter()
            .find(|r| &*r.kind == "sys/file/ssl-cert")
            .unwrap();
        let bundle = cert
            .block
            .blocks
            .iter()
            .find(|b| b.name == "bundle_certificates")
            .unwrap();
        assert!(bundle.computed);
        assert!(
            bundle
                .block
                .attributes
                .iter()
                .all(|a| a.presence == Presence::Computed)
        );
    }

    #[test]
    fn each_managed_kind_is_a_resource_or_a_block_and_each_default_fits() {
        fn reach(block: &Block, kinds: &mut BTreeSet<Box<str>>, read: &mut BTreeSet<Box<str>>) {
            for nested in &block.blocks {
                let found = if nested.computed {
                    &mut *read
                } else {
                    &mut *kinds
                };
                found.insert(nested.kind.clone());
                reach(&nested.block, kinds, read);
            }
        }
        let interface = Interface::without_blocks();
        let schema = built();
        let (mut kinds, mut read) = (BTreeSet::new(), BTreeSet::new());
        for resource in &schema.resources {
            kinds.insert(resource.kind.clone());
            reach(&resource.block, &mut kinds, &mut read);
        }
        let managed: BTreeSet<Box<str>> = interface
            .modules
            .iter()
            .flat_map(|m| &m.kinds)
            .filter(|k| k.access == Access::Manage)
            .map(|k| k.id.clone())
            // The library itself describes these entries.
            .chain([
                "ltm/virtual/policies".into(),
                "ltm/virtual/profiles".into(),
                "ltm/profile/client-ssl/cert-key-chain".into(),
            ])
            .collect();
        assert!(kinds.is_subset(&managed), "{kinds:?}");
        // A block that only the device sets can be of either sort.
        let missing: Vec<_> = managed.difference(&kinds).collect();
        assert!(
            missing.iter().all(|kind| read.contains(*kind)),
            "{missing:?}"
        );
        assert_eq!(schema.unfit, []);
    }

    #[test]
    fn a_list_of_words_has_its_default_as_a_list() {
        let interface = Interface::without_blocks();
        let files = files(&interface).unwrap();
        let ltm = &files[std::path::Path::new("internal/schema/zz_ltm.go")];
        assert!(ltm.contains(
            "types.ListValueMust(types.StringType, []attr.Value{types.StringValue(\"alpn\"), types.StringValue(\"npn\")})"
        ));
    }

    #[test]
    fn the_files_are_one_for_each_module_with_the_catalogue() {
        let interface = Interface::without_blocks();
        let files = files(&interface).unwrap();
        let catalogue = &files[std::path::Path::new("internal/schema/zz_catalogue.go")];
        assert!(catalogue.contains(&format!("const Catalogue = {}", quote(&interface.digest))));
        let ltm = &files[std::path::Path::new("internal/schema/zz_ltm.go")];
        assert!(ltm.starts_with("// Code generated by bigip-control-generate"));
        assert!(ltm.contains("func ltmPool() schema.Schema {"));
        assert!(catalogue.contains(
            "{Kind: \"ltm/pool\", Name: \"ltm_pool\", Schema: ltmPool, Fields: map[string]Field{"
        ));
        assert!(files.keys().all(|path| path.starts_with("internal/schema")));
    }
}

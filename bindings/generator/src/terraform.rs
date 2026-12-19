// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Terraform schema of each kind that the library can manage, from the
//! compiled catalogue.
//!
//! [`files`] renders it into a provider: one Go file of
//! `terraform-plugin-framework` schemas for each module, in
//! `internal/schema/`, and `zz_catalogue.go` with the digest of the
//! catalogue and the field of each attribute. `gofmt` gives the files their
//! form, so the target needs the Go tools. The runtime of the provider is
//! written by hand in the provider.
//!
//! - A kind that the library manages, and that is not a part of another kind,
//!   is a resource. Its schema version is the version of the kind.
//! - A field is an attribute. The device sets a field that is computed. A
//!   field with a default is optional and computed, with that default, as a
//!   resource manages all the fields of its schema. A field that only a
//!   replacement changes requires a replacement.
//! - A parts field is a nested block, a set with the key `name`. Terraform
//!   has no computed block, so a renderer gives a computed block as a
//!   computed nested attribute.
//! - A default that the type cannot hold is not in the schema. It is in
//!   [`Schema::unfit`].

use std::collections::BTreeSet;
use std::fmt::Write as _;

use bigip_control_generator::{Access, Field, Form, Interface, Kind};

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
}

/// One attribute.
#[derive(Debug)]
pub(crate) struct Attribute {
    /// The name.
    pub(crate) name: String,
    /// The catalogue field, or `None` for the key of a part.
    pub(crate) field: Option<Box<str>>,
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
    for field in &kind.fields {
        let name = names.add(&field.id, hosts::field(&field.id, reserved))?;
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
        out.attributes
            .push(attribute(kind, field, name, computed, unfit));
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
        Form::Integer => Type::Int64,
        Form::Flag => Type::Bool,
        Form::Links => Type::StringList,
        Form::Text
        | Form::Address
        | Form::Endpoint
        | Form::Network
        | Form::Link
        | Form::Monitors
        | Form::Parts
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
        Type::StringList => None,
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

fn render_attribute(out: &mut String, imports: &mut Imports, attribute: &Attribute, indent: &str) {
    let schema = imports.use_(SCHEMA);
    let (name, modifier, plan, defaults) = kinds(&attribute.ty);
    let _ = writeln!(out, "{indent}{}: {schema}.{name}{{", quote(&attribute.name));
    let inner = format!("{indent}\t");
    if attribute.ty == Type::StringList {
        let types = imports.use_(TYPES);
        let _ = writeln!(out, "{inner}ElementType: {types}.StringType,");
    }
    match attribute.presence {
        Presence::Required => {
            let _ = writeln!(out, "{inner}Required: true,");
        }
        Presence::Optional => {
            let _ = writeln!(out, "{inner}Optional: true,");
        }
        Presence::OptionalComputed => {
            let _ = writeln!(out, "{inner}Optional: true,\n{inner}Computed: true,");
        }
        Presence::Computed => {
            let _ = writeln!(out, "{inner}Computed: true,");
        }
    }
    let _ = writeln!(
        out,
        "{inner}Description: {},",
        quote(&attribute.description)
    );
    if let Some(value) = &attribute.default {
        let package = imports.use_(defaults);
        let text = match value {
            Value::String(text) => format!("{package}.StaticString({})", quote(text)),
            Value::Int64(number) => format!("{package}.StaticInt64({number})"),
            Value::Bool(flag) => format!("{package}.StaticBool({flag})"),
        };
        let _ = writeln!(out, "{inner}Default: {text},");
    }
    if attribute.requires_replace {
        let planmodifier = imports.use_(PLAN);
        let package = imports.use_(plan);
        let _ = writeln!(
            out,
            "{inner}PlanModifiers: []{planmodifier}.{modifier}{{{package}.RequiresReplace()}},"
        );
    }
    let _ = writeln!(out, "{indent}}},");
}

/// The attributes of a block, with each computed nested block as a nested
/// attribute when `computed` blocks go into the attributes.
fn render_attributes(
    out: &mut String,
    imports: &mut Imports,
    block: &Block,
    indent: &str,
    nested_as_attributes: bool,
) {
    let schema = imports.use_(SCHEMA);
    for attribute in &block.attributes {
        render_attribute(out, imports, attribute, indent);
    }
    for nested in &block.blocks {
        if !(nested.computed || nested_as_attributes) {
            continue;
        }
        let inner = format!("{indent}\t");
        let _ = writeln!(
            out,
            "{indent}{}: {schema}.SetNestedAttribute{{\n{inner}Computed: true,\n{inner}Description: {},\n{inner}NestedObject: {schema}.NestedAttributeObject{{\n{inner}\tAttributes: map[string]{schema}.Attribute{{",
            quote(&nested.name),
            quote(&nested.description)
        );
        render_attributes(out, imports, &nested.block, &format!("{inner}\t\t"), true);
        let _ = writeln!(out, "{inner}\t}},\n{inner}}},\n{indent}}},");
    }
}

fn render_blocks(out: &mut String, imports: &mut Imports, block: &Block, indent: &str) {
    let schema = imports.use_(SCHEMA);
    for nested in block.blocks.iter().filter(|b| !b.computed) {
        let inner = format!("{indent}\t");
        let _ = writeln!(
            out,
            "{indent}{}: {schema}.SetNestedBlock{{\n{inner}Description: {},\n{inner}NestedObject: {schema}.NestedBlockObject{{\n{inner}\tAttributes: map[string]{schema}.Attribute{{",
            quote(&nested.name),
            quote(&nested.description)
        );
        render_attributes(out, imports, &nested.block, &format!("{inner}\t\t"), false);
        let _ = writeln!(out, "{inner}\t}},");
        if nested.block.blocks.iter().any(|b| !b.computed) {
            let _ = writeln!(out, "{inner}\tBlocks: map[string]{schema}.Block{{");
            render_blocks(out, imports, &nested.block, &format!("{inner}\t\t"));
            let _ = writeln!(out, "{inner}\t}},");
        }
        let _ = writeln!(out, "{inner}}},\n{indent}}},");
    }
}

/// The field of each attribute and block of a block, as Go.
fn render_fields(out: &mut String, block: &Block, indent: &str) {
    for attribute in &block.attributes {
        if let Some(field) = &attribute.field {
            let _ = writeln!(
                out,
                "{indent}{}: {{ID: {}}},",
                quote(&attribute.name),
                quote(field)
            );
        }
    }
    for nested in &block.blocks {
        let _ = writeln!(
            out,
            "{indent}{}: {{ID: {}, Kind: {}, Parts: map[string]Field{{",
            quote(&nested.name),
            quote(&nested.field),
            quote(&nested.kind)
        );
        render_fields(out, &nested.block, &format!("{indent}\t"));
        let _ = writeln!(out, "{indent}}}}},");
    }
}

/// The text in the form of `gofmt`, which reads it on its standard input.
fn gofmt(path: &str, text: &str) -> Result<String, String> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut child = Command::new("gofmt")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("gofmt: {error}; the terraform target needs the Go tools"))?;
    child
        .stdin
        .take()
        .ok_or("gofmt: no standard input")?
        .write_all(text.as_bytes())
        .map_err(|error| format!("gofmt: {error}"))?;
    let out = child
        .wait_with_output()
        .map_err(|error| format!("gofmt: {error}"))?;
    if !out.status.success() {
        return Err(format!(
            "gofmt refused {path}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|error| format!("gofmt: {error}"))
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
                "// {function} is the schema of `{}`.\nfunc {function}() {schema_package}.Schema {{\n\treturn {schema_package}.Schema{{\n\t\tVersion: {},\n\t\tDescription: {},\n\t\tAttributes: map[string]{schema_package}.Attribute{{",
                resource.kind,
                resource.version,
                quote(&resource.description)
            );
            let plan = imports.use_(PLAN);
            let modifier = imports.use_("github.com/hashicorp/terraform-plugin-framework/resource/schema/stringplanmodifier");
            let _ = writeln!(
                body,
                "\t\t\t\"id\": {schema_package}.StringAttribute{{\n\t\t\t\tComputed: true,\n\t\t\t\tDescription: \"The key of the object: its authority and full path.\",\n\t\t\t\tPlanModifiers: []{plan}.String{{{modifier}.UseStateForUnknown()}},\n\t\t\t}},\n\t\t\t\"name\": {schema_package}.StringAttribute{{\n\t\t\t\tRequired: true,\n\t\t\t\tDescription: \"The full path of the object, such as /Common/web.\",\n\t\t\t\tPlanModifiers: []{plan}.String{{{modifier}.RequiresReplace()}},\n\t\t\t}},"
            );
            render_attributes(&mut body, &mut imports, &resource.block, "\t\t\t", false);
            let _ = writeln!(body, "\t\t}},");
            if resource.block.blocks.iter().any(|b| !b.computed) {
                let _ = writeln!(body, "\t\tBlocks: map[string]{schema_package}.Block{{");
                render_blocks(&mut body, &mut imports, &resource.block, "\t\t\t");
                let _ = writeln!(body, "\t\t}},");
            }
            let _ = writeln!(body, "\t}}\n}}\n");
            let _ = writeln!(
                registry,
                "\t{{Kind: {}, Name: {}, Schema: {function}, Fields: map[string]Field{{",
                quote(&resource.kind),
                quote(&resource.name)
            );
            render_fields(&mut registry, &resource.block, "\t\t");
            let _ = writeln!(registry, "\t}}}},");
        }
        let mut text = String::from(HEADER);
        text.push_str("package schema\n\nimport (\n");
        for path in &imports.0 {
            let _ = writeln!(text, "\t{}", quote(path));
        }
        text.push_str(")\n\n");
        text.push_str(&body);
        let path = format!("internal/schema/zz_{module}.go");
        let text = gofmt(&path, &text)?;
        files.insert(path.into(), text);
    }
    let mut text = String::from(HEADER);
    let _ = write!(
        text,
        "// Package schema holds the schema of each resource, from the catalogue.\npackage schema\n\nimport {}\n\n\
         // Catalogue is the digest of the catalogue that the schemas come from.\nconst Catalogue = {}\n\n\
         // Field is the catalogue field of an attribute or a block. A block also\n// has its part kind and the field of each attribute of a part.\n\
         type Field struct {{\n\tID    string\n\tKind  string\n\tParts map[string]Field\n}}\n\n\
         // Resource is one kind that the provider manages.\ntype Resource struct {{\n\tKind   string\n\tName   string\n\tSchema func() schema.Schema\n\tFields map[string]Field\n}}\n\n\
         // Resources are the resources, in the order of their kinds.\nvar Resources = []Resource{{\n{registry}}}\n",
        quote(SCHEMA),
        quote(&schema.digest)
    );
    let path = "internal/schema/zz_catalogue.go";
    files.insert(path.into(), gofmt(path, &text)?);
    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn built() -> Schema {
        let interface = Interface::built().unwrap_or_else(|conflict| panic!("{conflict}"));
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
        assert_eq!(attribute(&pool.block, "profiles").ty, Type::StringList);

        let [members] = &pool.block.blocks[..] else {
            panic!("the pool has one block");
        };
        assert_eq!(members.name, "members");
        assert_eq!(&*members.kind, "ltm/pool/members");
        assert!(!members.computed);
        let key = &members.block.attributes[0];
        assert_eq!((key.name.as_str(), key.field.as_deref()), ("name", None));
        assert_eq!(key.presence, Presence::Required);
        let ephemeral = attribute(&members.block, "ephemeral");
        assert_eq!(ephemeral.presence, Presence::Computed);
        assert_eq!(ephemeral.default, None);
        let address = attribute(&members.block, "address");
        assert!(address.requires_replace);
        assert_eq!(address.presence, Presence::Optional);
        // A field of a part may have the name of a meta-argument.
        assert_eq!(
            attribute(&members.block, "state").presence,
            Presence::Optional
        );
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
    fn each_managed_kind_is_a_resource_or_a_block_and_each_unfit_default_is_listed() {
        fn reach(block: &Block, kinds: &mut BTreeSet<Box<str>>) {
            for nested in &block.blocks {
                kinds.insert(nested.kind.clone());
                reach(&nested.block, kinds);
            }
        }
        let interface = Interface::built().unwrap();
        let schema = built();
        let mut kinds = BTreeSet::new();
        for resource in &schema.resources {
            kinds.insert(resource.kind.clone());
            reach(&resource.block, &mut kinds);
        }
        let managed: BTreeSet<Box<str>> = interface
            .modules
            .iter()
            .flat_map(|m| &m.kinds)
            .filter(|k| k.access == Access::Manage)
            .map(|k| k.id.clone())
            .collect();
        assert_eq!(kinds, managed);
        // A flag of the virtual server has a captured default that is no
        // flag value.
        assert!(schema.unfit.contains(&(
            "ltm/virtual".into(),
            "internal".into(),
            "pool-based".into()
        )));
        assert!(
            schema
                .unfit
                .iter()
                .all(|(_, _, default)| &**default == "pool-based")
        );
    }

    #[test]
    fn the_files_are_one_for_each_module_with_the_catalogue() {
        let interface = Interface::built().unwrap();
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

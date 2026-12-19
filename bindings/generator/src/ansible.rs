// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Ansible options of each kind that the library can manage, from the
//! compiled catalogue: the `argument_spec` and the options of
//! `DOCUMENTATION`.
//!
//! [`files`] renders them into the folders of an Ansible collection: a module
//! file for each kind, with its `DOCUMENTATION` and its options, an action
//! that gives the module the key of its task, and the digest of the catalogue
//! in `plugins/module_utils/_catalogue.py`. The runtime of the
//! modules is written by hand in the collection.
//!
//! - A kind that the library manages, and that is not a part of another kind,
//!   is a module.
//! - A field that a program can change is an option. A field that the device
//!   sets is not an option: the module returns it.
//! - An option has no `default`. A task manages only the options that it
//!   gives, and Ansible would give a default to each task. The description
//!   tells the value that the device uses.
//! - A parts field is a list of dicts, with the key `name` and a suboption for
//!   each field of the part kind.

use std::fmt::Write as _;

use bigip_control_generator::{Access, Field, Form, Interface, Kind};

use crate::hosts::{self, Scope};

/// The names that a module keeps: `name`, which identifies the object, and
/// `state`.
const RESERVED: &[&str] = &["name", "state"];

/// The names that the suboptions of a part keep: `name`, the key of the
/// part.
const PART_RESERVED: &[&str] = &["name"];

/// The options of the modules.
#[derive(Debug)]
pub(crate) struct Options {
    /// The digest of the catalogue.
    pub(crate) digest: String,
    /// The modules, in the order of their kinds.
    pub(crate) modules: Vec<Module>,
}

/// The module of one kind.
#[derive(Debug)]
pub(crate) struct Module {
    /// The kind, such as `ltm/pool`.
    pub(crate) kind: Box<str>,
    /// The module name without the collection, such as `ltm_pool`.
    pub(crate) name: String,
    /// The schema version of the kind.
    pub(crate) version: u32,
    /// The short description: the display name of the kind, or its ID.
    pub(crate) short: String,
    /// The description.
    pub(crate) description: String,
    /// The options, in the order of the fields.
    pub(crate) options: Vec<Opt>,
}

/// The type of an option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    /// `str`.
    Str,
    /// `int`.
    Int,
    /// `bool`.
    Bool,
    /// `list`.
    List,
    /// `dict`.
    Dict,
}

impl Type {
    /// The name in an `argument_spec`.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Str => "str",
            Self::Int => "int",
            Self::Bool => "bool",
            Self::List => "list",
            Self::Dict => "dict",
        }
    }
}

/// One option.
#[derive(Debug)]
pub(crate) struct Opt {
    /// The name.
    pub(crate) name: String,
    /// The catalogue field, or `None` for the key of a part.
    pub(crate) field: Option<Box<str>>,
    /// The type.
    pub(crate) ty: Type,
    /// The type of each element of a list.
    pub(crate) elements: Option<Type>,
    /// The task must give it.
    pub(crate) required: bool,
    /// The value that the device uses when nothing is set. It is for the
    /// description only, never the `default` of the option.
    pub(crate) device_default: Option<Box<str>>,
    /// Only a replacement of the object changes it.
    pub(crate) replace_only: bool,
    /// The description.
    pub(crate) description: Vec<String>,
    /// The suboptions of a list of dicts.
    pub(crate) options: Vec<Opt>,
    /// The part kind of a list of dicts, such as `ltm/pool/members`.
    pub(crate) part: Option<Box<str>>,
}

/// The options of every kind that the library can manage.
pub(crate) fn options(interface: &Interface) -> Result<Options, String> {
    let mut modules = Vec::new();
    let mut names = Scope::new("the modules");
    for module in &interface.modules {
        for kind in &module.kinds {
            if kind.access != Access::Manage || kind.part_of.is_some() {
                continue;
            }
            modules.push(Module {
                kind: kind.id.clone(),
                name: names.add(&kind.id, hosts::snake(&kind.id))?,
                version: kind.version,
                short: kind.display.as_deref().unwrap_or(&kind.id).to_owned(),
                description: hosts::kind_text(kind),
                options: options_of(interface, kind, false)?,
            });
        }
    }
    Ok(Options {
        digest: interface.digest.clone(),
        modules,
    })
}

fn options_of(interface: &Interface, kind: &Kind, part: bool) -> Result<Vec<Opt>, String> {
    let reserved = if part { PART_RESERVED } else { RESERVED };
    let mut names = Scope::new(&kind.id);
    let mut out = Vec::new();
    if part {
        out.push(Opt {
            name: names.add("the key", "name".into())?,
            field: None,
            ty: Type::Str,
            elements: None,
            required: true,
            device_default: None,
            replace_only: false,
            description: vec!["The name of the part.".into()],
            options: Vec::new(),
            part: None,
        });
    }
    for field in kind.fields.iter().filter(|f| f.editable()) {
        let name = names.add(&field.id, hosts::field(&field.id, reserved))?;
        let (ty, elements, options, part_kind) = match field.form {
            Form::Parts => {
                let part = hosts::part(interface, field)?;
                if part.access != Access::Manage {
                    continue;
                }
                (
                    Type::List,
                    Some(Type::Dict),
                    options_of(interface, part, true)?,
                    Some(part.id.clone()),
                )
            }
            Form::Links => (Type::List, Some(Type::Str), Vec::new(), None),
            Form::Integer => (Type::Int, None, Vec::new(), None),
            Form::Flag => (Type::Bool, None, Vec::new(), None),
            Form::Text
            | Form::Address
            | Form::Endpoint
            | Form::Network
            | Form::Link
            | Form::Monitors
            | Form::Code
            | Form::Structure => (Type::Str, None, Vec::new(), None),
        };
        out.push(Opt {
            name,
            field: Some(field.id.clone()),
            ty,
            elements,
            required: false,
            device_default: field.default.clone(),
            replace_only: field.replace_only,
            description: description(field),
            options,
            part: part_kind,
        });
    }
    Ok(out)
}

/// The paragraphs of the description of an option, in Ansible markup.
fn description(field: &Field) -> Vec<String> {
    let mut text = vec![hosts::field_text(field)];
    if let Some(default) = &field.default {
        text.push(format!(
            "If the task does not give it, the module does not change it. \
             The device uses V({default}) when nothing is set."
        ));
    }
    if field.replace_only {
        text.push("Only a replacement of the object changes it.".into());
    }
    text
}

/// The collection that the modules are in.
const COLLECTION: &str = "bitwisecook.bigip_control";

/// A text as a double-quoted string, which YAML and Python read the same way.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\x{:02x}", u32::from(c) & 0xff);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The files of the collection: a module for each kind, and the digest.
pub(crate) fn files(interface: &Interface) -> Result<crate::Files, String> {
    let options = options(interface)?;
    let mut files = crate::Files::new();
    let mut index = String::new();
    for module in &options.modules {
        let _ = writeln!(
            index,
            "    {}: {},",
            quote(&module.name),
            quote(&module.kind)
        );
        files.insert(
            format!("plugins/modules/{}.py", module.name).into(),
            render(module),
        );
        files.insert(
            format!("plugins/action/{}.py", module.name).into(),
            "# Generated by bigip-control-generate from the catalogue. Do not edit.\n\
             # SPDX-License-Identifier: MIT\n\
             \"\"\"The action of the module: it gives the module the key of its task.\"\"\"\n\
             \n\
             from ansible_collections.bitwisecook.bigip_control.plugins.plugin_utils.task import ActionModule  # noqa: F401\n"
                .to_owned(),
        );
    }
    files.insert(
        "plugins/module_utils/_catalogue.py".into(),
        format!(
            "# Generated by bigip-control-generate from the catalogue. Do not edit.\n\
             # SPDX-License-Identifier: MIT\n\
             \n\
             \"\"\"The catalogue of the generated modules.\"\"\"\n\
             \n\
             #: The digest of the catalogue that the modules come from.\n\
             CATALOGUE = {}\n\
             \n\
             #: The kind of each module.\n\
             MODULES = {{\n{index}}}\n",
            quote(&options.digest)
        ),
    );
    Ok(files)
}

/// The text of one module.
fn render(module: &Module) -> String {
    let mut doc = String::new();
    let _ = writeln!(doc, "module: {}", module.name);
    let _ = writeln!(doc, "short_description: {}", quote(&module.short));
    doc.push_str("description:\n");
    for text in [
        module.description.as_str(),
        &format!("Manages one object of the kind C({}).", module.kind),
        "The module manages only the options that the task gives. \
         An option that the task does not give keeps its value on the device.",
        "In check mode, the module gives the preview of the change and sends nothing.",
    ] {
        let _ = writeln!(doc, "  - {}", quote(text));
    }
    doc.push_str("version_added: \"0.1.0\"\n");
    doc.push_str("author:\n  - \"bigip-control\"\n");
    let _ = writeln!(
        doc,
        "extends_documentation_fragment:\n  - {COLLECTION}.connection"
    );
    doc.push_str(
        "attributes:\n  check_mode:\n    support: full\n  diff_mode:\n    support: full\n",
    );
    doc.push_str("options:\n");
    doc.push_str(
        "  name:\n    description:\n      - \"The path of the object, such as V(/Common/web).\"\n    \
         type: str\n    required: true\n",
    );
    doc.push_str(
        "  state:\n    description:\n      - \"V(present) makes the object have the options that the task gives. \
         V(absent) deletes it.\"\n    type: str\n    choices: [present, absent]\n    default: present\n",
    );
    for opt in &module.options {
        doc_option(&mut doc, opt, 1);
    }
    let mut spec = String::new();
    for opt in &module.options {
        spec_option(&mut spec, opt, 1);
    }
    format!(
        "#!/usr/bin/python\n\
         # Generated by bigip-control-generate from the catalogue. Do not edit.\n\
         # SPDX-License-Identifier: MIT\n\
         \n\
         from __future__ import annotations\n\
         \n\
         DOCUMENTATION = r\"\"\"\n{doc}\"\"\"\n\
         \n\
         EXAMPLES = r\"\"\"\n\
         - name: Manage {kind} /Common/example\n  \
         {COLLECTION}.{name}:\n    \
         name: /Common/example\n    \
         provider: \"{{{{ bigip }}}}\"\n\
         \"\"\"\n\
         \n\
         RETURN = r\"\"\"\n\
         run:\n  description: The ID of the run of the change.\n  returned: when the module sends a change\n  type: str\n\
         preview:\n  description: The preview of the change, with the redacted value of each field.\n  returned: always\n  type: dict\n\
         object:\n  description: The fields of the object on the device after the task, as the catalogue names them.\n  returned: when the object is present\n  type: dict\n\
         audit:\n  description: The audit of the change, with the value before, the planned value and the value now of each field.\n  returned: when the provider sets audit to always, or after a recovery\n  type: dict\n\
         \"\"\"\n\
         \n\
         from ansible_collections.bitwisecook.bigip_control.plugins.module_utils.host import KindModule\n\
         \n\
         KIND = {kind_q}\n\
         VERSION = {version}\n\
         \n\
         #: Each option, with its catalogue field, its type and its suboptions.\n\
         OPTIONS = {{\n{spec}}}\n\
         \n\
         \n\
         def main() -> None:\n    \
         KindModule(KIND, VERSION, OPTIONS).run()\n\
         \n\
         \n\
         if __name__ == \"__main__\":\n    \
         main()\n",
        kind = module.kind,
        name = module.name,
        kind_q = quote(&module.kind),
        version = module.version,
    )
}

/// One option in `DOCUMENTATION`, at a depth of indent.
fn doc_option(out: &mut String, opt: &Opt, depth: usize) {
    let pad = "  ".repeat(depth);
    let _ = writeln!(out, "{pad}{}:", opt.name);
    let _ = writeln!(out, "{pad}  description:");
    for text in &opt.description {
        let _ = writeln!(out, "{pad}    - {}", quote(text));
    }
    let _ = writeln!(out, "{pad}  type: {}", opt.ty.as_str());
    if let Some(elements) = opt.elements {
        let _ = writeln!(out, "{pad}  elements: {}", elements.as_str());
    }
    if opt.required {
        let _ = writeln!(out, "{pad}  required: true");
    }
    if !opt.options.is_empty() {
        let _ = writeln!(out, "{pad}  suboptions:");
        for sub in &opt.options {
            doc_option(out, sub, depth + 2);
        }
    }
}

/// One option in `OPTIONS`, at a depth of indent.
fn spec_option(out: &mut String, opt: &Opt, depth: usize) {
    let pad = "    ".repeat(depth);
    let field = opt
        .field
        .as_deref()
        .map_or_else(|| "None".to_owned(), quote);
    let _ = write!(
        out,
        "{pad}{}: {{\"field\": {field}, \"type\": {}",
        quote(&opt.name),
        quote(opt.ty.as_str())
    );
    if let Some(elements) = opt.elements {
        let _ = write!(out, ", \"elements\": {}", quote(elements.as_str()));
    }
    if opt.required {
        out.push_str(", \"required\": True");
    }
    if let Some(default) = &opt.device_default {
        let _ = write!(out, ", \"device_default\": {}", quote(default));
    }
    if opt.replace_only {
        out.push_str(", \"replace_only\": True");
    }
    if let Some(part) = &opt.part {
        let _ = write!(out, ", \"part\": {}", quote(part));
    }
    if opt.options.is_empty() {
        out.push_str("},\n");
    } else {
        out.push_str(", \"options\": {\n");
        for sub in &opt.options {
            spec_option(out, sub, depth + 1);
        }
        let _ = writeln!(out, "{pad}}}}},");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built() -> Options {
        let interface = Interface::built().unwrap_or_else(|conflict| panic!("{conflict}"));
        options(&interface).unwrap_or_else(|conflict| panic!("{conflict}"))
    }

    fn option<'o>(options: &'o [Opt], name: &str) -> Option<&'o Opt> {
        options.iter().find(|o| o.name == name)
    }

    #[test]
    fn the_pool_has_its_members_suboptions_and_no_default_or_device_field() {
        let options = built();
        assert!(options.digest.starts_with("sha256:"));
        let pool = options
            .modules
            .iter()
            .find(|m| &*m.kind == "ltm/pool")
            .unwrap();
        assert_eq!(pool.name, "ltm_pool");
        assert_eq!(pool.version, 1);
        let mode = option(&pool.options, "load_balancing_mode").unwrap();
        assert_eq!(mode.field.as_deref(), Some("load-balancing-mode"));
        assert_eq!(mode.ty, Type::Str);
        assert!(!mode.required);
        assert_eq!(mode.device_default.as_deref(), Some("round-robin"));
        assert!(
            mode.description[1].ends_with("The device uses V(round-robin) when nothing is set.")
        );
        let slow = option(&pool.options, "slow_ramp_time").unwrap();
        assert_eq!(slow.ty, Type::Int);
        let profiles = option(&pool.options, "profiles").unwrap();
        assert_eq!(
            (profiles.ty, profiles.elements),
            (Type::List, Some(Type::Str))
        );

        let members = option(&pool.options, "members").unwrap();
        assert_eq!(
            (members.ty.as_str(), members.elements.map(Type::as_str)),
            ("list", Some("dict"))
        );
        let key = &members.options[0];
        assert_eq!((key.name.as_str(), key.required), ("name", true));
        // The device sets `ephemeral`, so the module returns it.
        assert!(option(&members.options, "ephemeral").is_none());
        let address = option(&members.options, "address").unwrap();
        assert!(address.replace_only);
        assert_eq!(
            address.description.last().map(String::as_str),
            Some("Only a replacement of the object changes it.")
        );
        // A part keeps only `name`, so its field `state` is an option.
        assert!(option(&members.options, "state").is_some());
    }

    #[test]
    fn the_collection_has_a_module_and_an_action_for_each_kind() {
        let interface = Interface::built().unwrap();
        let files = files(&interface).unwrap();
        let pool = &files[std::path::Path::new("plugins/modules/ltm_pool.py")];
        assert!(pool.contains("module: ltm_pool\n"));
        assert!(pool.contains("KIND = \"ltm/pool\"\n"));
        assert!(pool.contains("\"part\": \"ltm/pool/members\""));
        assert!(pool.contains("\"load_balancing_mode\": {\"field\": \"load-balancing-mode\""));
        assert!(files.contains_key(std::path::Path::new("plugins/action/ltm_pool.py")));
        let catalogue = &files[std::path::Path::new("plugins/module_utils/_catalogue.py")];
        assert!(catalogue.contains(&format!("CATALOGUE = \"{}\"", interface.digest)));
        assert!(catalogue.contains("    \"ltm_pool\": \"ltm/pool\",\n"));
    }

    #[test]
    fn a_quoted_text_is_one_string_in_yaml_and_python() {
        assert_eq!(quote("a \"b\" c\\d\ne"), "\"a \\\"b\\\" c\\\\d\\ne\"");
        assert_eq!(quote("\u{1}"), "\"\\x01\"");
    }

    #[test]
    fn a_part_that_the_device_sets_is_no_option() {
        let options = built();
        let cert = options
            .modules
            .iter()
            .find(|m| &*m.kind == "sys/file/ssl-cert")
            .unwrap();
        assert!(option(&cert.options, "bundle_certificates").is_none());
        assert!(option(&cert.options, "fingerprint").is_none());
    }
}

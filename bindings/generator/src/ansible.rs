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
//! - A parts field is a list of dicts, with the key `name`, `state`, which
//!   adds or deletes the part, and a suboption for each field of the part kind.
//!   A field with one of these names gets the suffix `_value`.

use std::fmt::Write as _;

use bigip_control_generator::{Access, Field, Form, Interface, Kind, Shape};
use serde_yaml_ng::{Mapping, Value};

use crate::hosts::{self, Scope};

/// The names that a module and each of its parts keep: `name`, which
/// identifies the object or the part, `state`, the acceptance of a change that
/// cannot be undone, and the version of the secrets.
const RESERVED: &[&str] = &["name", "state", "accept_irreversible", "secret_version"];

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
    /// The module hides it, and gives the library a token for it.
    pub(crate) secret: bool,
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
            secret: false,
            description: vec!["The name of the part.".into()],
            options: Vec::new(),
            part: None,
        });
    }
    for field in hosts::fields(kind).iter().filter(|f| f.editable()) {
        let name = names.add(&field.id, hosts::field(&field.label, RESERVED))?;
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
            Form::Links | Form::List => (Type::List, Some(Type::Str), Vec::new(), None),
            // Ansible and the library both read a number in a text.
            Form::Integer if field.shape() == Shape::IntegerOrWord => {
                (Type::Str, None, Vec::new(), None)
            }
            Form::Integer => (Type::Int, None, Vec::new(), None),
            Form::Flag => (Type::Bool, None, Vec::new(), None),
            Form::Text
            | Form::Address
            | Form::Endpoint
            | Form::Network
            | Form::Target
            | Form::Link
            | Form::Monitors
            | Form::Block
            | Form::Blocks { .. }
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
            secret: field.secret,
            description: description(field, part),
            options,
            part: part_kind,
        });
    }
    Ok(out)
}

/// The paragraphs of the description of an option, in Ansible markup.
fn description(field: &Field, part: bool) -> Vec<String> {
    let mut text = vec![hosts::field_text(field)];
    if let Some(default) = &field.default {
        text.push(format!(
            "If the task does not give it, the module does not change it. \
             The device uses V({default}) when nothing is set."
        ));
    }
    if field.replace_only {
        text.push(if part {
            hosts::NEW_PART_ONLY.into()
        } else {
            "Only a replacement of the object changes it.".into()
        });
    }
    if field.secret {
        text.push(
            "The library sends it only through a connection that verifies the device, and the journal does not have it. \
             Give O(secret_version) with it."
                .into(),
        );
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
        let _ = writeln!(index, "{}: {},", quote(&module.name), quote(&module.kind));
        files.insert(
            format!("plugins/modules/{}.py", module.name).into(),
            render(module)?,
        );
        files.insert(
            format!("plugins/action/{}.py", module.name).into(),
            "# Generated by bigip-control-generate from the catalogue. Do not edit.\n\
             # SPDX-License-Identifier: MIT\n\
             \"\"\"The action of the module: it gives the module the key of its task.\"\"\"\n\
             \n\
             from ansible_collections.bitwisecook.bigip_control.plugins.plugin_utils.task import (\n    ActionModule,  # noqa: F401\n)\n"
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

/// A YAML mapping from pairs of a key and a value.
fn mapping<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Mapping(
        pairs
            .into_iter()
            .map(|(key, value)| (Value::from(key), value))
            .collect(),
    )
}

/// A YAML list of texts.
fn texts<'t>(items: impl IntoIterator<Item = &'t str>) -> Value {
    Value::Sequence(items.into_iter().map(Value::from).collect())
}

fn has_secret(options: &[Opt]) -> bool {
    options
        .iter()
        .any(|opt| opt.secret || has_secret(&opt.options))
}

/// The `DOCUMENTATION` of one module, as YAML.
fn documentation(module: &Module) -> Result<String, String> {
    let mut options = Mapping::new();
    options.insert(
        "name".into(),
        mapping([
            (
                "description",
                texts(["The path of the object, such as V(/Common/web)."]),
            ),
            ("type", "str".into()),
            ("required", true.into()),
        ]),
    );
    options.insert(
        "state".into(),
        doc_state(&[
            "V(present) makes the object have the options that the task gives. \
             V(absent) deletes it.",
        ]),
    );
    options.insert(
        "accept_irreversible".into(),
        mapping([
            (
                "description",
                texts([
                    "Accept a change that the library cannot undo, such as the delete of a pool with members. \
                     Without it, the library refuses that change.",
                ]),
            ),
            ("type", "bool".into()),
            ("default", false.into()),
        ]),
    );
    if has_secret(&module.options) {
        options.insert(
            "secret_version".into(),
            mapping([
                (
                    "description",
                    texts([
                        "The version of the secrets that the task gives, such as C(2026-07). The task needs it with a secret.",
                        "The device never shows a secret, so the module cannot compare it. It sends a secret again when the version changes, or when the journal does not show that the device got this version.",
                    ]),
                ),
                ("type", "str".into()),
            ]),
        );
    }
    for opt in &module.options {
        options.insert(opt.name.as_str().into(), doc_option(opt));
    }
    let manages = format!("Manages one object of the kind C({}).", module.kind);
    let documentation = mapping([
        ("module", module.name.as_str().into()),
        ("short_description", module.short.as_str().into()),
        (
            "description",
            texts([
                module.description.as_str(),
                &manages,
                "The module manages only the options that the task gives. \
                 An option that the task does not give keeps its value on the device.",
                "In check mode, the module gives the preview of the change and sends nothing.",
            ]),
        ),
        ("version_added", "0.1.0".into()),
        ("author", texts(["bigip-control"])),
        (
            "extends_documentation_fragment",
            texts([format!("{COLLECTION}.connection").as_str()]),
        ),
        (
            "attributes",
            mapping([
                ("check_mode", mapping([("support", "full".into())])),
                ("diff_mode", mapping([("support", "full".into())])),
            ]),
        ),
        ("options", Value::Mapping(options)),
    ]);
    let doc = serde_yaml_ng::to_string(&documentation)
        .map_err(|error| format!("{}: DOCUMENTATION: {error}", module.name))?;
    if doc.contains("\"\"\"") {
        return Err(format!(
            "{}: DOCUMENTATION has three quotes, which end its Python string",
            module.name
        ));
    }
    Ok(doc)
}

/// The text of one module.
fn render(module: &Module) -> Result<String, String> {
    let doc = documentation(module)?;
    let mut spec = String::new();
    for opt in &module.options {
        spec_option(&mut spec, opt);
    }
    Ok(format!(
        "#!/usr/bin/python\n\
         # Generated by bigip-control-generate from the catalogue. Do not edit.\n\
         # SPDX-License-Identifier: MIT\n\
         \n\
         from __future__ import annotations\n\
         \n\
         DOCUMENTATION = r\"\"\"\n{doc}\"\"\"\n\
         \n\
         EXAMPLES = r\"\"\"\n\
         # This task manages one object. It changes only the options that you give.\n\
         - name: Manage {kind} /Common/example\n  \
         {COLLECTION}.{name}:\n    \
         # Give the full path of the object.\n    \
         name: /Common/example\n    \
         # This variable has the address, the account and the journal of the device.\n    \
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
    ))
}

/// The option `state` in `DOCUMENTATION`. The runtime of the collection adds it
/// to the `argument_spec` of the module and of each part.
fn doc_state(description: &[&str]) -> Value {
    mapping([
        ("description", texts(description.iter().copied())),
        ("type", "str".into()),
        ("choices", texts(["present", "absent"])),
        ("default", "present".into()),
    ])
}

/// One option in `DOCUMENTATION`.
fn doc_option(opt: &Opt) -> Value {
    let mut out = Mapping::new();
    out.insert(
        "description".into(),
        texts(opt.description.iter().map(String::as_str)),
    );
    out.insert("type".into(), opt.ty.as_str().into());
    if let Some(elements) = opt.elements {
        out.insert("elements".into(), elements.as_str().into());
    }
    if opt.required {
        out.insert("required".into(), true.into());
    }
    if !opt.options.is_empty() {
        let mut suboptions: Mapping = opt
            .options
            .iter()
            .map(|sub| (Value::from(sub.name.as_str()), doc_option(sub)))
            .collect();
        if opt.part.is_some() {
            suboptions.insert(
                "state".into(),
                doc_state(&[
                    "V(present) adds the part, or gives it the options of the task. \
                     V(absent) deletes it.",
                    "A part that the task does not list does not change.",
                ]),
            );
        }
        out.insert("suboptions".into(), Value::Mapping(suboptions));
    }
    Value::Mapping(out)
}

/// One option in `OPTIONS`. Ruff gives the dict its lines.
fn spec_option(out: &mut String, opt: &Opt) {
    let field = opt
        .field
        .as_deref()
        .map_or_else(|| "None".to_owned(), quote);
    let _ = write!(
        out,
        "{}: {{\"field\": {field}, \"type\": {}",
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
    if opt.secret {
        out.push_str(", \"secret\": True");
    }
    if let Some(part) = &opt.part {
        let _ = write!(out, ", \"part\": {}", quote(part));
    }
    if opt.options.is_empty() {
        out.push_str("},\n");
    } else {
        out.push_str(", \"options\": {\n");
        for sub in &opt.options {
            spec_option(out, sub);
        }
        out.push_str("}},\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built() -> Options {
        let interface = Interface::without_blocks();
        options(&interface).unwrap_or_else(|conflict| panic!("{conflict}"))
    }

    fn option<'o>(options: &'o [Opt], name: &str) -> Option<&'o Opt> {
        options.iter().find(|o| o.name == name)
    }

    #[test]
    fn a_secret_is_marked_and_a_virtual_server_has_a_list_of_profiles() {
        let interface = Interface::without_blocks();
        let find = |id: &str| {
            let kind = interface.kind(id).unwrap();
            options_of(&interface, kind, false).unwrap()
        };
        let client = find("ltm/profile/client-ssl");
        assert!(option(&client, "passphrase").unwrap().secret);
        assert!(!option(&client, "ciphers").unwrap().secret);
        let virtual_server = find("ltm/virtual");
        let rules = option(&virtual_server, "rules").unwrap();
        assert_eq!((rules.ty, rules.elements), (Type::List, Some(Type::Str)));
        let profiles = option(&virtual_server, "profiles").unwrap();
        assert_eq!(profiles.elements, Some(Type::Dict));
        assert!(option(&profiles.options, "context").is_some());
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
        // The planner cannot read this field back, so no option offers it.
        assert!(option(&pool.options, "profiles").is_none());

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
            Some(hosts::NEW_PART_ONLY)
        );
        // The option `state` adds or deletes the member. The planner cannot
        // read the field of that name.
        assert!(option(&members.options, "state_value").is_none());
    }

    #[test]
    fn the_collection_has_a_module_and_an_action_for_each_kind() {
        let interface = Interface::without_blocks();
        let files = files(&interface).unwrap();
        let pool = &files[std::path::Path::new("plugins/modules/ltm_pool.py")];
        assert!(pool.contains("module: ltm_pool\n"));
        assert!(pool.contains("KIND = \"ltm/pool\"\n"));
        assert!(pool.contains("\"part\": \"ltm/pool/members\""));
        assert_eq!(pool.matches("default: present\n").count(), 2);
        assert_eq!(pool.matches("  accept_irreversible:\n").count(), 1);
        assert!(pool.contains("\"load_balancing_mode\": {\"field\": \"load-balancing-mode\""));
        assert!(files.contains_key(std::path::Path::new("plugins/action/ltm_pool.py")));
        let catalogue = &files[std::path::Path::new("plugins/module_utils/_catalogue.py")];
        assert!(catalogue.contains(&format!("CATALOGUE = \"{}\"", interface.digest)));
        assert!(catalogue.contains("\"ltm_pool\": \"ltm/pool\",\n"));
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

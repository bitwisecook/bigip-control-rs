// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Ansible options of each kind that the library can manage, from the
//! compiled catalogue: the `argument_spec` and the options of
//! `DOCUMENTATION`.
//!
//! This is the form that a renderer reads. The design does not name the file
//! format or the folder of the options yet, so nothing writes it.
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

use bigip_control_interface::{Access, Field, Form, Interface, Kind};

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
    /// The short description.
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
        });
    }
    for field in kind.fields.iter().filter(|f| f.editable()) {
        let name = names.add(&field.id, hosts::field(&field.id, reserved))?;
        let (ty, elements, options) = match field.form {
            Form::Parts => {
                let part = hosts::part(interface, field)?;
                if part.access != Access::Manage {
                    continue;
                }
                (
                    Type::List,
                    Some(Type::Dict),
                    options_of(interface, part, true)?,
                )
            }
            Form::Links => (Type::List, Some(Type::Str), Vec::new()),
            Form::Integer => (Type::Int, None, Vec::new()),
            Form::Flag => (Type::Bool, None, Vec::new()),
            Form::Text
            | Form::Address
            | Form::Endpoint
            | Form::Network
            | Form::Link
            | Form::Monitors
            | Form::Code
            | Form::Structure => (Type::Str, None, Vec::new()),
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

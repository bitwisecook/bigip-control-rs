// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The interface of the generated classes.
//!
//! It reads the compiled catalogue, and no other file, and gives each module,
//! each kind and each field with its name in each language. The generators of
//! every binding, and the bindings that build their classes at run time, use
//! these names, so one set of rules names an item in every language.
//!
//! - A class has the `PascalCase` of the kind without its module: `ltm/pool`
//!   is `Pool` in the module `ltm`. Go has one package, so it adds the module:
//!   `LtmPool`.
//! - A class with the name of a type of the runtime, such as `Device`, gets
//!   the suffix `Object`.
//! - A field with the name of a member of a generated class, such as `name`,
//!   gets the suffix `_value`. A reserved word follows the rule of its
//!   language, such as `class_` in Python.
//! - Two names that are the same without case, `_` and `-` are a conflict, and
//!   [`Interface::new`] fails.

use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
    fmt::Write as _,
};

use bigip_object::catalogue::{Catalogue, FieldEntry, KindEntry};

pub mod format;
mod names;

pub use names::Language;

/// What a program can do with the objects of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    /// A reviewed kind: read, then change through a transaction.
    Manage,
    /// A kind with captured fields: read only.
    Read,
    /// A kind with no fields: a link can name it.
    Refer,
}

impl Access {
    /// The name in the generated reference.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manage => "manage",
            Self::Read => "read",
            Self::Refer => "refer",
        }
    }
}

/// The form of a field, which gives its type in each language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Text.
    Text,
    /// A signed 64-bit integer.
    Integer,
    /// True or false.
    Flag,
    /// An IP address with a route domain.
    Address,
    /// An address and a port.
    Endpoint,
    /// An address and a prefix.
    Network,
    /// A link to one object.
    Link,
    /// Links to objects.
    Links,
    /// The monitor rule of a pool or a member.
    Monitors,
    /// The parts of the object, such as the members of a pool.
    Parts,
    /// Source code, such as an iRule.
    Code,
    /// A structure that the model keeps as text.
    Structure,
}

impl Form {
    fn of(form: &str) -> Option<Self> {
        Some(match form {
            "text" => Self::Text,
            "integer" => Self::Integer,
            "flag" => Self::Flag,
            "address" => Self::Address,
            "endpoint" => Self::Endpoint,
            "network" => Self::Network,
            "link" => Self::Link,
            "links" => Self::Links,
            "monitors" => Self::Monitors,
            "parts" => Self::Parts,
            "code" => Self::Code,
            "structure" => Self::Structure,
            _ => return None,
        })
    }

    /// The name in the catalogue.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Integer => "integer",
            Self::Flag => "flag",
            Self::Address => "address",
            Self::Endpoint => "endpoint",
            Self::Network => "network",
            Self::Link => "link",
            Self::Links => "links",
            Self::Monitors => "monitors",
            Self::Parts => "parts",
            Self::Code => "code",
            Self::Structure => "structure",
        }
    }
}

/// One field of a kind.
#[derive(Clone, Debug)]
pub struct Field {
    /// The name in an observation and in an edit, such as `default-pool`.
    pub id: Box<str>,
    /// The catalogue name, which gives the names in each language. It is the
    /// `id`, except for source code: the kind names it, such as `definition`,
    /// and each observation has it as `code`.
    pub label: Box<str>,
    /// The form.
    pub form: Form,
    /// The kinds that a link can name, or the kind of the parts.
    pub to: Vec<Box<str>>,
    /// The value that the device uses when nothing is set.
    pub default: Option<Box<str>>,
    /// The name to show.
    pub display: Option<Box<str>>,
    /// One sentence about the field.
    pub summary: Option<Box<str>>,
    /// The unit, such as `seconds`.
    pub unit: Option<Box<str>>,
    /// The device sets it, so a program only reads it.
    pub device: bool,
    /// Only a replacement of the object can change it.
    pub replace_only: bool,
    /// A pack reviewed it.
    pub reviewed: bool,
}

impl Field {
    fn of(entry: &FieldEntry) -> Option<Self> {
        if entry.name.starts_with('/') {
            return None;
        }
        let form = Form::of(&entry.form)?;
        Some(Self {
            id: if form == Form::Code {
                bigip_adaptor::CODE.into()
            } else {
                entry.name.clone()
            },
            label: entry.name.clone(),
            form,
            to: entry
                .to
                .iter()
                .filter(|kind| !kind.ends_with('*'))
                .cloned()
                .collect(),
            default: entry.default.clone(),
            display: entry.display.clone(),
            summary: entry.summary.clone(),
            unit: entry.unit.clone(),
            device: entry.device,
            replace_only: entry.replace_only,
            reviewed: entry.reviewed,
        })
    }

    /// The name of the field in a language.
    #[must_use]
    pub fn name(&self, language: Language) -> String {
        names::field(language, &self.label)
    }

    /// The name of the method of an edit class that clears the field.
    #[must_use]
    pub fn clear_name(&self, language: Language) -> String {
        names::field(language, &format!("clear-{}", self.label))
    }

    /// The text of its documentation: the display name, the summary, the
    /// unit, the default and the facts of the device.
    #[must_use]
    pub fn doc(&self) -> String {
        let mut text = self.display.as_deref().unwrap_or(&self.label).to_owned();
        if !text.ends_with(['.', '?', '!']) {
            text.push('.');
        }
        if let Some(summary) = &self.summary {
            text.push(' ');
            text.push_str(summary);
        }
        if let Some(unit) = &self.unit {
            let _ = write!(text, " Unit: {unit}.");
        }
        if let Some(default) = &self.default {
            let _ = write!(text, " Default: ``{default}``.");
        }
        if self.device {
            text.push_str(" The device sets it.");
        }
        if self.replace_only {
            text.push_str(" Only a replacement of the object changes it.");
        }
        text
    }

    /// True when an edit class can change the field.
    #[must_use]
    pub const fn editable(&self) -> bool {
        !self.device
    }
}

/// One kind of object.
#[derive(Clone, Debug)]
pub struct Kind {
    /// The ID, such as `ltm/pool`.
    pub id: Box<str>,
    /// The module, such as `ltm`.
    pub module: Box<str>,
    /// What a program can do with it.
    pub access: Access,
    /// The name to show.
    pub display: Option<Box<str>>,
    /// One sentence about the kind.
    pub summary: Option<Box<str>>,
    /// The kind that owns its objects, such as the pool of a member.
    pub part_of: Option<Box<str>>,
    /// The schema version.
    pub version: u32,
    /// The fields, in their order.
    pub fields: Vec<Field>,
}

impl Kind {
    fn of(entry: &KindEntry) -> Self {
        let mut fields: Vec<Field> = entry.fields.iter().filter_map(Field::of).collect();
        for field in &mut fields {
            if bigip_adaptor::has_no_fixed_default(&entry.id, &field.id) {
                field.default = None;
            }
            if let Some(default) = bigip_adaptor::corrected_default(&entry.id, &field.id) {
                field.default = Some(default.into());
            }
        }
        let access = if entry.reviewed {
            Access::Manage
        } else if fields.is_empty() {
            Access::Refer
        } else {
            Access::Read
        };
        Self {
            module: module_of(&entry.id).into(),
            id: entry.id.clone(),
            access,
            display: entry.display.clone(),
            summary: entry.summary.clone(),
            part_of: entry.part_of.clone(),
            version: entry.version,
            fields,
        }
    }

    /// The name of the class in a language.
    #[must_use]
    pub fn class(&self, language: Language) -> String {
        names::class(language, &self.id)
    }

    /// The text of its documentation.
    #[must_use]
    pub fn doc(&self) -> String {
        let mut text = self.display.as_deref().unwrap_or(&self.id).to_owned();
        text.push('.');
        if let Some(summary) = &self.summary {
            text.push(' ');
            text.push_str(summary);
        }
        let _ = write!(
            text,
            "\n\nKind ``{}``. Access: {}.",
            self.id,
            self.access.as_str()
        );
        text
    }
}

/// The kinds of one module.
#[derive(Clone, Debug)]
pub struct Module {
    /// The name, such as `ltm`.
    pub name: Box<str>,
    /// Its kinds, in the order of their IDs.
    pub kinds: Vec<Kind>,
}

impl Module {
    /// The name of the module in a language.
    #[must_use]
    pub fn name(&self, language: Language) -> String {
        names::module(language, &self.name)
    }
}

/// The name of a module of the catalogue, such as `live-update`, in a
/// language.
#[must_use]
pub fn module_name(language: Language, module: &str) -> String {
    names::module(language, module)
}

/// The interface of every kind in the catalogue.
#[derive(Clone, Debug)]
pub struct Interface {
    /// The digest of the catalogue, as `sha256:` and hex.
    pub digest: String,
    /// The modules, in the order of their names.
    pub modules: Vec<Module>,
}

/// Two items that have the same name in a language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The language.
    pub language: Language,
    /// Where the names are, such as `ltm` or `ltm/pool`.
    pub scope: String,
    /// The two items.
    pub items: (String, String),
    /// The name that they share.
    pub name: String,
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?}: in {}, {} and {} are both {}",
            self.language, self.scope, self.items.0, self.items.1, self.name
        )
    }
}

impl std::error::Error for Conflict {}

fn module_of(kind: &str) -> &str {
    kind.split_once('/').map_or(kind, |(module, _)| module)
}

impl Interface {
    /// The interface of the catalogue that this library was built with,
    /// checked in every language.
    ///
    /// # Errors
    /// Two items with the same name in a language.
    pub fn built() -> Result<Self, Conflict> {
        Self::new(bigip_adaptor::catalogue())
    }

    /// The interface of the catalogue that this library was built with,
    /// checked in one language. A binding that builds its classes at run
    /// time uses it: the generator checks every language at build time.
    ///
    /// # Errors
    /// Two items with the same name in the language.
    pub fn built_for(language: Language) -> Result<Self, Conflict> {
        let interface = Self::unchecked(bigip_adaptor::catalogue());
        interface.check(language)?;
        Ok(interface)
    }

    /// The interface of a catalogue, checked in every language.
    ///
    /// # Errors
    /// Two items with the same name in a language.
    pub fn new(catalogue: &Catalogue) -> Result<Self, Conflict> {
        let interface = Self::unchecked(catalogue);
        for language in Language::ALL {
            interface.check(language)?;
        }
        Ok(interface)
    }

    fn unchecked(catalogue: &Catalogue) -> Self {
        let entries = catalogue.kinds();
        // An alias names the objects of another kind, so it has no class.
        let aliases: std::collections::BTreeSet<&str> = entries
            .iter()
            .flat_map(|entry| entry.aliases.iter().map(|alias| &**alias))
            .collect();
        let mut modules: BTreeMap<Box<str>, Vec<Kind>> = BTreeMap::new();
        for entry in &entries {
            // A family, such as `ltm/monitor/*`, is not a kind of object.
            if entry.id.ends_with('*') || aliases.contains(&*entry.id) {
                continue;
            }
            let kind = Kind::of(entry);
            modules.entry(kind.module.clone()).or_default().push(kind);
        }
        Self {
            digest: format!("sha256:{}", catalogue.digest()),
            modules: modules
                .into_iter()
                .map(|(name, mut kinds)| {
                    kinds.sort_by(|a, b| a.id.cmp(&b.id));
                    Module { name, kinds }
                })
                .collect(),
        }
    }

    /// The module with a catalogue name, such as `ltm`.
    #[must_use]
    pub fn module(&self, name: &str) -> Option<&Module> {
        self.modules.iter().find(|m| &*m.name == name)
    }

    /// The kind with an ID.
    #[must_use]
    pub fn kind(&self, id: &str) -> Option<&Kind> {
        let module = self.modules.iter().find(|m| *m.name == *module_of(id))?;
        module.kinds.iter().find(|k| &*k.id == id)
    }

    /// The number of kinds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.modules.iter().map(|m| m.kinds.len()).sum()
    }

    /// True if there is no kind.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn check(&self, language: Language) -> Result<(), Conflict> {
        let mut modules = Names::new(language, "the modules".into());
        // Go has one package, so its classes share one scope.
        let mut shared = Names::new(language, "the package".into());
        for module in &self.modules {
            modules.add(&module.name, module.name(language))?;
            let mut classes = Names::new(language, module.name.to_string());
            for kind in &module.kinds {
                let class = kind.class(language);
                if language.one_scope() {
                    shared.add(&kind.id, class)?;
                } else {
                    classes.add(&kind.id, class)?;
                }
                let mut fields = Names::new(language, kind.id.to_string());
                for member in names::members(language) {
                    fields.add(&format!("member {member}"), member.clone())?;
                }
                for field in &kind.fields {
                    fields.add(&field.id, field.name(language))?;
                }
                if kind.access == Access::Manage {
                    // The edit class has a method that clears each field.
                    for field in kind.fields.iter().filter(|f| f.editable()) {
                        if field.form != Form::Parts {
                            let clear = format!("clear of {}", field.id);
                            fields.add(&clear, field.clear_name(language))?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// A name without case, `_` and `-`, as the conflict check compares it.
pub(crate) fn fold(name: &str) -> String {
    name.chars()
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The names of one scope, compared without case, `_` and `-`.
struct Names {
    language: Language,
    scope: String,
    seen: BTreeMap<String, String>,
}

impl Names {
    fn new(language: Language, scope: String) -> Self {
        Self {
            language,
            scope,
            seen: BTreeMap::new(),
        }
    }

    fn add(&mut self, item: &str, name: String) -> Result<(), Conflict> {
        let folded = fold(&name);
        match self.seen.entry(folded) {
            Entry::Vacant(slot) => {
                slot.insert(item.to_owned());
                Ok(())
            }
            Entry::Occupied(slot) => Err(Conflict {
                language: self.language,
                scope: self.scope.clone(),
                items: (slot.get().clone(), item.to_owned()),
                name,
            }),
        }
    }
}

#[cfg(test)]
mod tests;

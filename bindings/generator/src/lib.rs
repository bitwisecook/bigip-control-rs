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
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    fmt,
    fmt::Write as _,
};

use bigip_adaptor::codec::{read_entries, text_entries};
use bigip_call::secret::{is_secret, is_secret_field};
use bigip_object::{
    Form as Planned, KindSchema,
    catalogue::{Catalogue, FieldEntry, KindEntry},
};

/// What each word of a [`Form::List`] is.
pub use bigip_object::Item;

pub mod documents;
pub mod format;
mod names;
mod shape;

pub use names::Language;
pub use shape::Shape;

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
    /// Where a monitor sends its probes, with `*` for a part of the member.
    Target,
    /// A link to one object.
    Link,
    /// Links to objects.
    Links,
    /// A list of words that name no object. The field says what each one is.
    List,
    /// The monitor rule of a pool or a member.
    Monitors,
    /// The parts of the object, such as the members of a pool.
    Parts,
    /// One nested block, such as the `explicit-proxy` of an HTTP profile.
    Block,
    /// A list of nested blocks.
    Blocks {
        /// Each block has a name. A block without one is known by its position.
        named: bool,
    },
    /// Source code, such as an iRule.
    Code,
    /// A structure that the model keeps as text.
    Structure,
}

impl Form {
    fn of(form: &str) -> Option<Self> {
        Some(match form {
            "text" => Self::Text,
            "integer" | "time" => Self::Integer,
            "flag" => Self::Flag,
            "address" => Self::Address,
            "endpoint" => Self::Endpoint,
            "network" => Self::Network,
            "target" => Self::Target,
            "link" => Self::Link,
            "links" => Self::Links,
            "list" => Self::List,
            "monitors" => Self::Monitors,
            "parts" => Self::Parts,
            "code" => Self::Code,
            "structure" => Self::Structure,
            _ => return None,
        })
    }

    /// The value has fields of its own, which the class of its kind reads.
    #[must_use]
    pub const fn is_nested(self) -> bool {
        matches!(self, Self::Parts | Self::Block | Self::Blocks { .. })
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
            Self::Target => "target",
            Self::Link => "link",
            Self::Links => "links",
            Self::List => "list",
            Self::Monitors => "monitors",
            Self::Parts => "parts",
            Self::Block => "block",
            Self::Blocks { .. } => "blocks",
            Self::Code => "code",
            Self::Structure => "structure",
        }
    }
}

/// The words that a field accepts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    /// Each word, in the order of the catalogue.
    pub known: Vec<Box<str>>,
    /// The catalogue says that the field accepts no other value. A read can still
    /// give a new word of a later version, so only an edit is limited to the
    /// known words.
    pub closed: bool,
}

/// The words that a language can tell apart by a name. The sources of `sys
/// log-config filter` are `firewall-fqdn` and also `firewall-FQDN`: the second
/// one stays a text that a program can read and write.
fn distinct(words: impl Iterator<Item = Box<str>>) -> Vec<Box<str>> {
    let mut names = std::collections::BTreeSet::new();
    words
        .filter(|word| names.insert(constant_name(word)))
        .collect()
}

impl Words {
    /// The word that means true and the word that means false, if the field is
    /// a switch. Each language gives it as its boolean.
    #[must_use]
    pub fn switch(&self) -> Option<(&'static str, &'static str)> {
        let has = |word: &str| self.known.iter().any(|known| **known == *word);
        [("enabled", "disabled"), ("yes", "no"), ("true", "false")]
            .into_iter()
            .find(|(on, off)| self.closed && self.known.len() == 2 && has(on) && has(off))
    }
}

/// One field of a kind.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact of the catalogue about one field, not a state"
)]
#[derive(Clone, Debug)]
pub struct Field {
    /// The name in an observation and in an edit, such as `default-pool`.
    pub id: Box<str>,
    /// The catalogue name, which gives the names in each language. It is the
    /// `id`, except for source code and for the end of the validity of a
    /// certificate. The kind names its code, such as `definition`, and each
    /// observation has it as `code`.
    pub label: Box<str>,
    /// The form.
    pub form: Form,
    /// The kinds that a link can name, or the kind of the parts. A family,
    /// such as `ltm/profile/*`, is here as each of its kinds.
    pub to: Vec<Box<str>>,
    /// The kind selected by a compatibility projection of a multi-kind link.
    pub filter: Option<Box<str>>,
    /// The link of each part to the object that it is named after, such as the
    /// `profile` of an entry in the profiles of a virtual server. A class then
    /// gives the profiles themselves, and has the entries with its links.
    pub through: Option<Box<str>>,
    /// What each word of a [`Form::List`] is.
    pub items: Item,
    /// The words that the field accepts, such as `indefinite` beside an
    /// integer.
    pub words: Words,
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
    /// No lab result shows yet that BIG-IP keeps a change of it.
    pub unproven_write: bool,
    /// Only a replacement of the object can change it.
    pub replace_only: bool,
    /// A pack reviewed it.
    pub reviewed: bool,
    /// No read gives its value, and an edit sets it from a token.
    pub secret: bool,
}

impl Field {
    /// A field with a name and a form, and no other facts.
    #[must_use]
    pub fn new(name: &str, form: Form) -> Self {
        Self {
            id: name.into(),
            label: name.into(),
            form,
            to: vec![],
            filter: None,
            through: None,
            items: Item::Text,
            words: Words::default(),
            default: None,
            display: None,
            summary: None,
            unit: None,
            device: false,
            unproven_write: false,
            replace_only: false,
            reviewed: true,
            secret: is_secret_field(name),
        }
    }

    /// A field that only the schema of the core has.
    fn planned(field: &bigip_object::Field, kinds: &Kinds) -> Option<Self> {
        let (form, to): (_, &[bigip_object::Kind]) = match &field.form {
            Planned::Text => (Form::Text, &[]),
            Planned::Integer | Planned::Time => (Form::Integer, &[]),
            Planned::Flag => (Form::Flag, &[]),
            Planned::Address => (Form::Address, &[]),
            Planned::Endpoint(to) => (Form::Endpoint, to),
            Planned::Network => (Form::Network, &[]),
            Planned::Target => (Form::Target, &[]),
            Planned::Link(to) => (Form::Link, to),
            Planned::Links(to) => (Form::Links, to),
            Planned::List(_) => (Form::List, &[]),
            Planned::Monitors(to) => (Form::Monitors, to),
            Planned::Parts(to) => (Form::Parts, std::slice::from_ref(to)),
            Planned::Block(_) | Planned::Blocks(_) if !kinds.blocks => return None,
            Planned::Block(to) => (Form::Block, std::slice::from_ref(to)),
            Planned::Blocks(to) => {
                let known = bigip_adaptor::schema().get(to);
                let named = known.is_some_and(|known| known.key.is_some());
                (Form::Blocks { named }, std::slice::from_ref(to))
            }
        };
        let to: Vec<Box<str>> = to.iter().map(|kind| kind.path().into()).collect();
        let known = distinct(field.keywords.iter().map(|word| (**word).into()));
        Some(Self {
            to: family(&to, kinds),
            items: match field.form {
                Planned::List(items) => items,
                _ => Item::Text,
            },
            words: Words {
                known,
                closed: field.closed,
            },
            default: field.omitted.as_deref().map(Into::into),
            device: field.device,
            // The library cannot change a nested block yet.
            unproven_write: field.unproven_write || field.form.block().is_some(),
            replace_only: field.fixed,
            unit: (field.form == Planned::Time).then(|| shape::SINCE_1970.into()),
            ..Self::new(&field.name, form)
        })
    }

    fn of(kind: &str, entry: &FieldEntry, kinds: &Kinds) -> Option<Self> {
        if entry.name.starts_with('/') || *entry.name == *NAMELESS {
            return None;
        }
        let form = Form::of(&entry.form)?;
        Some(Self {
            id: if form == Form::Code {
                bigip_adaptor::CODE.into()
            } else {
                entry.name.clone()
            },
            label: label(kind, &entry.name).into(),
            form,
            to: family(&entry.to, kinds),
            filter: None,
            through: None,
            items: entry
                .items
                .as_deref()
                .and_then(Item::named)
                .unwrap_or_default(),
            words: Words {
                known: distinct(entry.keywords.iter().cloned()),
                closed: entry.closed,
            },
            default: entry.default.clone(),
            display: entry.display.clone(),
            summary: entry.summary.clone(),
            unit: match &*entry.form {
                "time" => Some(shape::SINCE_1970.into()),
                _ => entry.unit.clone(),
            },
            device: entry.device,
            unproven_write: entry.unproven_write,
            replace_only: entry.replace_only,
            reviewed: entry.reviewed,
            secret: is_secret(kind, &entry.name),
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
        !self.device && !self.unproven_write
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
    /// The ID of one object. The ID of a part is often in the plural, because
    /// it names the whole list: `ltm/pool/members` gives `ltm/pool/member`.
    pub(crate) one: Box<str>,
}

impl Kind {
    fn of(entry: &KindEntry, kinds: &Kinds) -> Self {
        let mut fields: Vec<Field> = entry
            .fields
            .iter()
            .filter_map(|field| Field::of(&entry.id, field, kinds))
            .collect();
        if let Some(schema) = bigip_adaptor::schema().get(&bigip_object::Kind::new(&entry.id)) {
            add_planned(&mut fields, schema, kinds);
        }
        add_entries(&mut fields, &entry.id, kinds);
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
            one: entry.id.clone(),
        }
    }

    /// The kind of an entry that only the core knows.
    fn part(id: &str, managed: bool, kinds: &Kinds) -> Self {
        let mut fields = vec![];
        if let Some(schema) = bigip_adaptor::schema().get(&bigip_object::Kind::new(id)) {
            add_planned(&mut fields, schema, kinds);
            // The name of a block is the word that its key gives.
            fields.retain(|field| *field.id != *"name" || schema.key.as_deref() != Some("name"));
        }
        Self {
            id: id.into(),
            module: module_of(id).into(),
            access: if managed {
                Access::Manage
            } else {
                Access::Read
            },
            display: None,
            summary: None,
            part_of: id.rsplit_once('/').map(|(owner, _)| owner.into()),
            version: 1,
            fields,
            one: id.into(),
        }
    }

    /// The name of the class in a language.
    #[must_use]
    pub fn class(&self, language: Language) -> String {
        names::class(language, &self.one)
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

/// The ID with each segment that names a list of parts in the singular.
fn one_of(id: &str, parts: &BTreeSet<Box<str>>) -> Box<str> {
    let mut out = String::with_capacity(id.len());
    let mut end = 0;
    for segment in id.split('/') {
        if end > 0 {
            out.push('/');
            end += 1;
        }
        end += segment.len();
        if parts.contains(&id[..end]) {
            out.push_str(&names::singular(segment));
        } else {
            out.push_str(segment);
        }
    }
    out.into()
}

/// Adds the fields that the core reads and the catalogue does not have, and the
/// links that the catalogue has only as text, such as the address translation of
/// a virtual server.
/// The kinds that have a class.
struct Kinds<'k> {
    ids: BTreeSet<&'k str>,
    /// The nested blocks have a class too.
    blocks: bool,
}

impl Kinds<'_> {
    fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }
}

fn add_planned(fields: &mut Vec<Field>, schema: &KindSchema, kinds: &Kinds) {
    for planned in schema.fields.iter().filter(|f| *f.name != *NAMELESS) {
        let Some(planned) = Field::planned(planned, kinds) else {
            continue;
        };
        let link = matches!(planned.form, Form::Link | Form::Links);
        let nested = planned.form.is_nested();
        match fields.iter_mut().find(|field| field.id == planned.id) {
            None => fields.push(planned),
            Some(field)
                if (link || nested) && field.form == Form::Text
                    || nested && field.form == Form::Structure =>
            {
                field.form = planned.form;
                field.to = planned.to;
                field.words = planned.words;
                field.unproven_write |= planned.unproven_write;
            }
            Some(_) => {}
        }
    }
}

/// Makes parts of the entries that the catalogue does not have, or has only as
/// text, such as the profiles of a virtual server.
fn add_entries(fields: &mut Vec<Field>, kind: &str, kinds: &Kinds) {
    let kind = bigip_object::Kind::new(kind);
    for (name, part) in text_entries(&kind).chain(read_entries(&kind)) {
        let part: Box<str> = part.path().into();
        if !kinds.contains(&part) {
            continue;
        }
        let mut parts = Field::new(name, Form::Parts);
        parts.through = bigip_adaptor::schema()
            .get(&bigip_object::Kind::new(&part))
            .and_then(bigip_adaptor::linked)
            .map(|link| (*link.name).into());
        parts.to = vec![part];
        match fields.iter_mut().find(|field| *field.id == *name) {
            Some(field) => {
                parts.display = field.display.take();
                parts.summary = field.summary.take();
                *field = parts;
            }
            None => fields.push(parts),
        }
    }
}

/// The kinds of the nested blocks in some kinds, at each depth. The second set
/// has the kinds whose field holds one block, not a list.
fn blocks_in(mut open: Vec<Box<str>>) -> (BTreeSet<Box<str>>, BTreeSet<Box<str>>) {
    let (mut all, mut single) = (BTreeSet::new(), BTreeSet::new());
    while let Some(owner) = open.pop() {
        let known = bigip_adaptor::schema().get(&bigip_object::Kind::new(&owner));
        for field in known.into_iter().flat_map(|known| &known.fields) {
            let Some(block) = field.form.block() else {
                continue;
            };
            let block: Box<str> = block.path().into();
            if matches!(field.form, Planned::Block(_)) {
                single.insert(block.clone());
            }
            if all.insert(block.clone()) {
                open.push(block);
            }
        }
    }
    (all, single)
}

/// The name that a field has in every language. The end of the validity of a
/// certificate has the X.509 name, as its start has.
fn label<'n>(kind: &str, name: &'n str) -> &'n str {
    match name {
        "expiration-date" if kind.contains("ssl-cert") => "not-after",
        _ => name,
    }
}

/// Each kind that a list of kinds and families names, once and in order.
fn family(to: &[Box<str>], kinds: &Kinds) -> Vec<Box<str>> {
    let mut out: Vec<Box<str>> = vec![];
    for name in to {
        let prefix = name.strip_suffix('*');
        let named = kinds.ids.iter().filter(|kind| match prefix {
            Some(prefix) => kind.strip_prefix(prefix).is_some_and(|k| !k.contains('/')),
            None => **kind == &**name,
        });
        for kind in named {
            if !out.iter().any(|known| **known == **kind) {
                out.push((*kind).into());
            }
        }
    }
    out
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

/// The name of a constant for a word of a field, such as `ROUND_ROBIN`.
#[must_use]
pub fn constant_name(word: &str) -> String {
    names::constant(word)
}

/// The name of a field, or of a word, in a language.
#[must_use]
pub fn field_name(language: Language, id: &str) -> String {
    names::field(language, id)
}

/// The class name of a path in a language, as a kind of that path has it.
#[must_use]
pub fn class_name(language: Language, path: &str) -> String {
    names::class(language, path)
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

/// The name that the public reference gives to a few values that have none.
const NAMELESS: &str = "null";

fn module_of(kind: &str) -> &str {
    kind.split_once('/').map_or(kind, |(module, _)| module)
}

fn vlan_group_member_projections(kind: &mut Kind) {
    if &*kind.id != "net/vlan-group" || kind.access != Access::Read {
        return;
    }
    let tunnel = "net/tunnels/tunnel";
    let Some(index) = kind.fields.iter().position(|field| {
        &*field.id == "members"
            && field.form == Form::Links
            && field.to.len() > 1
            && field.to.iter().any(|target| &**target == tunnel)
    }) else {
        return;
    };
    let mut mixed = kind.fields[index].clone();
    mixed.label = "member-targets".into();
    mixed.summary = Some("Each VLAN or tunnel named by the group.".into());
    let legacy = &mut kind.fields[index];
    legacy.to = vec![tunnel.into()];
    legacy.filter = Some(tunnel.into());
    kind.fields.insert(index + 1, mixed);
}

impl Interface {
    /// The interface for a program that has no class for a nested block. A field
    /// with a block is then the text of the source, if the catalogue has it.
    /// [`Interface::built`] checks its names.
    #[must_use]
    pub fn without_blocks() -> Self {
        Self::unchecked(bigip_adaptor::catalogue(), false)
    }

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
        let interface = Self::unchecked(bigip_adaptor::catalogue(), true);
        interface.check(language)?;
        Ok(interface)
    }

    /// The interface of a catalogue, checked in every language.
    ///
    /// # Errors
    /// Two items with the same name in a language.
    pub fn new(catalogue: &Catalogue) -> Result<Self, Conflict> {
        let interface = Self::unchecked(catalogue, true);
        for language in Language::ALL {
            interface.check(language)?;
        }
        Ok(interface)
    }

    fn unchecked(catalogue: &Catalogue, nested: bool) -> Self {
        let entries = catalogue.kinds();
        // An alias names the objects of another kind, so it has no class.
        let aliases: BTreeSet<&str> = entries
            .iter()
            .flat_map(|entry| entry.aliases.iter().map(|alias| &**alias))
            .collect();
        let listed = entries
            .iter()
            .filter(|entry| !entry.id.ends_with('*') && !aliases.contains(&*entry.id));
        // The core has the kinds of a few entries that the catalogue lacks, and
        // of the nested blocks.
        let mut parts: BTreeMap<Box<str>, bool> = listed
            .clone()
            .flat_map(|entry| {
                text_entries(&bigip_object::Kind::new(&entry.id))
                    .map(|(_, part)| (part.path().into(), entry.reviewed))
            })
            .collect();
        let owners = listed.clone().map(|entry| entry.id.clone());
        let owners: Vec<Box<str>> = owners.chain(parts.keys().cloned()).collect();
        let (blocks, single) = if nested {
            blocks_in(owners)
        } else {
            Default::default()
        };
        for block in &blocks {
            parts.entry(block.clone()).or_insert(false);
        }
        let ids = listed.clone().map(|entry| &*entry.id);
        let kinds = Kinds {
            ids: ids.chain(parts.keys().map(AsRef::as_ref)).collect(),
            blocks: nested,
        };
        let mut modules: BTreeMap<Box<str>, Vec<Kind>> = BTreeMap::new();
        for entry in listed {
            let mut kind = Kind::of(entry, &kinds);
            vlan_group_member_projections(&mut kind);
            if parts.get(&kind.id) == Some(&true) {
                kind.access = Access::Manage;
            }
            modules.entry(kind.module.clone()).or_default().push(kind);
        }
        for (part, managed) in &parts {
            let known = modules.get(module_of(part)).into_iter().flatten();
            if !known.clone().any(|kind| kind.id == *part) {
                let kind = Kind::part(part, *managed, &kinds);
                modules.entry(kind.module.clone()).or_default().push(kind);
            }
        }
        let owned: BTreeSet<Box<str>> = modules
            .values()
            .flatten()
            .filter(|kind| kind.part_of.is_some() && !single.contains(&kind.id))
            .map(|kind| kind.id.clone())
            .collect();
        for kind in modules.values_mut().flatten() {
            kind.one = one_of(&kind.id, &owned);
        }
        // An object keeps its name if a nested block has the same one.
        let same = |id: &str| fold(&id.replace('/', ""));
        let of_objects = modules.values().flatten();
        let of_objects = of_objects.filter(|kind| !blocks.contains(&kind.id));
        let mut taken: BTreeSet<String> = of_objects.map(|kind| same(&kind.one)).collect();
        for kind in modules.values_mut().flatten() {
            if blocks.contains(&kind.id) && !taken.insert(same(&kind.one)) {
                kind.one = format!("{}/entry", kind.one).into();
            }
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

    /// The kinds that a link of a document can lead to. `ltm/monitor/*` is each
    /// kind of monitor. A kind that has no class gives an empty list.
    #[must_use]
    pub fn linked(&self, kinds: &[&str]) -> Vec<&Kind> {
        let mut found = Vec::new();
        for kind in kinds {
            let Some(family) = kind.strip_suffix('*') else {
                let Some(kind) = self.kind(kind) else {
                    return Vec::new();
                };
                found.push(kind);
                continue;
            };
            let all = self.modules.iter().flat_map(|module| &module.kinds);
            found.extend(all.filter(|one| one.id.starts_with(family)));
        }
        found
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
                        if !field.form.is_nested() {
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

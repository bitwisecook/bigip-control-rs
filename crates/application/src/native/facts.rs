// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What a component of each kind can state. The generators of the bindings make
//! their types from this, so a type has the same fields, entries and links as the
//! compiler of a document.

use bigip_object::{Field, Form, Kind, KindSchema, Schema};
use bigip_planner::policy_text::{self, ACTIONS, CONDITIONS, RULE};

use super::{bridges, compile, inputs, tables};

/// What a component that writes its object can state.
#[derive(Clone, Debug)]
pub struct ComponentFacts<'a> {
    /// The fields that take one value in `spec`.
    pub fields: Vec<&'a Field>,
    /// The fields that take a map of entries in `spec`.
    pub tables: Vec<TableFacts<'a>>,
    /// The fields that take components in `uses`.
    pub slots: Vec<Field>,
    /// The kind has its source code in `spec.code` or in `document`.
    pub code: bool,
    /// The bridge that the kind can have.
    pub bridge: Option<BridgeFacts>,
}

/// The entries of an object, such as the members of a pool.
#[derive(Clone, Debug)]
pub struct TableFacts<'a> {
    /// The name in `spec`.
    pub name: &'static str,
    /// The kind of an entry.
    pub kind: Kind,
    /// The form of the name of an entry.
    pub entry: EntryName,
    /// The fields of an entry. The records of a data group have none, because
    /// each one is a value.
    pub fields: Vec<&'a Field>,
}

/// The form of the name of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryName {
    /// Any text, or a name without a folder.
    Text,
    /// A full path, such as `/P/node:443`.
    Path,
    /// The path of a server and the name of its virtual server.
    Pair,
}

/// The object between a component and one at the other end.
#[derive(Clone, Debug)]
pub struct BridgeFacts {
    /// The kind at the other end.
    pub to: Kind,
    /// The kind of the entry between the ends.
    pub through: Kind,
    /// The kind of the entry of the consumer, if it has fields.
    pub member: Option<Kind>,
    /// The document must give the name of the entry.
    pub names_entry: bool,
}

/// What a word of a condition or an action takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordFacts {
    /// Nothing: the word stands alone.
    Alone,
    /// One line of text or a number.
    Value,
    /// A number.
    Number,
    /// One value or more.
    Values,
    /// An object of one of these kinds.
    Object(&'static [&'static str]),
}

fn writable(known: &KindSchema) -> impl Iterator<Item = &Field> {
    let entries = known.fields.iter();
    entries.filter(|field| {
        let is_nested = matches!(field.form, Form::Parts(_)) || field.form.block().is_some();
        !field.device && !is_nested
    })
}

/// What a component of a kind can state, or `None` for a kind that a document
/// can only borrow.
#[must_use]
pub fn component<'a>(schema: &'a Schema, kind: &Kind) -> Option<ComponentFacts<'a>> {
    let known = schema.get(kind)?;
    if kind.path().ends_with('*') || compile::only_borrowed(kind).is_some() {
        return None;
    }
    let key = bigip_object::ObjectRef::new(kind.clone(), "");
    let tables: Vec<_> = tables::tables(kind)
        .iter()
        .map(|name| table(schema, kind, name))
        .collect();
    let fields: Vec<_> = writable(known)
        .filter(|field| !tables::is_table_field(&key, &field.name) && *field.name != *inputs::CODE)
        .collect();
    let links = fields.iter().filter(|field| {
        matches!(
            field.form,
            Form::Link(_) | Form::Links(_) | Form::Monitors(_)
        )
    });
    let slots = links
        .map(|field| (*field).clone())
        .chain(
            tables
                .iter()
                .filter_map(|table| tables::slot(&key, table.name)),
        )
        .collect();
    Some(ComponentFacts {
        slots,
        code: inputs::is_rule(known),
        bridge: bridges::facts(kind),
        fields,
        tables,
    })
}

fn table<'a>(schema: &'a Schema, owner: &Kind, name: &'static str) -> TableFacts<'a> {
    let kind = Kind::new(&format!("{}/{name}", owner.path()));
    let fields = match schema.get(&kind) {
        Some(known) if name != "records" => writable(known)
            .filter(|field| known.named_after.as_ref() != Some(&field.name))
            .collect(),
        _ => vec![],
    };
    let entry = match (name, owner.path().split('/').next()) {
        ("records" | "rules" | "devices" | "virtual-servers", _) => EntryName::Text,
        ("members", Some("gtm")) => EntryName::Pair,
        _ => EntryName::Path,
    };
    TableFacts {
        name,
        kind,
        entry,
        fields,
    }
}

/// The words of a condition or an action of an LTM policy, in order. `field` is
/// `conditions` or `actions`.
#[must_use]
pub fn rule_words(schema: &Schema, field: &str) -> Vec<(Box<str>, WordFacts)> {
    debug_assert!([CONDITIONS, ACTIONS].contains(&field));
    let known = schema.get(&Kind::new(&format!("{RULE}/{field}")));
    let alone = known.into_iter().flat_map(|kind| &kind.fields);
    let mut words: Vec<_> = alone
        .filter(|one| one.form == Form::Flag && !policy_text::takes_value(field, &one.tmsh))
        .map(|one| (one.tmsh.clone(), WordFacts::Alone))
        .collect();
    words.extend(policy_text::value_words(field).iter().map(|&word| {
        let facts = match policy_text::object_kinds(word) {
            [] if word == "values" => WordFacts::Values,
            [] if policy_text::is_number(word) => WordFacts::Number,
            [] => WordFacts::Value,
            kinds => WordFacts::Object(kinds),
        };
        (word.into(), facts)
    }));
    words.sort_by(|a, b| a.0.cmp(&b.0));
    words.dedup_by(|a, b| a.0 == b.0);
    words
}

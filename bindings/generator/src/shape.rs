// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What a field gives a program: its form with its words and its unit. Each
//! language has one type for each shape.

use bigip_object::Item;

use crate::{Field, Form, Kind, Language, Module, class_name};

/// The unit of a field that holds a point in time.
pub(crate) const SINCE_1970: &str = "seconds since 1970";

/// The shape of the value of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Text.
    Text,
    /// A signed 64-bit integer.
    Integer,
    /// An integer, or a word in its place, such as `indefinite`.
    IntegerOrWord,
    /// True or false.
    Flag,
    /// Two opposite words, for true and for false. A language gives its boolean.
    Switch(&'static str, &'static str),
    /// One of some words. A read can give a new word of a later version, and an
    /// edit of an open set can too. [`Field::words`] tells if the set is closed.
    Words,
    /// A point in time, which the device gives as seconds since 1970.
    Time,
    /// An IP address with a route domain.
    Address,
    /// An address and a port.
    Endpoint,
    /// An address and a prefix.
    Network,
    /// Where a monitor sends its probes: an address and a port, and each can be
    /// `*`. No language has a type for it yet, so it is text.
    Target,
    /// A link to one object.
    Link,
    /// A link to one object, or a word in its place, such as `automap`.
    LinkOrWord,
    /// Links to objects.
    Links,
    /// A list of words that name no object, with what each word is.
    List(Item),
    /// Links to objects, each with settings: the objects, and the entries.
    Attachments,
    /// The parts of the object, such as the members of a pool.
    Parts,
    /// One nested block, such as the `explicit-proxy` of an HTTP profile.
    Block,
    /// Nested blocks in the order of the source.
    BlockList,
    /// Nested blocks by name.
    BlockMap,
    /// The monitor rule of a pool, a member or a node.
    Monitors,
}

impl Shape {
    /// The value has fields of its own, which the class of its kind reads.
    #[must_use]
    pub const fn is_nested(self) -> bool {
        matches!(
            self,
            Self::Attachments | Self::Parts | Self::Block | Self::BlockList | Self::BlockMap
        )
    }

    /// The value is one nested block, or a list or a map of them.
    #[must_use]
    pub const fn is_block(self) -> bool {
        matches!(self, Self::Block | Self::BlockList | Self::BlockMap)
    }

    /// The name, for a binding that builds its classes at run time.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Integer => "integer",
            Self::IntegerOrWord => "integer-or-word",
            Self::Flag => "flag",
            Self::Switch(..) => "switch",
            Self::Words => "words",
            Self::Time => "time",
            Self::Address => "address",
            Self::Endpoint => "endpoint",
            Self::Network => "network",
            Self::Target => "target",
            Self::Link => "link",
            Self::LinkOrWord => "link-or-word",
            Self::Links => "links",
            Self::List(_) => "list",
            Self::Attachments => "attachments",
            Self::Parts => "parts",
            Self::Block => "block",
            Self::BlockList => "block-list",
            Self::BlockMap => "block-map",
            Self::Monitors => "monitors",
        }
    }
}

impl Field {
    /// The catalogue has some words of an open set. One word alone, such as
    /// `indefinite`, stands beside values of another type, and so does a set
    /// whose default is not one of its words.
    fn names_words(&self) -> bool {
        let words = &self.words.known;
        let default = self.default.as_deref();
        words.len() > 1 && default.is_none_or(|default| words.iter().any(|word| **word == *default))
    }

    /// The value, or each item of the list, is one of the words of the field.
    #[must_use]
    pub fn has_words(&self) -> bool {
        match self.shape() {
            Shape::Words => true,
            Shape::List(Item::Text) => !self.words.known.is_empty(),
            _ => false,
        }
    }

    /// The shape of the value.
    #[must_use]
    pub fn shape(&self) -> Shape {
        let words = &self.words;
        match self.form {
            Form::Integer if self.unit.as_deref() == Some(SINCE_1970) => Shape::Time,
            Form::Integer if !words.known.is_empty() => Shape::IntegerOrWord,
            Form::Integer => Shape::Integer,
            Form::Flag => Shape::Flag,
            Form::Address => Shape::Address,
            Form::Endpoint => Shape::Endpoint,
            Form::Network => Shape::Network,
            Form::Target => Shape::Target,
            Form::Monitors => Shape::Monitors,
            Form::Link if words.known.iter().any(|word| **word != *"none") => Shape::LinkOrWord,
            Form::Link => Shape::Link,
            Form::Links => Shape::Links,
            Form::List => Shape::List(self.items),
            Form::Parts if self.through.is_some() => Shape::Attachments,
            Form::Parts => Shape::Parts,
            Form::Block => Shape::Block,
            Form::Blocks { named: false } => Shape::BlockList,
            Form::Blocks { named: true } => Shape::BlockMap,
            Form::Text => match words.switch() {
                Some((on, off)) => Shape::Switch(on, off),
                None if words.closed || self.names_words() => Shape::Words,
                None => Shape::Text,
            },
            Form::Code | Form::Structure => Shape::Text,
        }
    }
}

impl Module {
    /// The name of the class of the words of a field, if [`Field::has_words`].
    #[must_use]
    pub fn words_class(&self, language: Language, kind: &Kind, field: &Field) -> Option<String> {
        if !field.has_words() {
            return None;
        }
        let name = class_name(language, &format!("{}/{}", kind.one, field.label));
        let taken = self.kinds.iter().any(|kind| kind.class(language) == name);
        Some(if taken { format!("{name}Word") } else { name })
    }

    /// The name of the class with every link of a kind, or `None` for a kind
    /// without links.
    #[must_use]
    pub fn links_class(&self, language: Language, kind: &Kind) -> Option<String> {
        let link = |field: &Field| {
            matches!(
                field.shape(),
                Shape::Link | Shape::LinkOrWord | Shape::Links | Shape::Attachments
            )
        };
        if !kind.fields.iter().any(link) {
            return None;
        }
        let name = format!("{}Links", kind.class(language));
        let taken = self.kinds.iter().any(|kind| kind.class(language) == name);
        Some(if taken { format!("{name}Set") } else { name })
    }
}

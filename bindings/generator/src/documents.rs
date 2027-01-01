// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The classes of the documents of an engine, such as an AS3 declaration.
//!
//! Each class has the ID that the outline of a document gives for its blocks:
//!
//! - `Pool` is a class of the engine.
//! - `SelfIp.peers` is a block that has no name of its own.
//! - `Monitor:http` is the variant of `Monitor` for one word. It has the
//!   properties of `Monitor` too.
//!
//! The name is the `PascalCase` of the ID. AS3 has a class `Monitor_HTTP` that
//! only gives the properties of the variant `Monitor:http`. No block has that
//! class, so it is not in the list, and the variant is `MonitorHttp`.

use std::collections::{BTreeMap, BTreeSet};

use bigip_application::document::{
    By, LinkFacts, NameSource, ObjectFacts, Schema, Shape, Type, property, read::beside,
};

use crate::{Language, names};

/// The classes of the documents of one engine.
#[derive(Debug)]
pub struct Document {
    pub schema: &'static Schema,
    /// The classes in the order of their IDs.
    pub classes: Vec<Class>,
}

/// The class of a block.
#[derive(Debug)]
pub struct Class {
    pub id: String,
    /// The name in `PascalCase`, such as `ServiceHttps`.
    pub name: String,
    /// The class that this one is a variant of, and what selects it.
    pub variant: Option<Variant>,
    /// Each word that selects the class, `variant` last.
    pub chosen: Vec<Variant>,
    /// Each property, also those of the class that has the variant.
    pub properties: BTreeMap<&'static str, Property>,
    /// The type of each other name.
    pub others: Option<Property>,
    /// The new name and the old name of a property.
    pub aliases: BTreeMap<&'static str, &'static str>,
    /// The name of an object of the class is a secret.
    pub secret_name: bool,
    /// The native objects that a block of the class sets, the main one first.
    pub objects: &'static [ObjectFacts],
}

/// What selects a variant.
#[derive(Clone, Debug)]
pub struct Variant {
    /// The ID of the class that has the variant.
    pub of: String,
    /// The property with the word.
    pub by: &'static str,
    pub word: &'static str,
    /// The word is one of a complete set.
    pub closed: bool,
}

/// One property of a class.
#[derive(Clone, Debug)]
pub struct Property {
    pub shape: &'static Shape,
    /// The ID of each block without a name in the property.
    pub id: String,
    pub required: bool,
    /// Only a variant has the property, and the words of the variants are not a
    /// complete set. An object of the class can thus have the property, without
    /// its default.
    pub of_variant: bool,
}

/// A block that gives properties to a class, with the ID of its properties.
#[derive(Clone)]
struct Part {
    shape: &'static Shape,
    id: String,
}

/// The type of a value that a program reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sort {
    Text,
    /// A text of a set that can have others.
    Words(Vec<&'static str>),
    Integer,
    Number,
    Flag,
    /// An address, with a route domain and a prefix if they are there.
    Address,
    Time,
    /// The source gives no type.
    Json,
    /// An object with one of these classes, by their IDs.
    Object(Vec<String>),
    Link(Target),
    List(Box<Self>),
    Map(Box<Self>),
    /// One of some types.
    Any(Vec<Self>),
}

/// What a link can lead to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    /// The classes of the same document, by their IDs.
    pub classes: Vec<String>,
    /// Any value of the same document.
    pub free: bool,
    /// The link can name an object of the device.
    pub device: bool,
    /// The kinds of that object. `ltm/monitor/*` is each monitor.
    pub kinds: Vec<&'static str>,
    /// The words that name no object.
    pub words: Vec<&'static str>,
}

/// A property for a program that reads it.
#[derive(Clone, Debug)]
pub struct Member {
    /// The name in the document.
    pub id: String,
    pub sort: Sort,
    /// A value is not always there.
    pub optional: bool,
    /// The facts of the property as sentences.
    pub doc: String,
    /// The name of the class of its words, in `PascalCase`.
    pub words: Option<String>,
}

impl Member {
    /// The name in a language.
    #[must_use]
    pub fn name(&self, language: Language) -> String {
        names::document_member(language, &self.id)
    }
}

impl Sort {
    /// The words of the value, or of each entry of it.
    #[must_use]
    pub fn words(&self) -> Option<&[&'static str]> {
        match self {
            Self::Words(words) => Some(words),
            Self::List(each) | Self::Map(each) => each.words(),
            _ => None,
        }
    }

    /// The classes of the blocks that the value can be or lead to. It is empty for
    /// a value that is no block, and for a block of any class.
    #[must_use]
    pub fn classes(&self) -> Vec<&str> {
        match self {
            Self::Object(ids) | Self::Link(Target { classes: ids, .. }) => {
                ids.iter().map(String::as_str).collect()
            }
            Self::Any(own) => own.iter().flat_map(Self::classes).collect(),
            _ => Vec::new(),
        }
    }

    /// What a value can be, as one sentence for a type that does not show it: a
    /// value of some types, or a block or link with more than one class.
    #[must_use]
    pub fn described(&self) -> Option<String> {
        let classes = self.classes();
        let shown = match self {
            Self::List(each) | Self::Map(each) => return each.described(),
            Self::Any(_) => true,
            Self::Object(_) => classes.len() > 1,
            Self::Link(link) => classes.len() > 1 || link.device || !link.words.is_empty(),
            _ => false,
        };
        let mut parts = BTreeSet::new();
        parts_of(self, "", &mut parts);
        let parts: Vec<_> = parts.into_iter().collect();
        let (last, others) = parts.split_last()?;
        shown.then(|| match others {
            [] => format!("It is {last}."),
            others => format!("It is {} or {last}.", others.join(", ")),
        })
    }

    /// One type for both.
    fn with(self, other: Self) -> Self {
        fn add<T: PartialEq>(own: &mut Vec<T>, more: Vec<T>) {
            for one in more {
                if !own.contains(&one) {
                    own.push(one);
                }
            }
        }
        match (self, other) {
            (one, other) if one == other => one,
            (Self::Json, _) | (_, Self::Json) => Self::Json,
            (Self::Text, Self::Words(_)) | (Self::Words(_), Self::Text) => Self::Text,
            (Self::Integer, Self::Number) | (Self::Number, Self::Integer) => Self::Number,
            (Self::Words(mut own), Self::Words(more)) => {
                add(&mut own, more);
                Self::Words(own)
            }
            (Self::Object(mut own), Self::Object(more)) => {
                add(&mut own, more);
                Self::Object(own)
            }
            (Self::Link(mut own), Self::Link(more)) => {
                add(&mut own.classes, more.classes);
                add(&mut own.kinds, more.kinds);
                add(&mut own.words, more.words);
                own.free |= more.free;
                own.device |= more.device;
                Self::Link(own)
            }
            (Self::List(own), Self::List(more)) => Self::List(Box::new(own.with(*more))),
            (Self::Map(own), Self::Map(more)) => Self::Map(Box::new(own.with(*more))),
            (Self::Any(own), Self::Any(more)) => more.into_iter().fold(Self::Any(own), Self::with),
            (Self::Any(mut own), one) | (one, Self::Any(mut own)) => {
                let same = |own: &Self| !matches!(own.clone().with(one.clone()), Self::Any(_));
                match own.iter().position(same) {
                    Some(at) => own[at] = own[at].clone().with(one),
                    None => own.push(one),
                }
                Self::Any(own)
            }
            (one, other) => Self::Any(vec![one, other]),
        }
    }

    /// In a mixed value, a word is a text.
    fn settled(self) -> Self {
        match self {
            Self::Any(own) => {
                let plain = own.into_iter().map(|one| match one.settled() {
                    Self::Words(_) => Self::Text,
                    one => one,
                });
                let one = plain.reduce(Self::with);
                one.unwrap_or(Self::Json)
            }
            Self::List(each) => Self::List(Box::new(each.settled())),
            Self::Map(each) => Self::Map(Box::new(each.settled())),
            one => one,
        }
    }
}

impl Class {
    /// The word of a property that selects this variant, or the one that it is
    /// a variant of.
    #[must_use]
    pub fn variant_by(&self, name: &str) -> Option<&'static str> {
        self.chosen
            .iter()
            .find(|one| one.by == name)
            .map(|one| one.word)
    }
}

/// The engines, with the name of the module in `snake_case` and the name for a
/// person.
pub const ENGINES: [(&str, &str, &str); 6] = [
    ("as3", "as3", "AS3"),
    ("declarative-api", "declarative_api", "the Declarative API"),
    ("do", "onboarding", "Declarative Onboarding"),
    ("fast", "fast", "FAST"),
    ("iapps", "iapps", "classic iApps"),
    ("iapps-lx", "iapps_lx", "iApps LX"),
];

impl Class {
    /// What the class is, as sentences.
    #[must_use]
    pub fn doc(&self) -> String {
        match &self.variant {
            Some(variant) => {
                let of = self.id.rsplit_once(':').map_or("", |(of, _)| of);
                format!("A `{of}` with the `{}` `{}`.", variant.by, variant.word)
            }
            None if self.id.contains('.') => format!("The block `{}`.", self.id),
            None => format!("The class `{}`.", self.id),
        }
    }
}

impl Document {
    /// The classes of an engine, such as `as3`. See [`Schema::of`].
    #[must_use]
    pub fn of(engine: &str) -> Option<Self> {
        let schema = Schema::of(engine)?;
        let mut classes = Vec::new();
        for (name, shape) in &schema.classes {
            let part = Part {
                shape,
                id: name.clone(),
            };
            add(schema, vec![part], 1, name, &[], &mut classes);
        }
        let hidden = only_of_variants(schema);
        classes.retain(|class| {
            let root = class.id.split([':', '.']).next().unwrap_or_default();
            !hidden.contains(root) || !(class.id == root || class.id[root.len()..].starts_with(':'))
        });
        let mut document = Self { schema, classes };
        document.share();
        document.set_names();
        Some(document)
    }

    /// The type of a value. `id` is the ID of a block without a name.
    #[must_use]
    pub fn sort(&self, shape: &'static Shape, id: &str) -> Sort {
        self.loose(shape, id).settled()
    }

    fn loose(&self, shape: &'static Shape, id: &str) -> Sort {
        if let Some(link) = &shape.link {
            return Sort::Link(self.target(link));
        }
        let each = || {
            let each = shape.of.shapes().iter().map(|one| self.loose(one, id));
            Box::new(each.reduce(Sort::with).unwrap_or(Sort::Json))
        };
        match shape.sort {
            Type::Choice => *each(),
            Type::List => Sort::List(each()),
            Type::Map => Sort::Map(each()),
            Type::Block if shape.native.is_some() => Sort::Json,
            Type::Block => Sort::Object(self.classes_of(shape, id)),
            // An enumeration of one word tells nothing.
            Type::Word if shape.words.len() > 1 => {
                Sort::Words(shape.words.iter().map(String::as_str).collect())
            }
            Type::Integer => Sort::Integer,
            Type::Number => Sort::Number,
            Type::Flag => Sort::Flag,
            Type::Address => Sort::Address,
            Type::Time => Sort::Time,
            Type::Nothing | Type::Any => Sort::Json,
            _ => Sort::Text,
        }
    }

    fn target(&self, link: &'static LinkFacts) -> Target {
        let classes: BTreeSet<_> = link
            .classes
            .iter()
            .flat_map(|word| self.linked(word))
            .collect();
        let has = |all: &[By]| link.by.iter().any(|by| all.contains(by));
        let inside = has(&[By::Use, By::Pointer]) || link.by.is_empty() && link.kinds.is_empty();
        Target {
            free: classes.is_empty() && inside,
            classes: classes.into_iter().collect(),
            device: has(&[By::Bigip, By::Cm, By::Link, By::Path]) || !link.kinds.is_empty(),
            kinds: link.kinds.iter().map(String::as_str).collect(),
            words: link.words.iter().map(String::as_str).collect(),
        }
    }

    /// The type of the whole document.
    #[must_use]
    pub fn root(&self) -> Sort {
        self.sort(&self.schema.root, &self.schema.document)
    }

    /// The classes that a whole document can be, by their IDs.
    #[must_use]
    pub fn roots(&self) -> Vec<String> {
        match self.root() {
            Sort::Object(ids) => ids,
            Sort::Any(own) => own
                .into_iter()
                .find_map(|one| match one {
                    Sort::Object(ids) => Some(ids),
                    _ => None,
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// The class that has the properties of this one too.
    #[must_use]
    pub fn above(&self, class: &Class) -> Option<&Class> {
        self.class(&class.variant.as_ref()?.of)
    }

    /// The properties of a class that the class above it does not have. Each
    /// variant that has the property too gives its type to it, so that each
    /// language can put them in classes that extend each other.
    #[must_use]
    pub fn members(&self, class: &Class) -> Vec<Member> {
        let above = self.above(class);
        let own = class.properties.iter();
        let own = own.filter(|(name, _)| {
            // `{{.}}` of a FAST template is an entry of a list, and no parameter.
            let is_name = name.contains(|c: char| c.is_ascii_alphanumeric());
            is_name && above.is_none_or(|above| !above.properties.contains_key(*name))
        });
        own.flat_map(|(name, property)| self.member(class, name, property))
            .collect()
    }

    fn member(&self, class: &Class, name: &str, property: &Property) -> Vec<Member> {
        let mut sort = self.loose(property.shape, &property.id);
        let mut optional = self.is_optional(property);
        for one in self.variants(&class.id) {
            if let Some(property) = one.properties.get(name) {
                sort = sort.with(self.loose(property.shape, &property.id));
                optional |= self.is_optional(property);
            }
        }
        let sort = sort.settled();
        let doc = if property.of_variant {
            "Only some variants of the class have it.".into()
        } else {
            facts(property.shape)
        };
        let words = sort.words().map(|_| crate::documents::name(&property.id));
        let mut found = vec![Member {
            id: name.to_owned(),
            sort,
            optional,
            doc,
            words,
        }];
        // The properties beside the name in a link.
        if property.shape.link.is_some() {
            found.extend(property.shape.properties.iter().map(|(inner, shape)| {
                let id = beside(name, inner);
                let sort = self.sort(shape, "");
                Member {
                    words: sort.words().map(|_| crate::documents::name(&id)),
                    id,
                    sort,
                    optional: true,
                    doc: facts(shape),
                }
            }));
        }
        found
    }

    fn is_optional(&self, property: &Property) -> bool {
        let default = || self.schema.default_of(property.shape);
        property.of_variant || !property.required && default().is_none()
    }

    /// The type of the values of a class with a name that the user gives.
    #[must_use]
    pub fn others(&self, class: &Class) -> Option<Sort> {
        let others = class.others.as_ref()?;
        Some(self.sort(others.shape, &others.id))
    }

    /// What a class gives of the native objects of its document.
    #[must_use]
    pub fn native(&self, class: &Class) -> Native {
        let words = |class: &Class| {
            let mut own = class.properties.values();
            own.any(|property| property.shape.native.is_some())
        };
        if words(class) {
            return Native::Object(None);
        }
        let is_always =
            |object: &ObjectFacts| object.at.is_none() && object.name != NameSource::Property;
        match class.objects {
            [main] if is_always(main) => Native::Object(Some(&main.kind)),
            [main, ..] => Native::Objects(is_always(main).then_some(&*main.kind)),
            [] => {
                let has_native = |one: &Class| words(one) || !one.objects.is_empty();
                if self.roots().contains(&class.id) && self.classes.iter().any(has_native) {
                    Native::View
                } else {
                    Native::None
                }
            }
        }
    }

    /// The words of a class that select its variants are a complete set, and
    /// each of them has a variant. No object then has only this class.
    #[must_use]
    pub fn is_abstract(&self, class: &Class) -> bool {
        let variants: Vec<_> = self
            .variants(&class.id)
            .filter_map(|one| one.variant.as_ref())
            .filter(|variant| variant.of == class.id)
            .collect();
        let Some(first) = variants.first() else {
            return false;
        };
        let words = &class.properties[first.by].shape.words;
        let mut each = words.iter();
        first.closed
            && !words.is_empty()
            && each.all(|word| variants.iter().any(|variant| variant.word == word))
    }

    #[must_use]
    pub fn class(&self, id: &str) -> Option<&Class> {
        self.classes.iter().find(|class| class.id == id)
    }

    /// The variants of a class, also the variants of a variant.
    pub fn variants<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Class> {
        self.classes.iter().filter(move |class| {
            class
                .id
                .strip_prefix(id)
                .is_some_and(|rest| rest.starts_with(':') && !rest.contains('.'))
        })
    }

    /// The IDs of the classes that a block can have, without their variants.
    #[must_use]
    pub fn classes_of(&self, shape: &Shape, id: &str) -> Vec<String> {
        match (&shape.class, &shape.by) {
            (Some(name), _) => vec![name.clone()],
            (None, Some(_)) => {
                let names: BTreeSet<_> = shape.classes.values().cloned().collect();
                names.into_iter().collect()
            }
            (None, None) => vec![id.to_owned()],
        }
    }

    /// The IDs of the classes that a link names with a word, such as `iRule`.
    #[must_use]
    pub fn linked(&self, word: &str) -> Vec<String> {
        let by_word = self.classes.iter().flat_map(|class| {
            let shapes = class.properties.values().chain(&class.others);
            shapes.filter_map(|property| property.shape.classes.get(word))
        });
        let mut found: BTreeSet<String> = by_word.cloned().collect();
        if found.is_empty() && self.class(word).is_some() {
            found.insert(word.to_owned());
        }
        found.into_iter().collect()
    }

    /// A program can test a complete set of words to find the variant. For an
    /// open set, the class itself has the properties of its variants too, such
    /// as `serverAddresses` of `Pool_Member`.
    fn share(&mut self) {
        let mut more: BTreeMap<String, BTreeMap<&'static str, Property>> = BTreeMap::new();
        for class in &self.classes {
            let Some(variant) = class.variant.as_ref().filter(|one| !one.closed) else {
                continue;
            };
            let own = more.entry(variant.of.clone()).or_default();
            for (name, property) in &class.properties {
                own.entry(name).or_insert_with(|| Property {
                    required: false,
                    of_variant: true,
                    ..property.clone()
                });
            }
        }
        for class in &mut self.classes {
            for (name, property) in more.remove(&class.id).into_iter().flatten() {
                class.properties.entry(name).or_insert(property);
            }
        }
    }

    /// A class has the name of its ID. Two IDs can give one name, such as the
    /// variant `Authentication:radius` and the block `Authentication.radius`.
    /// The variant then has `With` in its name.
    fn set_names(&mut self) {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for class in &self.classes {
            *counts.entry(crate::fold(&name(&class.id))).or_default() += 1;
        }
        let mut taken = BTreeSet::new();
        for class in &mut self.classes {
            class.name = name(&class.id);
            if class.variant.is_some() && counts[&crate::fold(&class.name)] > 1 {
                class.name = name(&class.id.replace(':', "-with-"));
            }
            assert!(
                taken.insert(crate::fold(&class.name)),
                "two classes have the name {}",
                class.name
            );
        }
    }
}

/// A word of a document with only letters, digits and `-`, from which each
/// language makes a name. `%` gives `percent`, and `--` gives `blank`.
#[must_use]
pub fn plain(word: &str) -> String {
    let letter = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    if word.chars().all(|c| letter(c) == '-' && c != '%') {
        return "blank".into();
    }
    word.replace('%', "percent").chars().map(letter).collect()
}

/// What a class gives of the native objects of its document, such as a pool of
/// a document of the Declarative API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Native {
    None,
    /// Each block sets one native object. The kind is known for the engine of
    /// the class, or the block has a word for it.
    Object(Option<&'static str>),
    /// A block can set more than one native object. If it always sets the main
    /// one, its kind is here.
    Objects(Option<&'static str>),
    /// The view with all of them.
    View,
}

/// The facts of a property as sentences.
fn facts(shape: &Shape) -> String {
    let mut facts = Vec::new();
    if let Some(value) = &shape.default {
        let value = value.to_string();
        // A long default helps nobody in an editor.
        facts.push(if value.len() <= 80 {
            format!("Default: `{value}`.")
        } else {
            "It has a default.".into()
        });
    }
    let choice = match shape.sort {
        Type::Choice => shape.of.shapes(),
        _ => &[],
    };
    for one in std::iter::once(shape).chain(choice) {
        let is_text = one.min_length.is_some() || one.max_length.is_some();
        let sort = if is_text { " characters" } else { "" };
        let number = |n: &Option<serde_json::Number>| n.as_ref().map(ToString::to_string);
        let least = number(&one.minimum).or(one.min_length.map(|n| n.to_string()));
        let most = number(&one.maximum).or(one.max_length.map(|n| n.to_string()));
        let limits = match (least, most) {
            (Some(least), Some(most)) => format!("From {least} to {most}{sort}."),
            (Some(least), None) => format!("At least {least}{sort}."),
            (None, Some(most)) => format!("At most {most}{sort}."),
            (None, None) => String::new(),
        };
        if !limits.is_empty() && !facts.contains(&limits) {
            facts.push(limits);
        }
        if let Some(unit) = &one.unit {
            facts.push(format!("Unit: {unit}."));
        }
    }
    if shape.conditional {
        facts.push("It applies only beside some values of other properties.".into());
    }
    if shape.read_only {
        facts.push("Only the engine sets it.".into());
    }
    if is_secret(shape) {
        facts.push("A secret.".into());
    }
    facts.join(" ")
}

fn is_secret(shape: &Shape) -> bool {
    shape.secret || shape.of.shapes().iter().any(is_secret)
}

/// The name of an ID. An entry with a free name is an `Entry`.
/// The most classes or kinds that a sentence names.
const MOST: usize = 6;

/// Each form of a value, in the words of a sentence.
fn parts_of(sort: &Sort, list: &str, parts: &mut BTreeSet<String>) {
    let mut add = |one: &str, many: &str| {
        parts.insert(if list.is_empty() {
            one.to_owned()
        } else {
            format!("{list} {many}")
        });
    };
    let named = |ids: &[String]| match ids {
        [] => None,
        ids if ids.len() > MOST => Some("a block".to_owned()),
        ids => Some(format!("a `{}`", ids.join("` or `"))),
    };
    match sort {
        Sort::Text | Sort::Words(_) => add("a text", "texts"),
        Sort::Integer => add("an integer", "integers"),
        Sort::Number => add("a number", "numbers"),
        Sort::Flag => add("a flag", "flags"),
        Sort::Address => add("an address", "addresses"),
        Sort::Time => add("a time", "times"),
        Sort::Json => add("a JSON value", "JSON values"),
        Sort::Object(ids) => {
            let one = named(ids).unwrap_or_else(|| "a block".into());
            add(&one, &format!("blocks, each {one}"));
        }
        Sort::Link(link) => {
            if let Some(one) = named(&link.classes) {
                let one = format!("a link to {one}");
                add(&one, &format!("links, each {one}"));
            }
            if link.free {
                add("a link to any value", "links to any value");
            }
            if link.device {
                let kinds = &link.kinds;
                let kinds = if kinds.is_empty() || kinds.len() > MOST {
                    String::new()
                } else {
                    format!(" (`{}`)", kinds.join("`, `"))
                };
                add(
                    &format!("an object of the device{kinds}"),
                    &format!("objects of the device{kinds}"),
                );
            }
            if !link.words.is_empty() {
                let words = format!("`{}`", link.words.join("` or `"));
                add(&format!("the word {words}"), &format!("the words {words}"));
            }
        }
        Sort::List(each) => parts_of(each, "a list of", parts),
        Sort::Map(each) => parts_of(each, "names with", parts),
        Sort::Any(own) => own.iter().for_each(|one| parts_of(one, list, parts)),
    }
}

/// The name of a class in `snake_case`, for a language that writes it so.
#[must_use]
pub fn snake(name: &str) -> String {
    names::snake(&words_of(name))
}

fn words_of(name: &str) -> String {
    names::hyphenated(&name.replace("IRule", "Irule"))
}

/// The Go name of a class or of a word: `SelfIp` gives `SelfIP`.
#[must_use]
pub fn go(name: &str) -> String {
    names::go(&words_of(name))
}

/// A name in `PascalCase`.
#[must_use]
pub fn pascal(name: &str) -> String {
    names::pascal(&words_of(name))
}

fn name(id: &str) -> String {
    // AS3 has `F5_String` too. Only this one can also be a path of the device.
    let id = id.replace("F5string", "F5_String_Or_Path");
    names::pascal(&names::hyphenated(&id.replace('*', "entry")))
}

/// The classes that only give their properties to a variant. A block of a
/// document cannot have one of them.
fn only_of_variants(schema: &'static Schema) -> BTreeSet<&'static str> {
    fn walk(
        shape: &'static Shape,
        blocks: &mut BTreeSet<&'static str>,
        variants: &mut BTreeSet<&'static str>,
    ) {
        blocks.extend(shape.class.as_deref());
        blocks.extend(shape.classes.values().map(String::as_str));
        let inner = shape.properties.values().chain(shape.others.as_deref());
        for one in inner.chain(shape.of.shapes()) {
            walk(one, blocks, variants);
        }
        for one in shape.variants.iter().flat_map(|own| own.of.values()) {
            variants.extend(one.class.as_deref());
            for inner in one.properties.values().chain(one.others.as_deref()) {
                walk(inner, blocks, variants);
            }
        }
    }
    let (mut blocks, mut variants) = (BTreeSet::new(), BTreeSet::new());
    walk(&schema.root, &mut blocks, &mut variants);
    for class in schema.classes.values() {
        walk(class, &mut blocks, &mut variants);
    }
    variants.difference(&blocks).copied().collect()
}

/// Adds a class with its variants, and the blocks in it that have no name. The
/// last `new` parts are those whose variants select more.
fn add(
    schema: &'static Schema,
    mut parts: Vec<Part>,
    new: usize,
    id: &str,
    chosen: &[Variant],
    classes: &mut Vec<Class>,
) {
    // A part can have a variant for a word that is already the one.
    let mut at = parts.len() - new;
    let first = at;
    while let Some(part) = parts.get(at) {
        let same = part.shape.variants.iter().find_map(|variants| {
            let word = chosen.iter().find(|one| one.by == variants.by)?;
            variants.of.get_key_value(word.word)
        });
        if let Some((_, shape)) = same {
            parts.extend(of_variant(schema, shape, id));
        }
        at += 1;
    }
    let class = class(&parts, id, chosen);
    for one in class.properties.values().chain(&class.others) {
        blocks(schema, one.shape, &one.id, classes);
    }
    let by = |name: &str| class.properties.get(name).map(|one| one.shape.closed);
    let open: Vec<_> = parts[first..]
        .iter()
        .filter_map(|part| part.shape.variants.as_ref())
        .filter(|variants| chosen.iter().all(|one| one.by != variants.by))
        .map(|variants| (variants, by(&variants.by).unwrap_or_default()))
        .collect();
    classes.push(class);
    for (variants, closed) in open {
        for (word, shape) in &variants.of {
            let next = format!("{id}:{word}");
            let more = of_variant(schema, shape, &next);
            let new = more.len();
            let mut chosen = chosen.to_vec();
            chosen.push(Variant {
                of: id.to_owned(),
                by: &variants.by,
                word,
                closed,
            });
            let parts = parts.iter().cloned().chain(more).collect();
            add(schema, parts, new, &next, &chosen, classes);
        }
    }
}

/// The named class of a variant, and its own block.
fn of_variant(schema: &'static Schema, shape: &'static Shape, id: &str) -> Vec<Part> {
    let named = shape.class.as_ref().map(|name| Part {
        shape: &schema.classes[name],
        id: name.clone(),
    });
    let own = named.is_none() || !shape.properties.is_empty();
    named
        .into_iter()
        .chain(own.then(|| Part {
            shape,
            id: id.to_owned(),
        }))
        .collect()
}

/// Adds the class of each block in a property that has no name.
fn blocks(schema: &'static Schema, shape: &'static Shape, id: &str, classes: &mut Vec<Class>) {
    if shape.link.is_some() {
        return;
    }
    let named = shape.class.is_some() || shape.by.is_some() || shape.native.is_some();
    if shape.sort == Type::Block && !named && classes.iter().all(|class| class.id != id) {
        add(
            schema,
            vec![Part {
                shape,
                id: id.to_owned(),
            }],
            1,
            id,
            &[],
            classes,
        );
    }
    for one in shape.of.shapes() {
        blocks(schema, one, id, classes);
    }
}

fn class(parts: &[Part], id: &str, chosen: &[Variant]) -> Class {
    let shapes: Vec<&'static Shape> = parts.iter().map(|part| part.shape).collect();
    let owner = |shape: &'static Shape, name: &str| {
        let has = |part: &&Part| {
            let own = part.shape.properties.get(name);
            own.is_some_and(|one| std::ptr::eq(one, shape))
        };
        parts
            .iter()
            .find(has)
            .map(|part| format!("{}.{name}", part.id))
    };
    let names: BTreeSet<&'static str> = shapes
        .iter()
        .flat_map(|one| one.properties.keys().map(String::as_str))
        .collect();
    let properties = names.into_iter().filter_map(|name| {
        let shape = property(&shapes, name)?;
        let required = shapes
            .iter()
            .any(|one| one.required.iter().any(|one| one == name));
        Some((
            name,
            Property {
                shape,
                id: owner(shape, name)?,
                required,
                of_variant: false,
            },
        ))
    });
    let others = parts.iter().find_map(|part| {
        let shape = part.shape.others.as_deref()?;
        let id = format!("{}.*", part.id);
        Some(Property {
            shape,
            id,
            required: false,
            of_variant: false,
        })
    });
    let aliases = shapes.iter().flat_map(|one| &one.aliases);
    Class {
        id: id.to_owned(),
        name: String::new(),
        variant: chosen.last().cloned(),
        chosen: chosen.to_vec(),
        properties: properties.collect(),
        others,
        aliases: aliases
            .map(|(new, old)| (new.as_str(), old.as_str()))
            .collect(),
        secret_name: shapes.iter().any(|one| one.secret_name),
        objects: shapes
            .iter()
            .rev()
            .find(|one| !one.objects.is_empty())
            .map_or(&[], |one| &one.objects),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_class_has_a_name_of_its_own() {
        for engine in ["as3", "do", "fast", "iapps", "iapps-lx", "declarative-api"] {
            let document = Document::of(engine).unwrap();
            let names: BTreeSet<_> = document.classes.iter().map(|class| &class.name).collect();
            assert_eq!(names.len(), document.classes.len(), "{engine}");
        }
    }

    #[test]
    fn a_variant_takes_the_name_of_the_class_that_gives_its_properties() {
        let as3 = Document::of("as3").unwrap();
        assert!(as3.class("Monitor_HTTP").is_none());
        let http = as3.class("Monitor:http").unwrap();
        assert_eq!(http.name, "MonitorHttp");
        assert_eq!(http.variant.as_ref().unwrap().by, "monitorType");
        assert!(http.properties.contains_key("send") && http.properties.contains_key("class"));
        assert!(
            !as3.class("Monitor")
                .unwrap()
                .properties
                .contains_key("send")
        );
        assert_eq!(as3.linked("iRule"), ["IRule"]);
        assert!(as3.class("Persist:cookie:hash:hash").is_none());
        let hash = as3.class("Persist:cookie:hash").unwrap();
        assert!(hash.properties.contains_key("hashCount"));
    }

    #[test]
    fn a_class_has_the_properties_of_its_variants_only_for_an_open_set() {
        let as3 = Document::of("as3").unwrap();
        let member = as3.class("Pool_Member").unwrap();
        assert!(member.properties["serverAddresses"].of_variant);
        assert!(!member.properties["servicePort"].of_variant);
        assert!(
            !as3.class("Monitor")
                .unwrap()
                .properties
                .contains_key("send")
        );
    }

    #[test]
    fn each_member_has_one_type_for_a_class_and_its_variants() {
        let as3 = Document::of("as3").unwrap();
        let member = |class: &str, name: &str| {
            let members = as3.members(as3.class(class).unwrap());
            members.into_iter().find(|one| one.id == name).unwrap()
        };
        let port = member("Service_HTTP", "virtualPort");
        assert!(!port.optional, "{port:?}");
        let mode = member("Pool", "loadBalancingMode");
        assert_eq!(mode.words.as_deref(), Some("PoolLoadBalancingMode"));
        assert!(!mode.optional && mode.sort.words().unwrap().contains(&"round-robin"));
        let Sort::Link(pool) = member("Service_HTTP", "pool").sort else {
            panic!("a pool is a link")
        };
        assert_eq!(
            (pool.classes, pool.kinds),
            (vec!["Pool".to_owned()], vec!["ltm/pool"])
        );
        let http = as3.members(as3.class("Monitor:http").unwrap());
        assert!(
            http.iter().any(|one| one.id == "send") && http.iter().all(|one| one.id != "class")
        );
        assert_eq!(as3.roots()[0], "AS3");
    }

    #[test]
    fn each_member_has_a_name_of_its_own() {
        for (engine, ..) in ENGINES {
            let document = Document::of(engine).unwrap();
            for class in &document.classes {
                let members = document.members(class);
                let beside = match (document.others(class), document.native(class)) {
                    (Some(Sort::Object(_)), Native::None) => "objects",
                    (Some(_), Native::None) => "entries",
                    (None, Native::Object(_)) => "object",
                    (None, Native::View) => "view",
                    _ => "node",
                };
                for language in Language::ALL {
                    let names: BTreeSet<_> = members.iter().map(|one| one.name(language)).collect();
                    let is_taken = |name: &String| name.eq_ignore_ascii_case(beside);
                    assert!(
                        !names.iter().any(is_taken),
                        "{engine} {}: {beside}",
                        class.id
                    );
                    assert_eq!(
                        names.len(),
                        members.len(),
                        "{engine} {}: {names:?}",
                        class.id
                    );
                }
            }
        }
    }

    #[test]
    fn a_member_has_the_style_of_its_language() {
        let name = |language, id| names::document_member(language, id);
        assert_eq!(
            name(Language::Python, "allowSNATEnabled"),
            "allow_snat_enabled"
        );
        assert_eq!(name(Language::Python, "iRules"), "irules");
        assert_eq!(name(Language::Python, "class"), "class_");
        assert_eq!(name(Language::Java, "clientTLS"), "clientTLS");
        assert_eq!(name(Language::Java, "pool_members"), "poolMembers");
        assert_eq!(name(Language::Go, "clientTLS"), "ClientTLS");
        assert_eq!(name(Language::Swift, "class"), "class_");
    }

    #[test]
    fn the_words_of_one_name_are_one_set() {
        for (engine, ..) in ENGINES {
            let document = Document::of(engine).unwrap();
            let mut found = BTreeMap::new();
            let names: BTreeSet<_> = document.classes.iter().map(|one| &*one.name).collect();
            for class in &document.classes {
                for member in document.members(class) {
                    let Some(name) = member.words else { continue };
                    let words = member.sort.words().unwrap().to_vec();
                    let constants: BTreeSet<_> = words
                        .iter()
                        .map(|word| names::constant(&plain(word)))
                        .collect();
                    assert_eq!(constants.len(), words.len(), "{engine}: {name}");
                    assert!(!names.contains(&*name), "{engine}: {name}");
                    let first = found.entry(name.clone()).or_insert_with(|| words.clone());
                    assert_eq!(*first, words, "{engine}: {name}");
                }
            }
        }
    }

    #[test]
    fn a_block_without_a_name_has_the_name_of_its_place() {
        let onboarding = Document::of("do").unwrap();
        let block = onboarding.class("VLAN.interfaces").unwrap();
        assert_eq!(block.name, "VlanInterfaces");
        assert_eq!(
            onboarding.class("Authentication.radius").unwrap().name,
            "AuthenticationRadius"
        );
        assert_eq!(
            onboarding.class("Authentication:radius").unwrap().name,
            "AuthenticationWithRadius"
        );
    }
}

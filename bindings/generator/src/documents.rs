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

use bigip_application::document::{ObjectFacts, Schema, Shape, Type, property};

use crate::names;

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

/// The name of an ID. An entry with a free name is an `Entry`.
fn name(id: &str) -> String {
    // AS3 has `F5_String` too. Only this one can also be a path of the device.
    let id = id.replace("F5string", "F5_String_Or_Path");
    let id: Vec<char> = id.replace('*', "entry").chars().collect();
    let mut words = String::new();
    for (at, &c) in id.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| id[at]);
        let after = id.get(at + 1).is_some_and(char::is_ascii_lowercase);
        let starts = |before: char| !before.is_ascii_uppercase() || after;
        if c.is_ascii_uppercase() && before.is_some_and(starts) {
            words.push('-');
        }
        words.push(if c.is_ascii_alphanumeric() { c } else { '-' });
    }
    names::pascal(&words)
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

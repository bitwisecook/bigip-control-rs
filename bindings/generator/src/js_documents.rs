// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The JavaScript modules of `bigip-control/document/<engine>`. Each module has
//! a table of its classes, from which `define` of `document/_documents.mjs`
//! builds them, and a generated `.d.mts` with the types.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::PathBuf,
};

use bigip_application::document::{By, LinkFacts, NameSource, ObjectFacts, Of, Shape, Type};
use bigip_control_generator::{
    Interface, Language,
    documents::{Class, Document, Property},
};
use serde_json::{Map, Value, json};

use crate::{
    Files,
    js::{HEADER, capital, comment, quote},
};

const JS: Language = Language::JavaScript;

/// The engines, with the name of the module and the name for a person.
const ENGINES: [(&str, &str, &str); 6] = [
    ("as3", "as3", "AS3"),
    ("declarative-api", "declarativeApi", "the Declarative API"),
    ("do", "do", "Declarative Onboarding"),
    ("fast", "fast", "FAST"),
    ("iapps", "iapps", "classic iApps"),
    ("iapps-lx", "iappsLx", "iApps LX"),
];

/// The names that each class has from `DocumentObject`.
const MEMBERS: [&str; 5] = ["node", "constructor", "toJSON", "toString", "valueOf"];

pub(crate) fn files(interface: &Interface) -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let document = Document::of(engine).expect("the engine has its types");
        let table = table_file(&document, engine, module, title);
        files.insert(PathBuf::from(format!("{module}.mjs")), table);
        let types = types_file(&document, interface, module, title);
        files.insert(PathBuf::from(format!("{module}.d.mts")), types);
    }
    files
}

fn members(of: &Of) -> &[Shape] {
    of.shapes()
}

/// Whether a shape, or a type in it, is one that `is` takes.
fn any(shape: &Shape, is: &impl Fn(&Shape) -> bool) -> bool {
    is(shape) || members(&shape.of).iter().any(|one| any(one, is))
}

/// The property that has the kind of the native object of a class.
fn native_kind(class: &Class) -> Option<&str> {
    let mut shapes = class.properties.values().map(|property| property.shape);
    shapes.find_map(|shape| shape.native.as_deref())
}

/// Whether each block of the class sets the object.
fn is_always(object: &ObjectFacts) -> bool {
    object.at.is_none() && object.name != NameSource::Property
}

/// What a class gives of the native objects of its document: the `object`,
/// each of them if there can be more, or the `view` with all of the document.
fn native_members(document: &Document, class: &Class) -> Vec<&'static str> {
    if native_kind(class).is_some() {
        return vec!["object"];
    }
    if let [main, others @ ..] = class.objects {
        let is_more = !others.is_empty() || !is_always(main);
        let members = [("object", is_always(main)), ("nativeObjects", is_more)];
        return members
            .into_iter()
            .filter_map(|(name, has)| has.then_some(name))
            .collect();
    }
    let root = &document.schema.root;
    let mut roots = std::iter::once(root).chain(members(&root.of));
    let is_root = roots.any(|one| one.class.as_deref() == Some(&*class.id));
    let has_native = document
        .classes
        .iter()
        .any(|one| native_kind(one).is_some() || !one.objects.is_empty());
    if is_root && has_native {
        vec!["view"]
    } else {
        vec![]
    }
}

/// The other names of a class are objects, and not only values.
fn holds_objects(others: &Property) -> bool {
    others.shape.sort == Type::Block
}

/// The words of a class that select its variants, if they are a complete set
/// and each of them has a variant. No object then has only the base class.
fn is_abstract(document: &Document, class: &Class) -> bool {
    let variants: Vec<_> = document
        .variants(&class.id)
        .filter_map(|one| one.variant.as_ref())
        .filter(|variant| variant.of == class.id)
        .collect();
    let Some(first) = variants.first() else {
        return false;
    };
    let words = &class.properties[first.by].shape.words;
    first.closed
        && !words.is_empty()
        && words
            .iter()
            .all(|word| variants.iter().any(|variant| variant.word == word))
}

/// The value of a property that the document does not have, if it is simple.
fn default(shape: &Shape) -> Option<&Value> {
    let value = shape.default.as_ref()?;
    let word = |link: &LinkFacts| {
        value
            .as_str()
            .is_some_and(|value| link.words.iter().any(|word| word == value))
    };
    let simple = match value {
        Value::Array(values) => values.is_empty(),
        Value::Object(_) => false,
        // The default of a link names an object, except for a word.
        _ => shape.link.as_ref().is_none_or(word),
    };
    simple.then_some(value)
}

/// The object of the device that a link names if the property is not there.
fn default_link(shape: &Shape) -> Option<(&str, &[String])> {
    let name = match shape.default.as_ref()? {
        Value::String(name) => name,
        Value::Object(block) => block.get("bigip")?.as_str()?,
        _ => return None,
    };
    if default(shape).is_some() {
        return None;
    }
    let own = std::iter::once(shape).chain(members(&shape.of));
    let mut links = own.filter_map(|one| one.link.as_ref());
    let link = links.find(|link| !link.kinds.is_empty())?;
    Some((name, &link.kinds))
}

/// What the runtime needs to read a property.
fn facts(coerces: bool, property: &Property, class: &Class, name: &str) -> Map<String, Value> {
    let shape = property.shape;
    let mut facts = Map::new();
    let mut put = |name: &str, value: Value| facts.insert(name.to_owned(), value);
    if property.required {
        put("required", true.into());
    }
    if let Some(value) = default(shape).filter(|_| !property.of_variant) {
        put("default", value.clone());
    }
    if let Some((name, kinds)) = default_link(shape).filter(|_| !property.of_variant) {
        put("device", json!([name, kinds]));
    }
    if let Some(old) = class.aliases.get(name) {
        put("old", (*old).into());
    }
    if any(shape, &|one| one.secret) {
        put("secret", true.into());
    }
    if any(shape, &|one| one.sort == Type::Time) {
        put("form", "time".into());
    } else if coerces {
        // The engine also takes a pointer in the place of these.
        let is = |sort| any(shape, &|one| one.sort == sort);
        if is(Type::Integer) || is(Type::Number) {
            put("form", "number".into());
        } else if is(Type::Flag) {
            put("form", "flag".into());
        } else if shape.link.is_none() && (is(Type::List) || is(Type::Map) || is(Type::Block)) {
            put("form", "structure".into());
        } else {
            put("form", "text".into());
        }
    }
    if any(shape, &|one| one.sort == Type::Any || one.native.is_some()) {
        put("free", true.into());
    }
    facts
}

/// The properties beside the path of a link that is a block, with a name for
/// each, such as `tagDataGroupIsExternal`.
fn beside<'a>(name: &str, shape: &'a Shape) -> Vec<(String, &'a str, &'a Shape)> {
    if shape.link.is_none() {
        return Vec::new();
    }
    let own = shape.properties.iter();
    own.map(|(own, shape)| (format!("{name}{}", capital(own)), own.as_str(), shape))
        .collect()
}

fn table_file(document: &Document, engine: &str, module: &str, title: &str) -> String {
    let coerces = document.schema.coerces;
    let mut out = String::from(HEADER);
    out.push_str("// deno-fmt-ignore-file\n\n");
    out.push_str(&comment(&format!(
        "The classes of the documents of {title}. `{module}.d.mts` has their types.\n\
         @module bigip-control/document/{module}"
    )));
    out.push_str("\nimport { define } from \"./_documents.mjs\";\n\nexport const {\n  parse,\n");
    for class in &document.classes {
        let _ = writeln!(out, "  {},", class.name);
    }
    let _ = writeln!(out, "}} = define({}, [", quote(engine));
    for class in &document.classes {
        let parent = class.variant.as_ref().map(|one| one.of.as_str());
        let above = parent.and_then(|id| document.class(id));
        let mut rows = Map::new();
        for (name, property) in &class.properties {
            let own = facts(coerces, property, class, name);
            let same = above.is_some_and(|above| {
                let one = above.properties.get(name);
                one.is_some_and(|one| facts(coerces, one, above, name) == own)
            });
            if !same {
                rows.insert((*name).to_owned(), own.into());
            }
            for (name, inner, shape) in beside(name, property.shape) {
                let mut own = json!({ "in": inner, "of": property_name(class, property) });
                if let Some(value) = default(shape) {
                    own["default"] = value.clone();
                }
                rows.insert(name, own);
            }
        }
        let mut more = Map::new();
        if let Some(others) = &class.others {
            let mut own = facts(coerces, others, class, "");
            let form = if holds_objects(others) {
                "objects"
            } else {
                "entries"
            };
            own.insert("as".into(), form.into());
            more.insert("others".into(), own.into());
        }
        if is_abstract(document, class) {
            more.insert("abstract".into(), true.into());
        }
        if class.secret_name {
            more.insert("secretName".into(), true.into());
        }
        let native = native_members(document, class);
        if !native.is_empty() {
            more.insert("native".into(), native.into());
        }
        let _ = writeln!(
            out,
            "  [{}, {}, {}, {}, {}],",
            quote(&class.name),
            quote(&class.id),
            parent.map_or_else(|| "null".into(), quote),
            Value::from(rows),
            Value::from(more),
        );
    }
    out.push_str("]);\n");
    out
}

fn property_name<'a>(class: &'a Class, property: &Property) -> &'a str {
    let mut all = class.properties.iter();
    all.find(|(_, one)| std::ptr::eq(one.shape, property.shape))
        .map_or("", |(name, _)| name)
}

/// The members of a union, each one time, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Union(Vec<String>);

impl Union {
    fn of(member: impl Into<String>) -> Self {
        Self(vec![member.into()])
    }

    fn add(&mut self, other: Self) {
        for member in other.0 {
            if !self.0.contains(&member) {
                self.0.push(member);
            }
        }
    }

    /// `string` takes each literal, and `$documents.Word` keeps the words.
    fn text(&self) -> String {
        let plain = self.0.iter().any(|one| one == "string");
        let flag = ["true", "false"].map(|one| self.0.iter().any(|member| member == one));
        let mut members: Vec<&str> = self.0.iter().map(String::as_str).collect();
        if plain {
            members
                .retain(|one| !one.starts_with(['"', '`']) && !one.starts_with("$documents.Word<"));
        }
        if flag == [true, true] || members.contains(&"boolean") {
            members.retain(|one| !["true", "false", "boolean"].contains(one));
            members.push("boolean");
        }
        // `null` is easier to see at the end.
        let null = members.contains(&"null");
        members.retain(|one| *one != "null");
        members.extend(null.then_some("null"));
        members.join(" | ")
    }

    fn grouped(&self) -> String {
        let text = self.text();
        if text.contains(" | ") {
            format!("({text})")
        } else {
            text
        }
    }
}

/// How a program uses a type: it reads a value, or it writes the JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Use {
    Read,
    Json,
}

/// The `.d.mts` of one engine.
struct Types<'i> {
    document: &'i Document,
    interface: &'i Interface,
    imports: BTreeSet<String>,
    /// The name of each long union, by its members.
    aliases: BTreeMap<(Use, Vec<String>), String>,
    names: BTreeSet<String>,
    declared: String,
}

impl Types<'_> {
    /// A union of more than three classes has a name.
    fn named(&mut self, usage: Use, members: Vec<String>, name: &str, doc: &str) -> Union {
        if members.len() <= 3 {
            return Union(members);
        }
        if let Some(name) = self.aliases.get(&(usage, members.clone())) {
            return Union::of(name);
        }
        let mut own = name.to_owned();
        while !self.names.insert(own.clone()) {
            own.push('_');
        }
        assert!(!own.ends_with('_'), "two types have the name {name}");
        let _ = write!(self.declared, "\n{}export type {own} =", comment(doc));
        for member in &members {
            let _ = write!(self.declared, "\n  | {member}");
        }
        self.declared.push_str(";\n");
        self.aliases.insert((usage, members), own.clone());
        Union::of(own)
    }

    /// The type of the objects of a class, with its variants.
    fn class(&self, usage: Use, id: &str) -> String {
        let Some(class) = self.document.class(id) else {
            return match usage {
                Use::Read => "$documents.DocumentObject".into(),
                Use::Json => "$documents.JsonObject".into(),
            };
        };
        if usage == Use::Json {
            return format!("{}Json", class.name);
        }
        if self.has_union(class) {
            format!("Any{}", class.name)
        } else {
            class.name.clone()
        }
    }

    /// Only a complete set of words gives a useful union of the variants.
    fn has_union(&self, class: &Class) -> bool {
        let mut variants = self.document.variants(&class.id);
        variants.any(|one| {
            let variant = one.variant.as_ref();
            variant.is_some_and(|variant| variant.closed && variant.of == class.id)
        })
    }

    /// The types of a link. `owner` gives a name to a long list of classes.
    fn link(&mut self, link: &LinkFacts, owner: &str) -> Union {
        let mut union = Union::default();
        let mut classes = BTreeSet::new();
        for word in &link.classes {
            classes.extend(self.document.linked(word));
        }
        let classes: Vec<String> = classes.iter().map(|id| self.class(Use::Read, id)).collect();
        union.add(self.named(
            Use::Read,
            classes,
            &format!("{owner}Target"),
            "Each class that the link can lead to.",
        ));
        let inside = link.by.iter().any(|by| matches!(by, By::Use | By::Pointer));
        if link.classes.is_empty() && (inside || link.by.is_empty() && link.kinds.is_empty()) {
            union.add(Union::of("$documents.DocumentObject"));
            union.add(Union::of("$documents.JsonValue"));
        }
        let outside = link
            .by
            .iter()
            .any(|by| matches!(by, By::Bigip | By::Cm | By::Link | By::Path));
        if outside || !link.kinds.is_empty() {
            let mut kinds = Vec::new();
            for kind in &link.kinds {
                let family = kind.strip_suffix('*');
                let modules = self.interface.modules.iter();
                let found: Vec<_> = modules
                    .flat_map(|module| &module.kinds)
                    .filter(|one| match family {
                        Some(family) => one.id.starts_with(family),
                        None => *one.id == **kind,
                    })
                    .collect();
                for kind in found {
                    let module = bigip_control_generator::module_name(JS, &kind.module);
                    kinds.push(format!("${module}.{}", kind.class(JS)));
                    self.imports.insert(module);
                }
            }
            let kinds = if kinds.is_empty() {
                String::new()
            } else {
                let name = format!("{owner}Device");
                let doc = "Each class of the device that the link can lead to.";
                format!("<{}>", self.named(Use::Read, kinds, &name, doc).text())
            };
            union.add(Union::of(format!("$documents.DeviceLink{kinds}")));
        }
        for word in &link.words {
            union.add(Union::of(quote(word)));
        }
        union
    }

    fn link_json(&mut self, shape: &Shape, link: &LinkFacts, owner: &str) -> Union {
        if shape.sort != Type::Block {
            let mut union = Union::default();
            if !link.words.is_empty() {
                let words: Vec<_> = link.words.iter().map(|word| quote(word)).collect();
                union.add(Union::of(format!("$documents.Word<{}>", words.join(" | "))));
                return union;
            }
            return Union::of("string");
        }
        let mut more = String::new();
        for (name, one) in &shape.properties {
            let value = self.value(Use::Json, one, "", owner).text();
            let _ = write!(more, " {}?: {value};", key(name));
        }
        let names = link.by.iter().filter_map(|by| by.property());
        Union(
            names
                .map(|name| format!("{{ {name}: string;{more} }}"))
                .collect(),
        )
    }

    /// The type of a value. `id` is the ID of a block without a name.
    fn value(&mut self, usage: Use, shape: &Shape, id: &str, owner: &str) -> Union {
        if let Some(link) = &shape.link {
            return match usage {
                Use::Read => self.link(link, owner),
                Use::Json => self.link_json(shape, link, owner),
            };
        }
        if let Some(value) = &shape.constant {
            return Union::of(value.to_string());
        }
        let mut union = match shape.sort {
            Type::Choice => {
                let mut union = Union::default();
                for one in members(&shape.of) {
                    union.add(self.value(usage, one, id, owner));
                }
                union
            }
            Type::List | Type::Map => {
                let mut entry = Union::default();
                for one in members(&shape.of) {
                    entry.add(self.value(usage, one, id, owner));
                }
                Union::of(match (shape.sort, usage) {
                    (Type::List, _) => format!("readonly {}[]", entry.grouped()),
                    (_, Use::Read) => format!("ReadonlyMap<string, {}>", entry.text()),
                    (_, Use::Json) => format!("Readonly<Record<string, {}>>", entry.text()),
                })
            }
            Type::Block if shape.native.is_some() => Union::of("$documents.JsonObject"),
            Type::Block => {
                let ids = self.document.classes_of(shape, id);
                let classes = ids.iter().map(|id| self.class(usage, id)).collect();
                let (name, doc) = match usage {
                    Use::Read => (
                        format!("{owner}Object"),
                        "Each class that the block can have.",
                    ),
                    Use::Json => (
                        format!("{owner}ObjectJson"),
                        "The JSON of each class that the block can have.",
                    ),
                };
                self.named(usage, classes, &name, doc)
            }
            Type::Word if !shape.words.is_empty() => {
                let words: Vec<_> = shape.words.iter().map(|word| quote(word)).collect();
                if usage == Use::Json && shape.closed {
                    Union(words)
                } else {
                    Union::of(format!("$documents.Word<{}>", words.join(" | ")))
                }
            }
            Type::Integer | Type::Number => Union::of("number"),
            Type::Flag => Union::of("boolean"),
            Type::Time if usage == Use::Read => Union::of("Date"),
            Type::Nothing => Union::of("null"),
            Type::Any => Union::of("$documents.JsonValue"),
            _ => Union::of("string"),
        };
        let pointer = self.document.schema.names.pointer && usage == Use::Json;
        if pointer
            && matches!(
                shape.sort,
                Type::Integer | Type::Number | Type::Flag | Type::Word
            )
        {
            union.add(Union::of("$documents.Pointer"));
        }
        union
    }

    /// The type of a property. A value that can be missing gives `null`.
    fn read(&mut self, class: &Class, name: &str, property: &Property) -> Union {
        let by = class.variant_by(name);
        let mut union = if let Some(word) = by {
            Union::of(quote(word))
        } else {
            let owner = owner(class, name, property);
            self.value(Use::Read, property.shape, &property.id, &owner)
        };
        let shape = property.shape;
        let has_default = default(shape).is_some() || default_link(shape).is_some();
        if !property.required && (!has_default || property.of_variant) {
            union.add(Union::of("null"));
        }
        union
    }

    /// The type of a property of a class, which has room for that of each of
    /// its variants.
    fn declared(&mut self, class: &Class, name: &str) -> Union {
        let mut union = self.read(class, name, &class.properties[name]);
        let document = self.document;
        for one in document.variants(&class.id) {
            if let Some(property) = one.properties.get(name) {
                let own = self.read(one, name, property);
                union.add(own);
            }
        }
        // The word of a variant is one of the words of the class.
        if union
            .0
            .iter()
            .any(|one| one.starts_with("$documents.Word<"))
        {
            let known = |one: &String| one.starts_with('"');
            let words: String = union
                .0
                .iter()
                .filter(|one| one.starts_with("$documents.Word<"))
                .cloned()
                .collect();
            union
                .0
                .retain(|one| !known(one) || !words.contains(one.as_str()));
        }
        union
    }

    fn read_class(&mut self, out: &mut String, class: &Class) {
        let document = self.document;
        let above = class
            .variant
            .as_ref()
            .and_then(|one| document.class(&one.of));
        let base = above.map_or("$documents.DocumentObject", |above| &above.name);
        out.push('\n');
        out.push_str(&comment(&class_doc(class, is_abstract(document, class))));
        let _ = writeln!(
            out,
            "export {}class {} extends {base} {{",
            if is_abstract(document, class) {
                "abstract "
            } else {
                ""
            },
            class.name
        );
        for (name, property) in &class.properties {
            assert!(!MEMBERS.contains(name), "{}: the name {name}", class.id);
            let own = self.declared(class, name);
            let doc = doc(property, true);
            let same = above.is_some_and(|above| {
                above.properties.get(name).is_some_and(|one| {
                    self.declared(above, name) == own && self::doc(one, true) == doc
                })
            });
            if !same {
                let _ = writeln!(out, "{doc}  get {}(): {};", key(name), own.text());
            }
            for (name, inner, shape) in beside(name, property.shape) {
                assert!(!class.properties.contains_key(name.as_str()));
                let mut own = self.value(Use::Read, shape, "", "");
                if default(shape).is_none() {
                    own.add(Union::of("null"));
                }
                let doc = format!("`{inner}` of the link.");
                let _ = writeln!(out, "{}  get {name}(): {};", comment(&doc), own.text());
            }
        }
        if let (Some(others), None) = (&class.others, above) {
            let value = self.value(Use::Read, others.shape, &others.id, &class.name);
            let name = if holds_objects(others) {
                "objects"
            } else {
                "entries"
            };
            assert!(!class.properties.contains_key(name));
            let _ = if holds_objects(others) {
                writeln!(
                    out,
                    "/** Each object with a name that the document gives. */\n  \
                     get objects(): $documents.Objects<{}>;",
                    value.text()
                )
            } else {
                writeln!(
                    out,
                    "/** Each value with a name that the document gives. */\n  \
                     get entries(): ReadonlyMap<string, {}>;",
                    value.text()
                )
            };
        }
        for member in native_members(document, class) {
            assert!(!class.properties.contains_key(member));
            out.push_str(&self.native_type(class, member));
        }
        out.push_str("}\n");
        self.union_of(out, class);
    }

    /// The class of a kind of native objects.
    fn native_class(&mut self, id: &str) -> Union {
        let modules = self.interface.modules.iter();
        let found = modules
            .flat_map(|module| &module.kinds)
            .find(|one| *one.id == *id)
            .unwrap_or_else(|| panic!("the catalogue has no kind {id}"));
        let module = bigip_control_generator::module_name(JS, &found.module);
        let class = Union::of(format!("${module}.{}", found.class(JS)));
        self.imports.insert(module);
        class
    }

    /// The members of a class that sets the objects.
    fn set_type(&mut self, class: &Class, member: &str) -> String {
        if member == "object" {
            let value = self.native_class(&class.objects[0].kind);
            let doc = "The native object that the block sets, with its types and its links. A property that the document\n\
                       does not give is an error, because the engine has its default. So is a secret.";
            return format!("{}  get object(): {};\n", comment(doc), value.text());
        }
        let mut values = Union::default();
        for object in class.objects {
            values.add(self.native_class(&object.kind));
        }
        let doc = "Each native object that the block sets, in the order of the engine.";
        let text = values.text();
        let item = if text.contains('|') {
            format!("({text})")
        } else {
            text
        };
        format!("{}  get {member}(): readonly {item}[];\n", comment(doc))
    }

    /// The member that gives the native objects.
    fn native_type(&mut self, class: &Class, member: &str) -> String {
        if !class.objects.is_empty() {
            return self.set_type(class, member);
        }
        let Some(kind) = native_kind(class) else {
            let doc = "The objects of the document as a view, for `ltm.Virtual.allIn(view)` for example. It has no device.\n\
                       The document can have more objects than this view: one of an unknown kind is not in it.";
            return format!("{}  get {member}(): $documents.View;\n", comment(doc));
        };
        let mut classes = Union::default();
        for word in &class.properties[kind].shape.words {
            let id = word.trim_start_matches("tm:").replace(':', "/");
            classes.add(self.native_class(&id));
        }
        classes.add(Union::of("$documents.KindObject"));
        let doc = "The native object that the properties describe, with its types and its links. It has its full name.\n\
                   A property that the document does not give is an `UnsupportedError`, because the device has its\n\
                   default. A secret, and a short name of an object outside the document, is an `InvalidError`.";
        format!("{}  get {member}(): {};\n", comment(doc), classes.text())
    }

    /// `AnyMonitor`: one of the variants. The word tells which one it is.
    fn union_of(&mut self, out: &mut String, class: &Class) {
        if !self.has_union(class)
            || class.variant.is_some() && class.id.contains(':') && !self.has_union(class)
        {
            return;
        }
        let document = self.document;
        let by = document
            .variants(&class.id)
            .filter_map(|one| one.variant.as_ref())
            .find(|variant| variant.of == class.id)
            .map_or("", |variant| variant.by);
        let mut members = Vec::new();
        for one in std::iter::once(class).chain(document.variants(&class.id)) {
            if !is_abstract(document, one) {
                members.push(one.name.clone());
            }
        }
        let name = format!("Any{}", class.name);
        assert!(
            self.names.insert(name.clone()),
            "two types have the name {name}"
        );
        let doc = format!(
            "A `{}` of any `{by}`, which tells the classes apart.",
            class.name
        );
        let _ = write!(out, "\n{}export type {name} =", comment(&doc));
        for member in members {
            let _ = write!(out, "\n  | {member}");
        }
        out.push_str(";\n");
    }

    fn json_type(&mut self, out: &mut String, class: &Class) {
        let document = self.document;
        let name = format!("{}Json", class.name);
        let variants: Vec<_> = document.variants(&class.id).collect();
        let direct = |one: &&&Class| {
            one.variant
                .as_ref()
                .is_some_and(|variant| variant.of == class.id)
        };
        let has_base = !is_abstract(document, class);
        let mut own = name.clone();
        if !variants.is_empty() {
            if has_base {
                own = format!("{}OtherJson", class.name);
            }
            let doc = format!("The JSON of a `{}`.", class.name);
            let _ = write!(out, "\n{}export type {name} =", comment(&doc));
            for one in variants.iter().filter(direct) {
                let _ = write!(out, "\n  | {}Json", one.name);
            }
            if has_base {
                let _ = write!(out, "\n  | {own}");
            }
            out.push_str(";\n");
            if !has_base {
                return;
            }
            assert!(
                self.names.insert(own.clone()),
                "two types have the name {own}"
            );
        }
        let doc = if variants.is_empty() {
            format!("The JSON of a `{}`.", class.name)
        } else {
            format!("The JSON of a `{}` with another word.", class.name)
        };
        let _ = writeln!(out, "\n{}export interface {own} {{", comment(&doc));
        let mut all = Union::default();
        for (name, property) in &class.properties {
            if property.shape.read_only || property.of_variant {
                continue;
            }
            let value = if let Some(word) = class.variant_by(name) {
                Union::of(quote(word))
            } else {
                let owner = owner(class, name, property);
                self.value(Use::Json, property.shape, &property.id, &owner)
            };
            // The old name can be there in the place of the new one.
            let old = class.aliases.get(name);
            let mark = if property.required && old.is_none() {
                ""
            } else {
                "?"
            };
            let _ = writeln!(
                out,
                "{}  {}{mark}: {};",
                doc_of(property),
                key(name),
                value.text()
            );
            if let Some(old) = old {
                let doc = comment(&format!("@deprecated The older name of `{name}`."));
                let _ = writeln!(out, "{doc}  {}?: {};", key(old), value.text());
            }
            all.add(value);
        }
        if let Some(others) = &class.others {
            // TypeScript wants each property to fit the type of the free names.
            let value = self.value(Use::Json, others.shape, &others.id, &class.name);
            let doc = "Each object or value with a free name.";
            let mut union = value;
            union.add(all);
            union.add(Union::of("undefined"));
            let _ = writeln!(out, "{}  [name: string]: {};", comment(doc), union.text());
        }
        out.push_str("}\n");
    }
}

/// The name for the types of a property. A variant shares those of its class.
fn owner(class: &Class, name: &str, property: &Property) -> String {
    let _ = property;
    let mut words = String::new();
    for word in name.split(|c: char| !c.is_ascii_alphanumeric()) {
        words.push_str(&capital(word));
    }
    format!("{}{words}", class.name)
}

/// A name of a property in TypeScript.
fn key(name: &str) -> String {
    let start = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    if start && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        name.to_owned()
    } else {
        quote(name)
    }
}

fn class_doc(class: &Class, is_abstract: bool) -> String {
    let mut text = match &class.variant {
        Some(variant) => {
            let of = class.id.rsplit_once(':').map_or("", |(of, _)| of);
            format!("A `{of}` with the `{}` `{}`.", variant.by, variant.word)
        }
        None if class.id.contains('.') => format!("The block `{}`.", class.id),
        None => format!("The class `{}`.", class.id),
    };
    if is_abstract {
        text.push_str(" Each object has one of the classes that extend this one.");
    }
    text
}

fn doc_of(property: &Property) -> String {
    doc(property, false)
}

/// The facts of a property as a comment, or nothing.
fn doc(property: &Property, read: bool) -> String {
    let shape = property.shape;
    let mut facts = Vec::new();
    if property.of_variant {
        return comment("Only some classes that extend this one have it. They have its facts.");
    }
    if let Some(value) = &shape.default {
        let value = value.to_string();
        // A long default helps nobody in an editor.
        if value.len() <= 80 {
            facts.push(format!("Default: `{value}`."));
        } else {
            facts.push("It has a default.".into());
        }
    }
    let parts = std::iter::once(shape).chain(match shape.sort {
        Type::Choice => members(&shape.of),
        _ => &[],
    });
    for one in parts {
        let sort = if one.min_length.is_some() || one.max_length.is_some() {
            " characters"
        } else {
            ""
        };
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
    if any(shape, &|one| one.secret) {
        facts.push(if read {
            "A secret: `console.log` does not show it.".into()
        } else {
            "A secret.".into()
        });
    }
    if facts.is_empty() {
        String::new()
    } else {
        comment(&facts.join(" "))
    }
}

fn types_file(document: &Document, interface: &Interface, module: &str, title: &str) -> String {
    let names = document
        .classes
        .iter()
        .flat_map(|class| [class.name.clone(), format!("{}Json", class.name)]);
    let mut types = Types {
        document,
        interface,
        imports: BTreeSet::new(),
        aliases: BTreeMap::new(),
        names: BTreeSet::new(),
        declared: String::new(),
    };
    for name in names {
        assert!(
            types.names.insert(name.clone()),
            "two types have the name {name}"
        );
    }
    let mut body = String::new();
    for class in &document.classes {
        types.read_class(&mut body, class);
        types.json_type(&mut body, class);
    }
    let root = &document.schema.root;
    let read = types
        .value(Use::Read, root, &document.schema.document, "Root")
        .text();
    let json = types
        .value(Use::Json, root, &document.schema.document, "Root")
        .text();
    let _ = write!(
        body,
        "\n/** What a whole document can be. */\nexport type Root = {read};\n\n\
         /** The JSON of a whole document. */\nexport type RootJson = {json};\n"
    );
    let mut shapes: Vec<&Shape> = match root.sort {
        Type::Choice => members(&root.of).iter().collect(),
        _ => vec![root],
    };
    // A type without required properties also takes the JSON of the others.
    shapes.sort_by_key(|shape| {
        let class = shape.class.as_ref().and_then(|name| document.class(name));
        class.is_some_and(|class| class.properties.values().all(|one| !one.required))
    });
    let mut roots = String::new();
    for shape in shapes {
        let id = &document.schema.document;
        let json = types.value(Use::Json, shape, id, "Root").text();
        let read = types.value(Use::Read, shape, id, "Root").text();
        let _ = write!(roots, "\n  : [J] extends [{json}] ? {read}");
    }
    let _ = write!(
        body,
        "\n/** The root that a JSON gives. The type `any` gives each root. */\n\
         export type RootOf<J> = 0 extends 1 & J ? Root\n  : [J] extends [string] ? Root{roots}\n  : Root;\n\n\
         {}export function parse<J extends string | object>(document: J): $documents.Document<RootOf<J>>;\n\
         {}export function parse<T extends $documents.DocumentObject>(document: string | object, kind: $documents.DocumentClass<T>): $documents.Document<T>;\n",
        comment(
            "Reads a document, as its JSON text or as the parsed value, and checks it. No I/O. Text that is not JSON\n\
             is an `InvalidError`. What does not follow the types is in `findings`, and is no error here."
        ),
        comment(
            "Reads one object of a class that is not in a whole document, such as a reply of the engine."
        )
    );
    let mut out = String::from(HEADER);
    out.push_str(&comment(&format!(
        "The types of the documents of {title} {}: a class for each block, and the JSON of each block for a\n\
         program that writes a document.\n@module bigip-control/document/{module}",
        document.schema.version
    )));
    out.push_str("\nimport type * as $documents from \"./_documents.mjs\";\n");
    for module in &types.imports {
        let _ = writeln!(
            out,
            "import type * as ${module} from \"../model/{module}.mjs\";"
        );
    }
    out.push_str(&body);
    out.push_str(&types.declared);
    out
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Java packages of the documents: one for each engine, such as
//! `io.github.bitwisecook.bigip.document.as3`, with a class for each block and
//! a class with `parse`. The base classes are written by hand in the package
//! `document`.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::PathBuf,
};

use bigip_control_generator::{
    Interface, Language, constant_name,
    documents::{Class, Document, ENGINES, Member, Native, Sort, pascal, plain},
    module_name,
};

use crate::{
    Files,
    java::{HEADER, Imports, MODEL, comment, doc_text, quote, source_of},
};

const JAVA: Language = Language::Java;

/// The package of the base classes.
pub(crate) const BASE: &str = "io.github.bitwisecook.bigip.document";

/// The package of an engine, which has no `_`.
pub(crate) fn package(module: &str) -> String {
    module.replace('_', "")
}

/// The class of an engine, with `parse`.
pub(crate) fn front(module: &str) -> String {
    format!("{}Documents", pascal(module))
}

pub(crate) fn files(interface: &Interface) -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let document = Document::of(engine).expect("the engine has its types");
        let package = package(module);
        let front = front(module);
        let mut taken: BTreeSet<String> = document
            .classes
            .iter()
            .map(|one| one.name.clone())
            .collect();
        assert!(taken.insert(front.clone()), "{engine}: two classes {front}");
        let source = Source {
            interface,
            document: &document,
            taken: &taken,
        };
        let mut add = |name: &str, imports: &Imports, body: &str| {
            files.insert(
                PathBuf::from(format!("{package}/{name}.java")),
                source_of(&format!("{BASE}.{package}"), imports, body),
            );
        };
        for class in &document.classes {
            let mut imports = Imports::new(&taken);
            let body = source.class(class, &mut imports);
            add(&class.name, &imports, &body);
        }
        let mut imports = Imports::new(&taken);
        let body = source.front(engine, &front, title, &mut imports);
        add(&front, &imports, &body);
        files.insert(
            PathBuf::from(format!("{package}/package-info.java")),
            format!(
                "{HEADER}/** The documents of {title} {}. {{@link {BASE}.{package}.{front}#parse}} reads one. */\n\
                 package {BASE}.{package};\n",
                document.schema.version
            ),
        );
    }
    files
}

/// The class of a value, and the expression of its `Form`.
struct Typed {
    class: String,
    form: String,
}

struct Source<'a> {
    interface: &'a Interface,
    document: &'a Document,
    taken: &'a BTreeSet<String>,
}

/// The name of the nested enum of the words of a property. It must not hide a
/// class of the engine.
pub(crate) fn words_name(taken: &BTreeSet<String>, member: &Member) -> String {
    let name = pascal(member.name(JAVA).trim_end_matches('_'));
    if taken.contains(&name) {
        format!("{name}Word")
    } else {
        name
    }
}

impl Source<'_> {
    fn base(imports: &mut Imports, simple: &str) -> String {
        imports.name(&format!("{BASE}.{simple}"))
    }

    fn class_of(&self, ids: &[String], imports: &mut Imports) -> String {
        match ids {
            [id] => self.document.class(id).map(|class| class.name.clone()),
            _ => None,
        }
        .unwrap_or_else(|| Self::base(imports, "Block"))
    }

    fn sort(&self, sort: &Sort, words: Option<&str>, imports: &mut Imports) -> Typed {
        let form = Self::base(imports, "Form");
        let plain = |class: &str, name: &str| Typed {
            class: class.into(),
            form: format!("{form}.{name}"),
        };
        match sort {
            Sort::Words(_) if words.is_some() => {
                let words = words.unwrap_or_default();
                Typed {
                    class: format!("{}<{words}>", imports.model("ValueOrText")),
                    form: format!("{form}.word({words}.values())"),
                }
            }
            Sort::Text | Sort::Words(_) => plain("String", "TEXT"),
            Sort::Integer => plain("Long", "INTEGER"),
            Sort::Number => plain("Double", "NUMBER"),
            Sort::Flag => plain("Boolean", "FLAG"),
            Sort::Address => plain(&imports.model("Network"), "NETWORK"),
            Sort::Time => plain(&imports.name("java.time.Instant"), "TIME"),
            Sort::Json | Sort::Any(_) => plain("Object", "ANY"),
            Sort::Object(ids) => {
                let class = self.class_of(ids, imports);
                Typed {
                    form: format!("{form}.block({class}.class)"),
                    class,
                }
            }
            Sort::Link(link) => {
                let class = self.class_of(&link.classes, imports);
                Typed {
                    form: format!("{form}.reference({class}.class)"),
                    class: format!("{}<{class}>", Self::base(imports, "Reference")),
                }
            }
            Sort::List(each) => {
                let each = self.sort(each, words, imports);
                Typed {
                    class: format!("{}<{}>", imports.name("java.util.List"), each.class),
                    form: format!("{form}.list({})", each.form),
                }
            }
            Sort::Map(each) => {
                let each = self.sort(each, words, imports);
                Typed {
                    class: format!("{}<String, {}>", imports.name("java.util.Map"), each.class),
                    form: format!("{form}.map({})", each.form),
                }
            }
        }
    }

    fn words(out: &mut String, name: &str, member: &Member, imports: &mut Imports) {
        let Some(known) = member.sort.words() else {
            return;
        };
        let constants: Vec<_> = known
            .iter()
            .map(|word| {
                format!(
                    "{}{}({})",
                    comment(&format!("{}.", doc_text(&format!("``{word}``")))),
                    constant_name(&plain(word)),
                    quote(word)
                )
            })
            .collect();
        let _ = write!(
            out,
            "\n{}public enum {name} implements {} {{\n{};\n\nprivate final String text;\n\n\
             {name}(String text) {{\nthis.text = text;\n}}\n\n\
             @Override\npublic String text() {{\nreturn text;\n}}\n}}\n",
            comment(&doc_text(&format!("The words of ``{}``.", member.id))),
            imports.model("Word"),
            constants.join(",\n"),
        );
    }

    fn method(out: &mut String, doc: &str, returns: &str, head: &str, call: &str) {
        let text = format!("{}\n\n@return {returns}", doc_text(doc));
        let _ = write!(
            out,
            "\n{}public {head} {{\nreturn {call};\n}}\n",
            comment(&text)
        );
    }

    /// The Java class of a native kind.
    fn kind(&self, kind: Option<&str>, imports: &mut Imports) -> String {
        match &self.interface.linked(kind.as_slice())[..] {
            [kind] => imports.name(&format!(
                "{MODEL}.{}.{}",
                module_name(JAVA, &kind.module),
                kind.class(JAVA)
            )),
            _ => imports.model("BigipObject"),
        }
    }

    fn native(&self, out: &mut String, class: &Class, imports: &mut Imports) {
        let native = self.document.native(class);
        if let Native::Object(kind) | Native::Objects(kind @ Some(_)) = native {
            let kind = self.kind(kind, imports);
            Self::method(
                out,
                "Returns the native object that the block sets, with its types and its links.",
                "the main object",
                &format!("{kind} object()"),
                &format!("readNative({kind}.class)"),
            );
        }
        if matches!(native, Native::Objects(_)) {
            let list = imports.name("java.util.List");
            let object = imports.model("BigipObject");
            Self::method(
                out,
                "Returns each native object that the block sets.",
                "the objects, the main one first",
                &format!("{list}<{object}> nativeObjects()"),
                "readNatives()",
            );
        }
        if matches!(native, Native::View) {
            let view = imports.adaptor("View");
            Self::method(
                out,
                "Returns the native objects that the document sets, as a view of a device has them.",
                "the view",
                &format!("{view} view()"),
                "readView()",
            );
        }
    }

    fn member(
        &self,
        out: &mut String,
        member: &Member,
        words: Option<&str>,
        imports: &mut Imports,
    ) {
        let name = member.name(JAVA);
        let id = quote(&member.id);
        let mut doc = if member.doc.is_empty() {
            format!("Returns ``{}``.", member.id)
        } else {
            member.doc.to_string()
        };
        if let Some(values) = member.sort.described() {
            let _ = write!(doc, " {values}");
        }
        let typed = self.sort(&member.sort, words, imports);
        let (class, call) = match (&member.sort, member.optional) {
            (Sort::Integer, true) => (
                imports.name("java.util.OptionalLong"),
                format!("readInteger({id})"),
            ),
            (Sort::Number, true) => (
                imports.name("java.util.OptionalDouble"),
                format!("readNumber({id})"),
            ),
            (_, true) => (
                format!("{}<{}>", imports.name("java.util.Optional"), typed.class),
                format!("read({id}, {})", typed.form),
            ),
            (sort, false) => {
                let class = match sort {
                    Sort::Integer => "long".into(),
                    Sort::Number => "double".into(),
                    Sort::Flag => "boolean".into(),
                    _ => typed.class,
                };
                (class, format!("need({id}, {})", typed.form))
            }
        };
        let returns = if member.optional {
            "the value, or empty if it is not set"
        } else {
            "the value"
        };
        Self::method(out, &doc, returns, &format!("{class} {name}()"), &call);
    }

    fn class(&self, class: &Class, imports: &mut Imports) -> String {
        let name = &class.name;
        let above = self
            .document
            .above(class)
            .map_or_else(|| Self::base(imports, "Block"), |above| above.name.clone());
        let node = Self::base(imports, "Node");
        let has_variants = self
            .document
            .variants(&class.id)
            .any(|one| one.id != class.id);
        let sealed = if has_variants { "" } else { "final " };
        let mut out = comment(&doc_text(&class.doc().replace('`', "``")));
        let _ = write!(
            out,
            "public {sealed}class {name} extends {above} {{\n\
             /** The ID of the class in the types of the engine. */\n\
             public static final String CLASS_ID = {};\n\n\
             /**\n * Makes the block of a place. The document does it.\n *\n * @param node the place\n */\n\
             protected {name}({node} node) {{\nsuper(node);\n}}\n",
            quote(&class.id)
        );
        match self.document.others(class) {
            Some(Sort::Object(_)) => {
                let block = Self::base(imports, "Block");
                let blocks = Self::base(imports, "Blocks");
                Self::method(
                    &mut out,
                    "Returns the objects by the names that the document gives.",
                    "the objects",
                    &format!("{blocks}<{block}> objects()"),
                    "readObjects()",
                );
            }
            Some(sort) => {
                let each = self.sort(&sort, None, imports);
                let map = imports.name("java.util.Map");
                Self::method(
                    &mut out,
                    "Returns the values with a name that the document gives.",
                    "the values",
                    &format!("{map}<String, {}> entries()", each.class),
                    &format!("readEntries({})", each.form),
                );
            }
            None => {}
        }
        self.native(&mut out, class, imports);
        let mut enums = BTreeMap::new();
        for member in self.document.members(class) {
            let words = member
                .sort
                .words()
                .filter(|known| !known.is_empty())
                .map(|_| words_name(self.taken, &member));
            self.member(&mut out, &member, words.as_deref(), imports);
            if let Some(words) = words {
                enums.insert(words, member);
            }
        }
        for (words, member) in &enums {
            Self::words(&mut out, words, member, imports);
        }
        out.push_str("}\n");
        out
    }

    /// The class of the engine, with `parse`.
    fn front(&self, engine: &str, name: &str, title: &str, imports: &mut Imports) -> String {
        let root = match self.document.root() {
            Sort::Object(ids) => self.class_of(&ids, imports),
            _ => "Object".into(),
        };
        let parent = Self::base(imports, "Engine");
        let block = Self::base(imports, "Block");
        let node = Self::base(imports, "Node");
        let read = Self::base(imports, "Document");
        let mut out = comment(&format!("Reads the documents of {title}."));
        let _ = write!(
            out,
            "public final class {name} extends {parent} {{\n\
             private static final {name} ENGINE = new {name}();\n\n\
             private {name}() {{\nsuper({});\n}}\n\n\
             /**\n * Reads a document and checks it. It does no I/O. What does not follow the types is in\n \
             * {{@link {read}#findings}}, and is no error here.\n *\n * @param json JSON text of the document\n \
             * @return the document\n \
             * @throws io.github.bitwisecook.bigip.errors.InvalidException if the text is not JSON\n */\n\
             public static {read}<{root}> parse(String json) {{\nreturn ENGINE.read(json, {root}.class);\n}}\n\n\
             /**\n * Reads one block that is not in a whole document, such as a reply of the engine.\n *\n \
             * @param <T> class of the block\n * @param json JSON text of the block\n \
             * @param type class of the block\n * @return the document with the block\n \
             * @throws io.github.bitwisecook.bigip.errors.InvalidException if the text is not JSON, or has\n \
             *     another class\n */\n\
             public static <T extends {block}> {read}<T> parse(String json, Class<T> type) {{\n\
             return ENGINE.readBlock(json, type);\n}}\n\n\
             @Override\nprotected {block} block(String id, {node} node) {{\nreturn switch (id) {{\n",
            quote(engine)
        );
        for class in &self.document.classes {
            let _ = writeln!(
                out,
                "case {} -> new {}(node);",
                quote(&class.id),
                class.name
            );
        }
        out.push_str("default -> null;\n};\n}\n}\n");
        out
    }
}

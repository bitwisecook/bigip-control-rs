// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The C++ headers of the documents: one for each engine, such as
//! `bigip/document/as3.hpp`, with a class for each class of the engine. The
//! base, `bigip/document.hpp`, is written by hand.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::PathBuf,
};

use bigip_control_generator::{
    Interface, Language,
    documents::{Class, Document, ENGINES, Member, Native, Sort, plain},
};

use crate::{
    Files,
    c::{block_doc, line_doc, quote},
    cpp::{ANY, HEADER, full, word_name},
};

const CPP: Language = Language::Cpp;
const OBJECT: &str = "::bigip::document::Object";
const VALUE: &str = "::bigip::document::Value";

pub(crate) fn files(interface: &Interface) -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let document = Document::of(engine).expect("the engine has its types");
        let header = Header {
            interface,
            document: &document,
            kinds: BTreeMap::new(),
            classes: String::new(),
            bodies: String::new(),
        };
        files.insert(
            PathBuf::from(format!("{module}.hpp")),
            header.file(engine, module, title),
        );
    }
    files
}

struct Header<'a> {
    interface: &'a Interface,
    document: &'a Document,
    /// The namespace of each native class that a function gives, and its names.
    kinds: BTreeMap<String, BTreeSet<String>>,
    classes: String,
    /// The functions, after the classes that they give.
    bodies: String,
}

impl Header<'_> {
    /// The class of a block with one of some classes.
    fn class_of(&self, ids: &[String]) -> String {
        match ids {
            [id] => self
                .document
                .class(id)
                .map_or_else(|| OBJECT.into(), |class| class.name.clone()),
            _ => OBJECT.into(),
        }
    }

    /// The type of a value.
    fn sort(&self, sort: &Sort, words: Option<&str>) -> String {
        match sort {
            Sort::Words(_) if words.is_some() => {
                format!("::bigip::model::Word<{}>", words.unwrap_or_default())
            }
            Sort::Text | Sort::Words(_) => "::std::string".into(),
            Sort::Integer => "::std::int64_t".into(),
            Sort::Number => "double".into(),
            Sort::Flag => "bool".into(),
            Sort::Address => "::bigip::Network".into(),
            Sort::Time => "::bigip::model::Time".into(),
            Sort::Json | Sort::Any(_) => VALUE.into(),
            Sort::Object(ids) => self.class_of(ids),
            Sort::Link(link) => {
                format!("::bigip::document::Link<{}>", self.class_of(&link.classes))
            }
            Sort::List(each) => format!("::std::vector<{}>", self.sort(each, words)),
            Sort::Map(each) => {
                format!("::std::map<::std::string, {}>", self.sort(each, words))
            }
        }
    }

    /// A function of a class that reads its block.
    fn function(&mut self, class: &Class, name: &str, result: &str, doc: &str, body: &str) {
        let _ = writeln!(self.classes, "/** {doc} */\n{result} {name}() const;");
        let _ = writeln!(
            self.bodies,
            "inline {result} {}::{name}() const {{ return {body}; }}",
            class.name
        );
    }

    fn member(&mut self, class: &Class, member: &Member) {
        let result = self.sort(&member.sort, member.words.as_deref());
        let id = quote(&member.id);
        let (result, call) = match &member.sort {
            Sort::Link(_) => (result.clone(), format!("link_<{result}>")),
            _ if member.optional => (
                format!("::std::optional<{result}>"),
                format!("optional_<{result}>"),
            ),
            _ => (result.clone(), format!("value_<{result}>")),
        };
        let mut doc = if member.doc.is_empty() {
            format!("The property `{}`.", member.id)
        } else {
            member.doc.clone()
        };
        if let Some(values) = member.sort.described() {
            let _ = write!(doc, " {values}");
        }
        self.function(
            class,
            &member.name(CPP),
            &result,
            &line_doc(&doc),
            &format!("{call}({id})"),
        );
    }

    /// The native objects that a block sets. The class of the kind is only
    /// declared, so that a program includes the headers of the model that it
    /// uses.
    fn native(&mut self, class: &Class) {
        let native = self.document.native(class);
        match native {
            Native::Object(Some(kind)) | Native::Objects(Some(kind)) => {
                let kinds = self.interface.linked(&[kind]);
                let kind = match &kinds[..] {
                    [kind] => full(self.interface, kind),
                    _ => ANY.into(),
                };
                if let Some((space, name)) = kind.rsplit_once("::") {
                    let names = self.kinds.entry(space[2..].to_owned()).or_default();
                    names.insert(name.to_owned());
                }
                let header = kind
                    .split("::")
                    .nth(3)
                    .unwrap_or("kinds")
                    .trim_end_matches('_');
                let _ = writeln!(
                    self.classes,
                    "/**\n * The native object that the block sets, with its types and its links. A program that\n \
                     * calls it includes bigip/model/{header}.hpp.\n */\n\
                     template <typename Kind = {kind}> Kind object() const {{ return native_<Kind>(); }}"
                );
            }
            Native::Object(None) => {
                let doc = "The native object that the block sets, with its types and its links.";
                self.function(class, "object", ANY, doc, &format!("native_<{ANY}>()"));
            }
            Native::View => {
                let doc =
                    "The native objects that the document sets, as a view of a device has them.";
                self.function(class, "view", "::bigip::View", doc, "native_view_()");
            }
            Native::Objects(None) | Native::None => {}
        }
        if matches!(native, Native::Objects(_)) {
            let doc = "Each native object that the block sets, the main one first.";
            let result = format!("::std::vector<{ANY}>");
            self.function(class, "native_objects", &result, doc, "natives_()");
        }
    }

    fn words(&self, out: &mut String) {
        let mut written = BTreeSet::new();
        for class in &self.document.classes {
            for member in self.document.members(class) {
                let (Some(own), Some(known)) = (&member.words, member.sort.words()) else {
                    continue;
                };
                if !written.insert(own.clone()) {
                    continue;
                }
                let _ = writeln!(
                    out,
                    "/** The words of `{}` of `{}`. A property gives them as a bigip::model::Word. */\nenum class {own} {{",
                    member.id, class.id
                );
                for word in known {
                    let name = word_name(&plain(word));
                    let _ = writeln!(out, "    {name}, /**< `{}` */", line_doc(word));
                }
                let texts: Vec<_> = known.iter().map(|word| quote(word)).collect();
                let _ = writeln!(
                    out,
                    "    unrecognised /**< A word that this version does not know. */\n}};\n\
                     /** The words of the engine, in the order of the enum. */\n\
                     constexpr ::std::array<::std::string_view, {}> catalogue_words({own}) noexcept {{\n\
                     return {{{{{}}}}};\n}}\n",
                    texts.len(),
                    texts.join(", ")
                );
            }
        }
    }

    fn class(&mut self, class: &Class) {
        let name = &class.name;
        let above = self.document.above(class);
        let base = above.map_or(OBJECT, |above| &above.name);
        let base_name = base.rsplit("::").next().unwrap_or(base);
        let _ = writeln!(
            self.classes,
            "{}class {name} : public {base} {{\npublic:\n\
             /** The class in the document. */\n\
             static constexpr const char *class_id = {};\n\
             using {base}::{base_name};",
            block_doc(&class.doc()),
            quote(&class.id)
        );
        match self.document.others(class) {
            Some(Sort::Object(_)) => self.function(
                class,
                "objects",
                "::bigip::document::Objects",
                "The objects by the names that the document gives.",
                "::bigip::document::Objects(others_())",
            ),
            Some(sort) => {
                let result = format!("::std::map<::std::string, {}>", self.sort(&sort, None));
                self.function(
                    class,
                    "entries",
                    &result,
                    "The values with a name that the document gives.",
                    &format!("read_<{result}>(others_(), \"\")"),
                );
            }
            None => {}
        }
        self.native(class);
        for member in self.document.members(class) {
            self.member(class, &member);
        }
        self.classes.push_str("};\n\n");
        self.bodies.push('\n');
    }

    fn file(mut self, engine: &str, module: &str, title: &str) -> String {
        // A class comes after the class that it extends.
        for class in &self.document.classes {
            self.class(class);
        }
        let guard = format!(
            "TCL_LSP_BIGIP_BINDING_DOCUMENT_{}_HPP",
            module.to_uppercase()
        );
        let version = &self.document.schema.version;
        let mut out = String::from(HEADER);
        let _ = writeln!(
            out,
            "#ifndef {guard}\n#define {guard}\n\n#include \"../document.hpp\"\n\n\
             /**\n * @file\n * The classes of the documents of {title}, version {version}. document.hpp has the rules.\n */\n"
        );
        for (space, names) in &self.kinds {
            let _ = writeln!(out, "namespace {space} {{");
            for name in names {
                let _ = writeln!(out, "class {name};");
            }
            out.push_str("}\n");
        }
        let _ = writeln!(out, "namespace bigip::document::{module} {{\n");
        for class in &self.document.classes {
            let _ = writeln!(out, "class {};", class.name);
        }
        out.push('\n');
        self.words(&mut out);
        out.push_str(&self.classes);
        out.push_str(&self.bodies);
        let engine = quote(engine);
        let _ = write!(
            out,
            "/**\n * Reads the JSON text of a document, and checks it. It does no I/O.\n \
             * @throws invalid_error If the text is not JSON. Document::findings() has what does not follow the types.\n */\n\
             inline Document parse(::std::string_view json) {{ return Document({engine}, nullptr, json); }}\n\
             /** Reads one object that is not in a whole document, such as `parse<Pool>(json)`. */\n\
             template <typename Class> Document parse(::std::string_view json) {{ return Document({engine}, Class::class_id, json); }}\n\n}}\n\n#endif\n"
        );
        out
    }
}

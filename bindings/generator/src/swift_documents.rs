// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Swift sources of the target `BigipDocument`: one file for each engine,
//! such as `As3.swift` with the namespace `As3`, and a class for each block.
//! The base, `Documents.swift`, is written by hand.

use std::{fmt::Write as _, path::PathBuf};

use bigip_control_generator::{
    Interface, Language,
    documents::{Class, Document, ENGINES, Member, Native, Sort, pascal},
    module_name,
};

use crate::{
    Files,
    swift::{ERROR, HEADER, doc, words},
};

const SWIFT: Language = Language::Swift;
const MODULE: &str = "BigipDocument";

pub(crate) fn files(interface: &Interface) -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let document = Document::of(engine).expect("the engine has its types");
        let source = Source {
            interface,
            document: &document,
            space: pascal(module),
        };
        files.insert(
            PathBuf::from(format!("{}.swift", source.space)),
            source.file(engine, title),
        );
    }
    files
}

/// The type of a value, and the function that reads it.
struct Typed {
    class: String,
    form: String,
}

struct Source<'a> {
    interface: &'a Interface,
    document: &'a Document,
    /// The namespace of the engine, such as `As3`.
    space: String,
}

impl Source<'_> {
    fn class_of(&self, ids: &[String]) -> String {
        match ids {
            [id] => self.document.class(id).map(|class| self.full(class)),
            _ => None,
        }
        .unwrap_or_else(|| format!("{MODULE}.Block"))
    }

    fn full(&self, class: &Class) -> String {
        format!("{MODULE}.{}.{}", self.space, class.name)
    }

    fn sort(&self, sort: &Sort, words: Option<&str>) -> Typed {
        let plain = |class: &str, name: &str| Typed {
            class: class.into(),
            form: format!("{MODULE}._Form.{name}"),
        };
        match sort {
            Sort::Words(_) if words.is_some() => {
                let words = words.unwrap_or_default();
                plain(words, &format!("word({words}.self)"))
            }
            Sort::Text | Sort::Words(_) => plain("Swift.String", "text"),
            Sort::Integer => plain("Swift.Int", "integer"),
            Sort::Number => plain("Swift.Double", "number"),
            Sort::Flag => plain("Swift.Bool", "flag"),
            Sort::Address => plain("BigipModel.IPNetwork", "network"),
            Sort::Time => plain("Foundation.Date", "time"),
            Sort::Json => plain("Swift.String", "json"),
            Sort::Any(_) => plain("BigipDocument.DocumentValue", "any"),
            Sort::Object(ids) => {
                let class = self.class_of(ids);
                plain(&class, &format!("block({class}.self)"))
            }
            Sort::Link(link) => {
                let class = self.class_of(&link.classes);
                plain(
                    &format!("{MODULE}.Reference<{class}>"),
                    &format!("reference({class}.self)"),
                )
            }
            Sort::List(each) => {
                let each = self.sort(each, words);
                plain(
                    &format!("[{}]", each.class),
                    &format!("list({})", each.form),
                )
            }
            Sort::Map(each) => {
                let each = self.sort(each, words);
                plain(
                    &format!("[Swift.String: {}]", each.class),
                    &format!("map({})", each.form),
                )
            }
        }
    }

    fn property(out: &mut String, name: &str, result: &str, call: &str, text: &str) {
        let _ = write!(
            out,
            "\n{}public final var {name}: {result} {{\nget throws({ERROR}) {{ try {call} }}\n}}\n",
            doc(text)
        );
    }

    /// The properties that the block has beside those of the document.
    fn added(&self, class: &Class) -> Vec<[String; 4]> {
        let mut added = Vec::new();
        let mut add = |name: &str, result: &str, call: &str, text: &str| {
            added.push([name, result, call, text].map(str::to_owned));
        };
        match self.document.others(class) {
            Some(Sort::Object(_)) => add(
                "objects",
                "[Swift.String: BigipDocument.Block]",
                "_entries(BigipDocument._Form.block(BigipDocument.Block.self))",
                "The objects by the names that the document gives.",
            ),
            Some(sort) => {
                let each = self.sort(&sort, None);
                add(
                    "entries",
                    &format!("[Swift.String: {}]", each.class),
                    &format!("_entries({})", each.form),
                    "The values with a name that the document gives.",
                );
            }
            None => {}
        }
        let native = self.document.native(class);
        if let Native::Object(kind) | Native::Objects(kind @ Some(_)) = native {
            let (result, call) = match &self.interface.linked(kind.as_slice())[..] {
                [kind] => {
                    let kind = format!(
                        "BigipModel.{}.{}",
                        module_name(SWIFT, &kind.module),
                        kind.class(SWIFT)
                    );
                    (kind.clone(), format!("_native({kind}.self)"))
                }
                _ => ("any BigipModel.BigipObject".into(), "_native()".into()),
            };
            let text = "The native object that the block sets, with its types and its links.";
            add("object", &result, &call, text);
        }
        if matches!(native, Native::Objects(_)) {
            add(
                "nativeObjects",
                "[any BigipModel.BigipObject]",
                "_natives()",
                "Each native object that the block sets, the main one first.",
            );
        }
        if matches!(native, Native::View) {
            let text = "The native objects that the document sets, as a view of a device has them.";
            add("view", "BigipAdaptor.View", "_view()", text);
        }
        added
    }

    fn member(&self, out: &mut String, class: &Class, member: &Member) {
        let name = member.name(SWIFT);
        let known = member.sort.words().filter(|known| !known.is_empty());
        let own = known.map(|known| {
            let own = pascal(name.trim_matches(['_', '`']));
            let own = match &*own {
                "Type" | "Protocol" | "Self" => format!("{own}Word"),
                _ => own,
            };
            (own, known)
        });
        let full = own
            .as_ref()
            .map(|(own, _)| format!("{}.{own}", self.full(class)));
        let typed = self.sort(&member.sort, full.as_deref());
        let mut text = if member.doc.is_empty() {
            format!("`{}`.", member.id)
        } else {
            member.doc.clone()
        };
        if let Some(values) = member.sort.described() {
            let _ = write!(text, " {values}");
        }
        let (result, read) = if member.optional {
            (format!("{}?", typed.class), "_read")
        } else {
            (typed.class, "_need")
        };
        let id = serde_json::Value::from(&*member.id);
        Self::property(
            out,
            &name,
            &result,
            &format!("{read}({id}, {})", typed.form),
            &text,
        );
        if let Some((own, known)) = own {
            words(out, &own, &member.id, known.iter().copied());
        }
    }

    fn class(&self, out: &mut String, class: &Class) {
        let above = self
            .document
            .above(class)
            .map_or_else(|| format!("{MODULE}.Block"), |above| self.full(above));
        let _ = write!(
            out,
            "\n{}public class {}: {above}, @unchecked Swift.Sendable {{\n\
             public override class var classID: Swift.String {{ {} }}\n",
            doc(&class.doc()),
            class.name,
            serde_json::Value::from(&*class.id)
        );
        let above = self.document.above(class);
        let inherited = above.map_or_else(Vec::new, |above| self.added(above));
        for [name, result, call, text] in self.added(class) {
            if inherited.iter().all(|[other, ..]| *other != name) {
                Self::property(out, &name, &result, &call, &text);
            }
        }
        for member in self.document.members(class) {
            self.member(out, class, &member);
        }
        out.push_str("}\n");
    }

    fn file(&self, engine: &str, title: &str) -> String {
        let space = &self.space;
        let (root, found) = match self.document.root() {
            Sort::Object(ids) => {
                let class = self.class_of(&ids);
                let cast = if class == format!("{MODULE}.Block") {
                    "let root".into()
                } else {
                    format!("let root = root as? {class}")
                };
                (
                    class,
                    format!("case .block(let root)? = try source.root(), {cast}"),
                )
            }
            _ => (
                format!("{MODULE}.DocumentValue"),
                "let root = try source.root()".into(),
            ),
        };
        let found = found.trim_end_matches(", let root").to_owned();
        let mut out = String::from(HEADER);
        let _ = write!(
            out,
            "import BigipAdaptor\nimport BigipErrors\nimport BigipModel\nimport Foundation\n\n\
             /// The documents of {title} {}: a class for each block.\n\
             public enum {space}: BigipDocument.DocumentEngine {{\n\
             public static let engine: Swift.String = \"{engine}\"\n\n\
             /// Reads a document and checks it. It does no I/O. What does not follow the types is in\n\
             /// `findings`, and is no error here.\n\
             public static func parse(_ json: Swift.String) throws({ERROR}) -> BigipDocument.Document<{root}> {{\n\
             let source = try read(json)\n\
             guard {found} else {{\n\
             throw .document(\"type\", \"the document is not of {title}\")\n}}\n\
             return BigipDocument.Document(root: root, source: source)\n}}\n\n\
             public static func block(_ id: Swift.String) -> BigipDocument.Block.Type? {{\nswitch id {{\n",
            self.document.schema.version,
        );
        for class in &self.document.classes {
            let _ = writeln!(
                out,
                "case {}: {}.self",
                serde_json::Value::from(&*class.id),
                self.full(class)
            );
        }
        let _ = write!(out, "default: nil\n}}\n}}\n}}\n\nextension {space} {{");
        for class in &self.document.classes {
            self.class(&mut out, class);
        }
        out.push_str("}\n");
        out
    }
}

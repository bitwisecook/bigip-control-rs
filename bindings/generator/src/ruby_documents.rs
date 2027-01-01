// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Ruby modules of `BigIP::Document`. Each file of `lib/bigip/document`
//! builds the classes of the documents of one engine at its first use, with
//! `BigIP::Document.build`, and has generated RBS signatures in
//! `sig/bigip/document`. The folder of the generator is `bindings/ruby`.

use std::{fmt::Write as _, path::PathBuf};

use bigip_control_generator::{
    Interface, Language,
    documents::{Class, Document, ENGINES, Native, Sort, Target, plain},
    module_name,
};

use crate::{
    Files,
    ruby::{HEADER, comment, method, quote, symbol},
};

const RB: Language = Language::Ruby;

/// The most classes that a type names one by one.
const MOST: usize = 6;

pub(crate) fn files(interface: &Interface) -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let constant: String = module
            .split('_')
            .map(|word| word[..1].to_uppercase() + &word[1..])
            .collect();
        let document = Document::of(engine).expect("the engine has its types");
        files.insert(
            PathBuf::from(format!("lib/bigip/document/{module}.rb")),
            module_file(engine, module, &constant, title),
        );
        let signature = Signature {
            document: &document,
            interface,
        };
        files.insert(
            PathBuf::from(format!("sig/bigip/document/{module}.rbs")),
            signature.file(&constant, title),
        );
    }
    files
}

fn module_file(engine: &str, file: &str, constant: &str, title: &str) -> String {
    let mut out = String::from(HEADER);
    out.push_str("require_relative \"documents\"\n\nmodule BigIP\n  module Document\n");
    out.push_str(&comment(
        &format!(
            "The documents of {title}: +parse+, and a class for each block. The first use builds the\n\
             classes; sig/bigip/document/{file}.rbs has their signatures."
        ),
        "    ",
    ));
    let _ = writeln!(
        out,
        "    module {constant}\n      Document.build(self, {})\n    end\n  end\nend",
        quote(engine)
    );
    out
}

struct Signature<'i> {
    document: &'i Document,
    interface: &'i Interface,
}

impl Signature<'_> {
    fn classes(&self, ids: &[String]) -> Vec<String> {
        let found = ids.iter().filter_map(|id| self.document.class(id));
        let names: Vec<_> = found.map(|class| class.name.to_string()).collect();
        if names.is_empty() || names.len() != ids.len() || names.len() > MOST {
            return vec!["::BigIP::Document::Block".into()];
        }
        names
    }

    /// The classes of some native kinds.
    fn kinds(&self, kinds: &[&str]) -> String {
        let kinds = self.interface.linked(kinds);
        if kinds.is_empty() || kinds.len() > MOST {
            return "::BigIP::Model::KindObject".into();
        }
        let names = kinds.iter().map(|kind| {
            format!(
                "::BigIP::Model::{}::{}",
                module_name(RB, &kind.module),
                kind.class(RB)
            )
        });
        names.collect::<Vec<_>>().join(" | ")
    }

    fn link(&self, link: &Target) -> Vec<String> {
        let mut members = Vec::new();
        if !link.classes.is_empty() {
            members.extend(self.classes(&link.classes));
        }
        if link.device {
            let names = self.kinds(&link.kinds);
            members.push(format!("::BigIP::Document::DeviceLink[{names}]"));
        }
        members.extend(link.words.iter().map(|word| quote(word)));
        if link.free {
            members.extend(["::BigIP::Document::Block".into(), "untyped".into()]);
        }
        members
    }

    fn sort(&self, sort: &Sort) -> String {
        match sort {
            Sort::Text => "String".into(),
            Sort::Words(words) => {
                let mut words: Vec<_> = words.iter().map(|word| symbol(&plain(word))).collect();
                words.push("String".into());
                words.join(" | ")
            }
            Sort::Integer => "Integer".into(),
            Sort::Number => "(Float | Integer)".into(),
            Sort::Flag => "bool".into(),
            Sort::Address => "::BigIP::Network".into(),
            Sort::Time => "Time".into(),
            Sort::Json => "untyped".into(),
            Sort::Object(ids) => self.classes(ids).join(" | "),
            Sort::Link(link) => self.link(link).join(" | "),
            Sort::List(each) => format!("Array[{}]", self.sort(each)),
            Sort::Map(each) => format!("Hash[String, {}]", self.sort(each)),
            Sort::Any(own) => {
                let own: Vec<_> = own.iter().map(|one| self.sort(one)).collect();
                own.join(" | ")
            }
        }
    }

    fn class(&self, out: &mut String, class: &Class) {
        let document = self.document;
        let base = document
            .above(class)
            .map_or("::BigIP::Document::Block", |above| &above.name);
        out.push('\n');
        out.push_str(&comment(&class.doc().replace('`', "``"), "      "));
        let _ = writeln!(out, "      class {} < {base}", class.name);
        let mut property = |name: &str, result: &str, doc: &str| {
            out.push('\n');
            out.push_str(&comment(&doc.replace('`', "``"), "        "));
            let _ = writeln!(out, "        def {}: () -> {result}", method(name));
        };
        match document.others(class) {
            Some(Sort::Object(ids)) => {
                let each = match self.classes(&ids).join(" | ").as_str() {
                    "::BigIP::Document::Block" => "::BigIP::Document::Block".into(),
                    names => format!("{names} | ::BigIP::Document::UnknownBlock"),
                };
                property(
                    "objects",
                    &format!("::BigIP::Document::Objects[{each}]"),
                    "The objects by the names that the document gives.",
                );
            }
            Some(sort) => property(
                "entries",
                &format!("Hash[String, {}]", self.sort(&sort)),
                "The values with a name that the document gives.",
            ),
            None => {}
        }
        let native = document.native(class);
        match native {
            Native::Object(kind) | Native::Objects(kind @ Some(_)) => property(
                "object",
                &kind.map_or_else(
                    || "::BigIP::Model::KindObject".into(),
                    |kind| format!("({})", self.kinds(&[kind])),
                ),
                "The native object that the block sets, with its types and its links.",
            ),
            Native::View => property(
                "view",
                "::BigIP::View",
                "The native objects that the document sets, as a view of a device has them.",
            ),
            _ => {}
        }
        if matches!(native, Native::Objects(_)) {
            property(
                "native_objects",
                "Array[::BigIP::Model::KindObject]",
                "Each native object that the block sets, the main one first.",
            );
        }
        for member in document.members(class) {
            let nil = if member.optional { "?" } else { "" };
            let result = format!("({}){nil}", self.sort(&member.sort));
            property(&member.name(RB), &result, &member.doc);
        }
        out.push_str("      end\n");
    }

    fn file(&self, constant: &str, title: &str) -> String {
        let document = self.document;
        let mut out = String::from(HEADER);
        let root = self.sort(&document.root());
        let _ = write!(
            out,
            "module BigIP\n  module Document\n    # The documents of {title} {}.\n    \
             module {constant}\n      type root = {root}\n\n",
            document.schema.version
        );
        out.push_str(&comment(
            "Reads a document, as its JSON text or as the parsed value, and checks it. It does no I/O.\n\
             What does not follow the types is in Declaration#findings, and is no error here. With a\n\
             class, it reads one block that is not in a whole document, such as a reply of the engine.",
            "      ",
        ));
        out.push_str(
            "      def self.parse: (String | Hash[untyped, untyped] | Array[untyped] document) -> ::BigIP::Document::Declaration[root]\n\
             \x20                   | [T] (String | Hash[untyped, untyped] | Array[untyped] document, ::BigIP::Document::_Type[T] type) -> ::BigIP::Document::Declaration[T]\n",
        );
        for class in &document.classes {
            self.class(&mut out, class);
        }
        out.push_str("    end\n  end\nend\n");
        out
    }
}

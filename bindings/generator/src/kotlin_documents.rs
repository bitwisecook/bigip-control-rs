// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Kotlin properties of the Java classes of the documents, in
//! `io.github.bitwisecook.bigip.kotlin.document`: one file for each engine,
//! with a `val` for each property of a block.

use std::{collections::BTreeSet, fmt::Write as _, path::PathBuf};

use bigip_control_generator::{
    Interface, Language,
    documents::{Class, Document, ENGINES, Member, Native, Sort, pascal},
    module_name,
};

use crate::{
    Files,
    java::MODEL,
    java_documents::{self, BASE, front, package},
    kotlin::{HEADER, comment, doc_text, escaped},
};

const JAVA: Language = Language::Java;
const PACKAGE: &str = "io.github.bitwisecook.bigip.kotlin.document";

pub(crate) fn files(interface: &Interface) -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let document = Document::of(engine).expect("the engine has its types");
        let package = package(module);
        let scope = Scope {
            interface,
            document: &document,
            java: format!("{BASE}.{package}"),
            taken: document
                .classes
                .iter()
                .map(|one| one.name.clone())
                .collect(),
            imports: BTreeSet::new(),
            body: String::new(),
        };
        let front = front(module);
        files.insert(
            PathBuf::from(format!("{package}/{}.kt", pascal(module))),
            scope.file(&package, &front, title),
        );
    }
    files
}

struct Scope<'a> {
    interface: &'a Interface,
    document: &'a Document,
    /// The Java package of the engine.
    java: String,
    taken: BTreeSet<String>,
    imports: BTreeSet<String>,
    body: String,
}

impl Scope<'_> {
    /// A class of the binding: its simple name, unless a class of the engine
    /// has it.
    fn own(&mut self, full: &str) -> String {
        let simple = full.rsplit('.').next().unwrap_or(full);
        // Two modules of the model can have a class with the same name.
        let ends = |other: &&String| other.rsplit('.').next() == Some(simple);
        let other = self.imports.iter().find(ends);
        if self.taken.contains(simple) || other.is_some_and(|other| other != full) {
            full.to_owned()
        } else {
            self.imports.insert(full.to_owned());
            simple.to_owned()
        }
    }

    /// A class of the engine. The name can also be one of Kotlin.
    fn class(&mut self, name: &str) -> String {
        self.imports.insert(format!("{}.{name}", self.java));
        name.to_owned()
    }

    fn class_of(&mut self, ids: &[String]) -> String {
        let document = self.document;
        match ids {
            [id] if document.class(id).is_some() => {
                let name = &document.class(id).expect("it is there").name;
                self.class(name)
            }
            _ => self.own(&format!("{BASE}.Block")),
        }
    }

    /// A type of Kotlin, by its full name if a class of the engine hides it.
    fn kotlin(&self, full: &str) -> String {
        let simple = full.rsplit('.').next().unwrap_or(full);
        // Two modules of the model can have a class with the same name.
        let ends = |other: &&String| other.rsplit('.').next() == Some(simple);
        let other = self.imports.iter().find(ends);
        if self.taken.contains(simple) || other.is_some_and(|other| other != full) {
            full
        } else {
            simple
        }
        .to_owned()
    }

    fn sort(&mut self, sort: &Sort, words: Option<&str>) -> String {
        match sort {
            Sort::Words(_) if words.is_some() => format!(
                "{}<{}>",
                self.own(&format!("{MODEL}.ValueOrText")),
                words.unwrap_or_default()
            ),
            Sort::Text | Sort::Words(_) => self.kotlin("kotlin.String"),
            Sort::Integer => self.kotlin("kotlin.Long"),
            Sort::Number => self.kotlin("kotlin.Double"),
            Sort::Flag => self.kotlin("kotlin.Boolean"),
            Sort::Address => self.own(&format!("{MODEL}.Network")),
            Sort::Time => "java.time.Instant".into(),
            Sort::Json | Sort::Any(_) => self.kotlin("kotlin.Any"),
            Sort::Object(ids) => self.class_of(ids),
            Sort::Link(link) => {
                let to = self.class_of(&link.classes);
                format!("{}<{to}>", self.own(&format!("{BASE}.Reference")))
            }
            Sort::List(each) => {
                let each = self.sort(each, words);
                format!("{}<{each}>", self.kotlin("kotlin.collections.List"))
            }
            Sort::Map(each) => {
                let each = self.sort(each, words);
                let (map, text) = (
                    self.kotlin("kotlin.collections.Map"),
                    self.kotlin("kotlin.String"),
                );
                format!("{map}<{text}, {each}>")
            }
        }
    }

    fn val(&mut self, owner: &str, name: &str, result: &str, call: &str, doc: &str) {
        self.body.push('\n');
        comment(&doc_text(doc), &mut self.body);
        let _ = writeln!(
            self.body,
            "val {owner}.{}: {result} get() = {call}",
            escaped(name)
        );
    }

    fn native(&mut self, class: &Class, owner: &str) {
        let native = self.document.native(class);
        if let Native::Object(kind) | Native::Objects(kind @ Some(_)) = native {
            let interface = self.interface;
            let kind = match &interface.linked(kind.as_slice())[..] {
                [kind] => format!(
                    "{MODEL}.{}.{}",
                    module_name(JAVA, &kind.module),
                    kind.class(JAVA)
                ),
                _ => format!("{MODEL}.BigipObject"),
            };
            let kind = self.own(&kind);
            let doc = "The native object that the block sets, with its types and its links.";
            self.val(owner, "object", &kind, "`object`()", doc);
        }
        if matches!(native, Native::Objects(_)) {
            let object = self.own(&format!("{MODEL}.BigipObject"));
            let list = self.kotlin("kotlin.collections.List");
            let doc = "Each native object that the block sets, the main one first.";
            self.val(
                owner,
                "nativeObjects",
                &format!("{list}<{object}>"),
                "nativeObjects()",
                doc,
            );
        }
        if matches!(native, Native::View) {
            let view = self.own("io.github.bitwisecook.bigip.adaptor.View");
            let doc = "The native objects that the document sets, as a view of a device has them.";
            self.val(owner, "view", &view, "view()", doc);
        }
    }

    fn member(&mut self, owner: &str, member: &Member) {
        let words = member
            .sort
            .words()
            .filter(|known| !known.is_empty())
            .map(|_| {
                format!(
                    "{owner}.{}",
                    java_documents::words_name(&self.taken, member)
                )
            });
        let mut result = self.sort(&member.sort, words.as_deref());
        let method = member.name(JAVA);
        let mut call = format!("{}()", escaped(&method));
        if member.sort == Sort::Time {
            result = self.own("kotlin.time.Instant");
        }
        if member.optional {
            result.push('?');
            call.push_str(match &member.sort {
                Sort::Integer | Sort::Number | Sort::Time => {
                    self.imports
                        .insert("io.github.bitwisecook.bigip.kotlin.model.orNull".into());
                    ".orNull()"
                }
                _ => ".orElse(null)",
            });
        } else if member.sort == Sort::Time {
            self.imports.insert("kotlin.time.toKotlinInstant".into());
            call.push_str(".toKotlinInstant()");
        }
        let mut doc = if member.doc.is_empty() {
            format!("`{}`.", member.id)
        } else {
            member.doc.clone()
        };
        if let Some(values) = member.sort.described() {
            let _ = write!(doc, " {values}");
        }
        self.val(owner, &member.name(Language::Kotlin), &result, &call, &doc);
    }

    fn file(mut self, package: &str, front: &str, title: &str) -> String {
        let document = self.document;
        for class in &document.classes {
            let owner = self.class(&class.name);
            match document.others(class) {
                Some(Sort::Object(_)) => {
                    let block = self.own(&format!("{BASE}.Block"));
                    let blocks = format!("{}<{block}>", self.own(&format!("{BASE}.Blocks")));
                    let doc = "The objects by the names that the document gives.";
                    self.val(&owner, "objects", &blocks, "objects()", doc);
                }
                Some(sort) => {
                    let each = self.sort(&sort, None);
                    let (map, text) = (
                        self.kotlin("kotlin.collections.Map"),
                        self.kotlin("kotlin.String"),
                    );
                    let doc = "The values with a name that the document gives.";
                    self.val(
                        &owner,
                        "entries",
                        &format!("{map}<{text}, {each}>"),
                        "entries()",
                        doc,
                    );
                }
                None => {}
            }
            self.native(class, &owner);
            for member in document.members(class) {
                self.member(&owner, &member);
            }
        }
        let block = self.own(&format!("{BASE}.Block"));
        let read = self.own(&format!("{BASE}.Document"));
        let parser = self.own(&format!("{}.{front}", self.java));
        let text = self.kotlin("kotlin.String");
        let space = front.trim_end_matches("Documents");
        let mut out = String::from(HEADER);
        let _ = write!(
            out,
            "@file:Suppress(\"unused\")\n\npackage {PACKAGE}.{package}\n\n"
        );
        for import in &self.imports {
            let _ = writeln!(out, "import {import}");
        }
        let _ = write!(
            out,
            "\n/** Reads a block of the documents of {title} that is not in a whole document. */\n\
             inline fun <reified T : {block}> parse{space}(json: {text}): {read}<T> = {parser}.parse(json, T::class.java)\n"
        );
        out.push_str(&self.body);
        out
    }
}

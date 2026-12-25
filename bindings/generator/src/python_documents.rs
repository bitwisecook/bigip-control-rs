// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The Python modules of `bigip_control.document`. Each module builds its
//! classes at import, with `bigip_control.document._documents.build`, and has
//! a generated stub with the types.

use std::{collections::BTreeSet, fmt::Write as _, path::PathBuf};

use bigip_control_generator::{
    Interface, Language, constant_name,
    documents::{Class, Document, ENGINES, Native, Sort, Target, plain},
};

use crate::{
    Files,
    python::{HEADER, docstring, quote},
};

const PY: Language = Language::Python;

/// The most classes that a type names one by one.
const MOST: usize = 6;

pub(crate) fn files(interface: &Interface) -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let document = Document::of(engine).expect("the engine has its types");
        files.insert(
            PathBuf::from(format!("{module}.py")),
            module_file(engine, title),
        );
        let stub = Stub {
            document: &document,
            interface,
            imports: BTreeSet::new(),
            words: BTreeSet::new(),
            exported: vec!["parse".into()],
            out: String::new(),
        };
        files.insert(PathBuf::from(format!("{module}.pyi")), stub.file(title));
    }
    files
}

fn module_file(engine: &str, title: &str) -> String {
    let mut out = String::from(HEADER);
    let _ = writeln!(
        out,
        "\"\"\"The documents of {title}: ``parse``, and a class for each block. The classes\n\
         are built at import; the stub has their types.\"\"\"\n"
    );
    out.push_str("from bigip_control.document._documents import build\n\n");
    let _ = writeln!(out, "build(globals(), {})", quote(engine));
    out
}

struct Stub<'i> {
    document: &'i Document,
    interface: &'i Interface,
    imports: BTreeSet<String>,
    /// The classes of words that the stub has.
    words: BTreeSet<String>,
    exported: Vec<String>,
    out: String,
}

impl Stub<'_> {
    fn classes(&self, ids: &[String]) -> Vec<String> {
        let found = ids.iter().filter_map(|id| self.document.class(id));
        let names: Vec<_> = found.map(|class| class.name.clone()).collect();
        if names.is_empty() || names.len() != ids.len() || names.len() > MOST {
            return vec!["DocumentObject".into()];
        }
        names
    }

    /// The classes of some native kinds.
    fn kinds(&mut self, kinds: &[&str]) -> String {
        let kinds = self.interface.linked(kinds);
        if kinds.is_empty() || kinds.len() > MOST {
            return "Object".into();
        }
        let names = kinds.iter().map(|kind| {
            let module = bigip_control_generator::module_name(PY, &kind.module);
            let name = format!("_{module}.{}", kind.class(PY));
            self.imports.insert(module);
            name
        });
        names.collect::<Vec<_>>().join(" | ")
    }

    /// The members of the type of a link.
    fn link(&mut self, link: &Target) -> Vec<String> {
        let mut members = Vec::new();
        if !link.classes.is_empty() {
            members.extend(self.classes(&link.classes));
        }
        if link.device {
            let names = self.kinds(&link.kinds);
            members.push(format!("DeviceLink[{names}]"));
        }
        if !link.words.is_empty() {
            let words: Vec<_> = link.words.iter().map(|word| quote(word)).collect();
            members.push(format!("Literal[{}]", words.join(", ")));
        }
        if link.free {
            members.extend(["DocumentObject".into(), "JsonValue".into()]);
        }
        members
    }

    fn sort(&mut self, sort: &Sort, words: Option<&str>) -> String {
        match sort {
            Sort::Text => "str".into(),
            Sort::Words(_) => words.unwrap_or("str").into(),
            Sort::Integer => "int".into(),
            Sort::Number => "float".into(),
            Sort::Flag => "bool".into(),
            Sort::Address => "Network".into(),
            Sort::Time => "datetime".into(),
            Sort::Json => "JsonValue".into(),
            Sort::Object(ids) => self.classes(ids).join(" | "),
            Sort::Link(link) => self.link(link).join(" | "),
            Sort::List(each) => format!("tuple[{}, ...]", self.sort(each, words)),
            Sort::Map(each) => format!("Mapping[str, {}]", self.sort(each, words)),
            Sort::Any(own) => {
                let own: Vec<_> = own.iter().map(|one| self.sort(one, None)).collect();
                own.join(" | ")
            }
        }
    }

    fn property(&mut self, name: &str, result: &str, doc: &str) {
        let end = if doc.is_empty() { " ..." } else { "" };
        let _ = writeln!(
            self.out,
            "    @property\n    def {name}(self) -> {result}:{end}"
        );
        if !doc.is_empty() {
            self.out.push_str(&docstring(doc, "        "));
        }
    }

    fn class(&mut self, class: &Class) {
        let document = self.document;
        let members = document.members(class);
        for member in &members {
            let (Some(name), Some(words)) = (&member.words, member.sort.words()) else {
                continue;
            };
            if !self.words.insert(name.clone()) {
                continue;
            }
            let _ = writeln!(self.out, "\n\nclass {name}(Word):");
            for word in words {
                let _ = writeln!(
                    self.out,
                    "    {} = {}",
                    constant_name(&plain(word)),
                    quote(word)
                );
            }
            self.exported.push(name.clone());
        }
        let base = document
            .above(class)
            .map_or("DocumentObject", |above| &above.name);
        let _ = writeln!(self.out, "\n\nclass {}({base}):", class.name);
        self.out
            .push_str(&docstring(&class.doc().replace('`', "``"), "    "));
        self.out.push('\n');
        match document.others(class) {
            Some(Sort::Object(ids)) => {
                let each = match self.classes(&ids).join(" | ").as_str() {
                    "DocumentObject" => "DocumentObject".into(),
                    names => format!("{names} | UnknownObject"),
                };
                let text = "The objects by the names that the document gives.";
                self.property("objects", &format!("Objects[{each}]"), text);
            }
            Some(sort) => {
                let each = self.sort(&sort, None);
                let text = "The values with a name that the document gives.";
                self.property("entries", &format!("Mapping[str, {each}]"), text);
            }
            None => {}
        }
        let object = "The native object that the block sets, with its types and its links.";
        let native = document.native(class);
        match native {
            Native::Object(kind) | Native::Objects(kind @ Some(_)) => {
                let kind = kind.map_or_else(|| "Object".into(), |kind| self.kinds(&[kind]));
                self.property("object", &kind, object);
            }
            Native::View => {
                let text =
                    "The native objects that the document sets, as a view of a device has them.";
                self.property("view", "View", text);
            }
            _ => {}
        }
        if matches!(native, Native::Objects(_)) {
            let text = "Each native object that the block sets, the main one first.";
            self.property("native_objects", "tuple[Object, ...]", text);
        }
        for member in &members {
            let mut result = self.sort(&member.sort, member.words.as_deref());
            if member.optional {
                result.push_str(" | None");
            }
            let doc = member.doc.replace('`', "``");
            self.property(&member.name(PY), &result, &doc);
        }
        self.exported.push(class.name.clone());
    }

    fn file(mut self, title: &str) -> String {
        let document = self.document;
        for class in &document.classes {
            self.class(class);
        }
        let root = self.sort(&document.root(), None);
        let mut out = String::from(HEADER);
        let _ = writeln!(
            out,
            "\"\"\"The documents of {title} {}.\"\"\"\n",
            document.schema.version
        );
        out.push_str(
            "from collections.abc import Mapping\n\
             from datetime import datetime\n\
             from typing import Any, Literal, TypeAlias, TypeVar, overload\n\n\
             from bigip_control import View\n\
             from bigip_control.document._documents import (\n    \
             DeviceLink, Document, DocumentObject, JsonValue, Objects, UnknownObject,\n)\n",
        );
        for module in &self.imports {
            let _ = writeln!(out, "from bigip_control.model import {module} as _{module}");
        }
        out.push_str(
            "from bigip_control.model._kinds import Object, Word\n\
             from bigip_control.model.addresses import Network\n\n\
             _T = TypeVar(\"_T\", bound=DocumentObject)\n",
        );
        out.push_str(&self.out);
        let _ = writeln!(
            out,
            "\n\n_Root: TypeAlias = {root}\n\n\n\
             @overload\n\
             def parse(document: str | bytes | Mapping[str, Any] | list[Any]) -> Document[_Root]:"
        );
        out.push_str(&docstring(
            "Reads a document, as its JSON text or as the parsed value, and checks it.\n\n\
             It does no I/O. What does not follow the types is in ``findings``, and is\n\
             no error here. With a class, it reads one object that is not in a whole\n\
             document, such as a reply of the engine.",
            "    ",
        ));
        out.push_str(
            "@overload\n\
             def parse(\n    document: str | bytes | Mapping[str, Any] | list[Any], kind: type[_T]\n\
             ) -> Document[_T]: ...\n",
        );
        self.exported.sort();
        out.push_str("\n\n__all__ = [\n");
        for name in &self.exported {
            let _ = writeln!(out, "    {},", quote(name));
        }
        out.push_str("]\n");
        out
    }
}

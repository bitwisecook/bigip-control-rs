// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The data files of the Tcl documents: `catalogue-<engine>.tcl` has the
//! classes of the documents of one engine. The handwritten
//! `document/documents.tcl` builds them at the first use of the engine.

use std::{fmt::Write as _, path::PathBuf};

use bigip_control_generator::{
    Language,
    documents::{Class, Document, ENGINES, Native, Sort},
};

use crate::{
    Files,
    tcl::{HEADER, list, word},
};

const TCL: Language = Language::Tcl;

pub(crate) fn files() -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let document = Document::of(engine).expect("the engine has its types");
        let mut out = String::from(HEADER);
        let _ = write!(
            out,
            "# The classes of the documents of {title} {}. Each has its ID, the ID of the class that it\n\
             # extends, objects or entries for the names that the user gives, the methods of its native\n\
             # objects, and its properties. A property is its method, and {{name-in-the-document words}}.\n\n\
             ::bigip::document::_engine {module} {{\n",
            document.schema.version
        );
        for described in &document.classes {
            class(&mut out, &document, described);
        }
        out.push_str("}\n");
        files.insert(PathBuf::from(format!("catalogue-{module}.tcl")), out);
    }
    files
}

fn class(out: &mut String, document: &Document, class: &Class) {
    let above = document
        .above(class)
        .map_or_else(|| "{}".into(), |above| list([&*above.id]));
    let others = match document.others(class) {
        Some(Sort::Object(_)) => "objects",
        Some(_) => "entries",
        None => "{}",
    };
    let native = match document.native(class) {
        Native::None => "{}",
        Native::Object(_) => "object",
        Native::Objects(Some(_)) => "{object native_objects}",
        Native::Objects(None) => "native_objects",
        Native::View => "view",
    };
    let _ = writeln!(
        out,
        "    {} {{{} {above} {others} {native} {{",
        word(&class.name),
        list([&*class.id])
    );
    for member in document.members(class) {
        let words = member.sort.words().unwrap_or_default();
        let _ = writeln!(
            out,
            "        {} {{{} {}}}",
            word(&member.name(TCL)),
            list([&*member.id]),
            list(words.iter().copied())
        );
    }
    out.push_str("    }}\n");
}

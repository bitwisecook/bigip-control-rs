// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The C headers of the documents: one for each engine, such as
//! `bigip/document/as3.h`, with a struct and `static inline` functions for
//! each class. The base, `bigip/document.h`, is written by hand.

use std::{collections::BTreeSet, fmt::Write as _, path::PathBuf};

use bigip_control_generator::{
    Language, constant_name,
    documents::{Class, Document, ENGINES, Member, Native, Sort, plain, snake},
};

use crate::{
    Files,
    c::{HEADER, block_doc, line_doc, quote},
};

const C: Language = Language::C;

pub(crate) fn files() -> Files {
    let mut files = Files::new();
    for (engine, module, title) in ENGINES {
        let document = Document::of(engine).expect("the engine has its types");
        files.insert(
            PathBuf::from(format!("{module}.h")),
            header(&document, engine, module, title),
        );
    }
    files
}

/// The name of the struct of a class.
pub(crate) fn struct_name(module: &str, class: &Class) -> String {
    format!("bigip_{module}_{}", snake(&class.name))
}

fn header(document: &Document, engine: &str, module: &str, title: &str) -> String {
    let guard = format!("TCL_LSP_BIGIP_BINDING_DOCUMENT_{}_H", module.to_uppercase());
    let mut out = String::from(HEADER);
    let _ = write!(
        out,
        "#ifndef {guard}\n#define {guard}\n\n#include \"../document.h\"\n\n\
         #ifdef __cplusplus\nextern \"C\" {{\n#endif\n\n\
         /**\n * @file\n * The classes of the documents of {title}, version {}. document.h has the rules.\n */\n\n",
        document.schema.version
    );
    let mut words = BTreeSet::new();
    for class in &document.classes {
        let name = struct_name(module, class);
        let _ = writeln!(
            out,
            "{}typedef struct {name} {{\n    bigip_document_object object; /**< The block, for the functions of each class. */\n}} {name};\n",
            block_doc(&class.doc())
        );
        for member in document.members(class) {
            if let (Some(own), Some(known)) = (&member.words, member.sort.words())
                && words.insert(own.clone())
            {
                word_set(&mut out, module, own, known);
            }
        }
    }
    let _ = writeln!(
        out,
        "/** Reads a document, as bigip_document_parse() does. */\n\
         static inline bigip_result bigip_{module}_parse(const char *json, bigip_document **document, bigip_error **error) {{\n    \
         return bigip_document_parse({}, NULL, json, document, error);\n}}\n",
        quote(engine)
    );
    for class in &document.classes {
        class_functions(&mut out, document, module, class);
    }
    let _ = write!(out, "#ifdef __cplusplus\n}}\n#endif\n#endif\n");
    out
}

/// The enum of a set of words, with its text both ways.
fn word_set(out: &mut String, module: &str, own: &str, known: &[&str]) {
    let name = format!("bigip_{module}_{}", snake(own));
    let upper = name.to_uppercase();
    let _ = writeln!(
        out,
        "/** The words of `{own}`. */\ntypedef enum {name} {{\n    \
         {upper}_UNRECOGNISED = 0, /**< A word that this version does not know. */"
    );
    for word in known {
        let constant = constant_name(&plain(word));
        let _ = writeln!(out, "    {upper}_{constant}, /**< `{}` */", line_doc(word));
    }
    let texts: Vec<_> = known.iter().map(|word| quote(word)).collect();
    let count = texts.len();
    let _ = writeln!(
        out,
        "}} {name};\n\n\
         static const char *const {name}_words[] = {{{}}};\n\n\
         /** The word of a value, or NULL for {upper}_UNRECOGNISED. */\n\
         static inline const char *{name}_text({name} value) {{\n    \
         return (int) value > 0 && (int) value <= {count} ? {name}_words[(int) value - 1] : NULL;\n}}\n\n\
         /** The value of a word, or {upper}_UNRECOGNISED. */\n\
         static inline {name} {name}_from(const char *text) {{\n    \
         return ({name}) bigip_model_word(text, {name}_words, {count});\n}}\n",
        texts.join(", ")
    );
}

/// How C reads a value of a type.
struct Read {
    /// The function of `document.h`, without `bigip_document_as_`.
    call: &'static str,
    /// The type of the result, such as `int64_t *`.
    kind: String,
    /// The parameter, and the class that the function needs.
    to: String,
}

fn read(document: &Document, module: &str, sort: &Sort) -> Read {
    let plain = |call, kind: &str| Read {
        call,
        kind: kind.into(),
        to: "value".into(),
    };
    let object = |ids: &[&str]| {
        let one = match ids {
            [id] => document.class(id),
            _ => None,
        };
        let (kind, to) = one.map_or_else(
            || ("bigip_document_object *".into(), "NULL, value".into()),
            |class| {
                (
                    format!("{} *", struct_name(module, class)),
                    format!("{}, &value->object", quote(&class.id)),
                )
            },
        );
        Read {
            call: "object",
            kind,
            to,
        }
    };
    match sort {
        Sort::Text | Sort::Words(_) => plain("text", "const char **"),
        Sort::Integer => plain("integer", "int64_t *"),
        Sort::Number => plain("number", "double *"),
        Sort::Flag => plain("flag", "bool *"),
        Sort::Address => plain("network", "const bigip_network **"),
        Sort::Time => plain("time", "time_t *"),
        sort => match &*sort.classes() {
            ids if ids.is_empty() || is_mixed(sort) => {
                plain("value", "const bigip_document_value **")
            }
            ids => object(ids),
        },
    }
}

/// A value with some types that a getter of one class would hide.
fn is_mixed(sort: &Sort) -> bool {
    let Sort::Any(own) = sort else { return false };
    let mut own = own.iter();
    sort.classes().len() > 1
        || own.any(|one| one.classes().is_empty() && !matches!(one, Sort::List(_) | Sort::Map(_)))
}

/// A value of the type can be something that its typed function does not give.
fn is_open(sort: &Sort) -> bool {
    match sort {
        Sort::Link(link) => link.device || link.free || !link.words.is_empty(),
        _ => matches!(sort, Sort::Any(_)),
    }
}

fn getters(out: &mut String, document: &Document, module: &str, class: &Class, member: &Member) {
    let name = struct_name(module, class);
    let own = member.name(C);
    let id = quote(&member.id);
    let doc = if member.doc.is_empty() {
        format!("The property `{}`.", member.id)
    } else {
        member.doc.clone()
    };
    let doc = line_doc(&doc);
    let value = "const bigip_document_value *const found = bigip_block_value(object.object.block, ";
    let whole = |out: &mut String, suffix: &str, doc: &str| {
        let _ = writeln!(
            out,
            "/** {doc} */\nstatic inline bigip_got {name}_get_{own}{suffix}({name} object, const bigip_document_value **value, bigip_error **error) {{\n    \
             {value}{id});\n    return bigip_document_as_value(object.object, {id}, found, value, error);\n}}"
        );
    };
    match &member.sort {
        Sort::List(each) | Sort::Map(each) => {
            whole(out, "", &doc);
            let is_map = matches!(member.sort, Sort::Map(_));
            let Read { call, kind, to } = read(document, module, each);
            let (parameter, argument) = if is_map {
                ("const char **name, ", "name")
            } else {
                ("", "NULL")
            };
            let _ = writeln!(
                out,
                "/** The next item of `{}`, from a cursor that starts at 0, or BIGIP_GOT_EMPTY after the last. */\n\
                 static inline bigip_got {name}_next_{own}({name} object, size_t *cursor, {parameter}{kind}value, bigip_error **error) {{\n    \
                 const bigip_document_value *list = NULL;\n    \
                 const bigip_got got = {name}_get_{own}(object, &list, error);\n    \
                 if (got != BIGIP_GOT_VALUE) return got;\n    \
                 const bigip_document_value *const found = bigip_document_model_item(list, cursor, {argument});\n    \
                 return bigip_document_as_{call}(object.object, {id}, found, {to}, error);\n}}",
                member.id
            );
        }
        sort => {
            let Read { call, kind, to } = read(document, module, sort);
            let words = member.words.as_ref();
            let suffix = if words.is_some() { "_text" } else { "" };
            let _ = writeln!(
                out,
                "/** {doc} */\nstatic inline bigip_got {name}_get_{own}{suffix}({name} object, {kind}value, bigip_error **error) {{\n    \
                 {value}{id});\n    return bigip_document_as_{call}(object.object, {id}, found, {to}, error);\n}}"
            );
            if let Some(words) = words {
                let words = format!("bigip_{module}_{}", snake(words));
                let _ = writeln!(
                    out,
                    "/** {doc} */\nstatic inline bigip_got {name}_get_{own}({name} object, {words} *value, bigip_error **error) {{\n    \
                     const char *text = NULL;\n    \
                     const bigip_got got = {name}_get_{own}_text(object, &text, error);\n    \
                     if (got == BIGIP_GOT_VALUE) *value = {words}_from(text);\n    return got;\n}}"
                );
            }
            if call != "value" && is_open(sort) {
                let doc = format!(
                    "The value of `{}`, also for one that is no block of this document.",
                    member.id
                );
                whole(out, "_value", &doc);
            }
        }
    }
}

fn class_functions(out: &mut String, document: &Document, module: &str, class: &Class) {
    let name = struct_name(module, class);
    let id = quote(&class.id);
    let short = &class.id;
    let _ = writeln!(
        out,
        "// {short}\n\n/** The class `{short}`. */\n#define {}_CLASS {id}\n\
         /** True, and the struct, if a block has the class `{short}`. */\n\
         static inline bool {name}_of(bigip_document_object any, {name} *object) {{\n    \
         return bigip_document_model_of(any, {id}, &object->object);\n}}\n\
         /** The next `{short}` of a document, from a cursor that starts at 0, or BIGIP_GOT_EMPTY after the last. */\n\
         static inline bigip_got {name}_next(const bigip_document *document, size_t *cursor, {name} *object) {{\n    \
         return bigip_document_model_next(document, {id}, cursor, &object->object);\n}}\n\
         /** The next `{short}` among the objects that the user names in a block. */\n\
         static inline bigip_got {name}_next_in(bigip_document_object parent, size_t *cursor, {name} *object) {{\n    \
         return bigip_document_model_next_in(parent, {id}, cursor, &object->object);\n}}\n\
         /** The `{short}` with a name among the objects that the user names in a block. */\n\
         static inline bigip_got {name}_find_in(bigip_document_object parent, const char *name, {name} *object) {{\n    \
         return bigip_document_model_find_in(parent, {id}, name, &object->object);\n}}",
        name.to_uppercase()
    );
    if let Some(above) = document.above(class) {
        let base = struct_name(module, above);
        let _ = writeln!(
            out,
            "/** The same block as a `{}`, for the properties that each variant has. */\n\
             static inline {base} {name}_base({name} object) {{\n    \
             const {base} base = {{object.object}};\n    return base;\n}}",
            above.id
        );
    }
    match document.native(class) {
        Native::Object(kind) | Native::Objects(kind @ Some(_)) => {
            let of = kind.map_or_else(String::new, |kind| format!(" of the kind `{kind}`"));
            let of = if matches!(document.native(class), Native::Objects(_)) {
                format!("{of}. bigip_document_next_native() gives each one")
            } else {
                of
            };
            let _ = writeln!(
                out,
                "/** The native object that the block sets, with its links{of}. */\n\
                 static inline bigip_got {name}_native({name} object, bigip_object *native, bigip_error **error) {{\n    \
                 size_t cursor = 0;\n    return bigip_document_next_native(object.object, &cursor, native, error);\n}}"
            );
        }
        _ => {}
    }
    for member in document.members(class) {
        getters(out, document, module, class, &member);
    }
    out.push('\n');
}

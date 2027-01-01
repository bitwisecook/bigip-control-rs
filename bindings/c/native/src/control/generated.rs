// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The interface of the generated classes.

use std::ffi::{CString, c_char};
use std::ptr;

use bigip_control::{Class, Problem};
use serde_json::Value as Json;

use crate::ffi::Out;

use super::error::{ErrorOut, Outcome, done, invalid, text};
use super::value::text_in;
/// The interface of each language, built on first use.
fn interface_of(
    language: bigip_control_generator::Language,
) -> Outcome<&'static bigip_control_generator::Interface> {
    use bigip_control_generator::{Interface, Language};
    static BUILT: [std::sync::OnceLock<std::result::Result<Interface, String>>;
        Language::ALL.len()] = [const { std::sync::OnceLock::new() }; Language::ALL.len()];
    let index = Language::ALL
        .iter()
        .position(|l| *l == language)
        .unwrap_or_default();
    BUILT[index]
        .get_or_init(|| Interface::built_for(language).map_err(|c| c.to_string()))
        .as_ref()
        .map_err(|conflict| {
            Problem::new(
                Class::Internal,
                "bigip.interface.conflict",
                conflict.clone(),
            )
            .into()
        })
}

/// The JSON of one module of the interface, with the names of a language.
fn interface_json(
    language: bigip_control_generator::Language,
    interface: &bigip_control_generator::Interface,
    module: &bigip_control_generator::Module,
) -> Json {
    use bigip_control_generator::{constant_name, module_name};
    let kinds: Vec<Json> = module
        .kinds
        .iter()
        .map(|kind| {
            let fields: Vec<Json> = kind
                .fields
                .iter()
                .filter_map(|field| {
                    let part = if field.form.is_nested() {
                        let part = field.to.first().and_then(|id| interface.kind(id))?;
                        serde_json::json!({
                            "kind": &*part.id,
                            "module": &*part.module,
                            "module_name": module_name(language, &part.module),
                            "class": part.class(language),
                            "access": part.access.as_str(),
                        })
                    } else {
                        Json::Null
                    };
                    let switch = field.words.switch();
                    let mut descriptor = serde_json::json!({
                        "name": field.name(language),
                        "id": &*field.id,
                        "form": field.form.as_str(),
                        "shape": field.shape().as_str(),
                        "editable": field.editable(),
                        "clear": field.clear_name(language),
                        "doc": field.doc(),
                        "part": part,
                        "to": field.to.iter().map(|kind| &**kind).collect::<Vec<_>>(),
                        "through": field.through.as_deref(),
                        "words": field.words.known,
                        "word_names": field
                            .words
                            .known
                            .iter()
                            .map(|word| constant_name(word))
                            .collect::<Vec<_>>(),
                        "closed": field.words.closed,
                        "items": field.items.as_str(),
                        "on": switch.map(|(on, _)| on),
                        "off": switch.map(|(_, off)| off),
                        "unit": field.unit.as_deref(),
                        "device": field.device,
                        "secret": field.secret,
                    });
                    if let Some(filter) = field.filter.as_deref() {
                        descriptor["filter"] = filter.into();
                    }
                    Some(descriptor)
                })
                .collect();
            serde_json::json!({
                "class": kind.class(language),
                "links_class": module.links_class(language, kind),
                "kind": &*kind.id,
                "access": kind.access.as_str(),
                "doc": kind.doc(),
                "fields": fields,
            })
        })
        .collect();
    serde_json::json!({
        "module": &*module.name,
        "name": module.name(language),
        "digest": interface.digest,
        "kinds": kinds,
    })
}

/// The JSON of the classes of the documents of one engine, each after the class
/// that it extends.
fn document_json(
    language: bigip_control_generator::Language,
    document: &bigip_control_generator::documents::Document,
) -> Json {
    use bigip_control_generator::{
        constant_name,
        documents::{Class, Member, Native, Sort, plain},
    };
    let member = |member: &Member| {
        let words = member.sort.words().unwrap_or_default();
        serde_json::json!({
            "name": member.name(language),
            "id": &*member.id,
            "doc": &*member.doc,
            "words_class": member.words.as_deref(),
            "words": words,
            "word_names": words.iter().map(|word| constant_name(&plain(word))).collect::<Vec<_>>(),
        })
    };
    let class = |class: &Class| {
        serde_json::json!({
            "id": &*class.id,
            "class": &*class.name,
            "above": document.above(class).map(|above| &*above.id),
            "doc": class.doc(),
            "others": document.others(class).map(|sort| match sort {
                Sort::Object(_) => "objects",
                _ => "entries",
            }),
            "native": match document.native(class) {
                Native::None => &[][..],
                Native::Object(_) => &["object"],
                Native::Objects(Some(_)) => &["object", "native_objects"],
                Native::Objects(None) => &["native_objects"],
                Native::View => &["view"],
            },
            "members": document.members(class).iter().map(member).collect::<Vec<_>>(),
        })
    };
    serde_json::json!({
        "engine": document.schema.document,
        "version": document.schema.version,
        "classes": document.classes.iter().map(class).collect::<Vec<_>>(),
    })
}

/// The classes of the documents of one engine, as JSON with the names of a
/// language. No I/O.
///
/// # Safety
/// The language and the engine are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_document_module(
    language: *const c_char,
    engine: *const c_char,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut found = None;
    let result = done(error, || {
        // SAFETY: the caller promises readable strings.
        let (language, engine) =
            unsafe { (text_in(language, "language")?, text_in(engine, "engine")?) };
        let language = bigip_control_generator::Language::of(language)
            .ok_or_else(|| invalid(format!("no language {language}")))?;
        let document = bigip_control_generator::documents::Document::of(engine)
            .ok_or_else(|| invalid(format!("no types for the documents of {engine}")))?;
        found = Some(text(&document_json(language, &document).to_string()));
        Ok(())
    });
    if let Some(out) = out {
        out.write(found.map_or(ptr::null_mut(), CString::into_raw));
    }
    result
}

/// The interface of the generated classes of one module of the catalogue, as
/// JSON with the names of a language. No I/O.
///
/// # Safety
/// The language and the module are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_interface_module(
    language: *const c_char,
    module: *const c_char,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut found = None;
    let result = done(error, || {
        // SAFETY: the caller promises readable strings.
        let (language, module) =
            unsafe { (text_in(language, "language")?, text_in(module, "module")?) };
        let language = bigip_control_generator::Language::of(language)
            .ok_or_else(|| invalid(format!("no language {language}")))?;
        let interface = interface_of(language)?;
        let module = interface
            .module(module)
            .ok_or_else(|| invalid(format!("the catalogue has no module {module}")))?;
        found = Some(text(
            &interface_json(language, interface, module).to_string(),
        ));
        Ok(())
    });
    if let Some(out) = out {
        out.write(found.map_or(ptr::null_mut(), CString::into_raw));
    }
    result
}

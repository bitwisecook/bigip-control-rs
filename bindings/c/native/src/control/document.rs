// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The documents of `bigip/document.h`. A handle has each value of a document
//! in the form of its type, and lends it until it is freed.

use std::collections::HashMap;
use std::ffi::{CString, c_char};
use std::ptr;
use std::sync::Arc;

use bigip_control::application::document::{
    Finding, Level, Schema,
    read::{Entries, Form, Object, Problem as Reason, Value},
};
use bigip_control::model::native_objects;
use bigip_control::{Class, Problem};
use serde_json::Value as Json;

use crate::ffi::Out;

use super::error::{ErrorHandle, ErrorOut, borrowed, done, invalid, json_out, status, text};
use super::lent::CNetwork;
use super::value::{optional, text_in};
use super::view::ViewHandle;

const NOTHING: u32 = 0;
const FLAG: u32 = 1;
const INTEGER: u32 = 2;
const NUMBER: u32 = 3;
const TEXT: u32 = 4;
const ADDRESS: u32 = 5;
const TIME: u32 = 6;
const LIST: u32 = 7;
const MAP: u32 = 8;
const BLOCK: u32 = 9;
const DEVICE: u32 = 10;
const JSON: u32 = 11;
const ERROR: u32 = 12;

/// A value, as C reads it.
#[repr(C)]
pub struct CDocumentValue {
    kind: u32,
    flag: bool,
    secret: bool,
    integer: i64,
    number: f64,
    nanoseconds: u32,
    text: *const c_char,
    link: *const c_char,
    address: *const c_char,
    network: *const CNetwork,
    items: *const Self,
    names: *const *const c_char,
    count: usize,
    error: *const ErrorHandle,
}

impl Default for CDocumentValue {
    fn default() -> Self {
        Self {
            kind: NOTHING,
            flag: false,
            secret: false,
            integer: 0,
            number: 0.0,
            nanoseconds: 0,
            text: ptr::null(),
            link: ptr::null(),
            address: ptr::null(),
            network: ptr::null(),
            items: ptr::null(),
            names: ptr::null(),
            count: 0,
            error: ptr::null(),
        }
    }
}

/// The memory that the values of a document lend. Each part is on the heap, so
/// its address stays the same until the document is freed.
#[derive(Default)]
struct Memory {
    texts: Vec<CString>,
    names: Vec<Box<[*const c_char]>>,
    items: Vec<Box<[CDocumentValue]>>,
    networks: Vec<Arc<CNetwork>>,
    errors: Vec<Arc<ErrorHandle>>,
}

impl Memory {
    fn text(&mut self, value: &str) -> *const c_char {
        let value = text(value);
        let at = value.as_ptr();
        self.texts.push(value);
        at
    }

    fn names<'a>(&mut self, names: impl IntoIterator<Item = &'a String>) -> *const *const c_char {
        let names: Box<[_]> = names.into_iter().map(|name| self.text(name)).collect();
        let at = names.as_ptr();
        self.names.push(names);
        at
    }

    fn items(&mut self, items: Vec<CDocumentValue>) -> *const CDocumentValue {
        let items = items.into_boxed_slice();
        let at = items.as_ptr();
        self.items.push(items);
        at
    }

    fn map(&mut self, entries: &Entries) -> CDocumentValue {
        let values = entries.0.iter().map(|(_, value)| self.value(value));
        let values = values.collect();
        CDocumentValue {
            kind: MAP,
            items: self.items(values),
            names: self.names(entries.0.iter().map(|(name, _)| name)),
            count: entries.0.len(),
            ..CDocumentValue::default()
        }
    }

    fn texted(&mut self, kind: u32, value: &str) -> CDocumentValue {
        CDocumentValue {
            kind,
            text: self.text(value),
            ..CDocumentValue::default()
        }
    }

    fn value(&mut self, value: &Value) -> CDocumentValue {
        match value {
            Value::Flag(flag) => CDocumentValue {
                kind: FLAG,
                flag: *flag,
                ..CDocumentValue::default()
            },
            Value::Number(number) => {
                let integer = number.as_i64();
                CDocumentValue {
                    integer: integer.unwrap_or_default(),
                    number: number.as_f64().unwrap_or_default(),
                    ..self.texted(integer.map_or(NUMBER, |_| INTEGER), &number.to_string())
                }
            }
            Value::Text(value) => self.texted(TEXT, value),
            Value::List(items) => {
                let items: Vec<_> = items.iter().map(|item| self.value(item)).collect();
                CDocumentValue {
                    kind: LIST,
                    count: items.len(),
                    items: self.items(items),
                    ..CDocumentValue::default()
                }
            }
            Value::Formed(form) => self.formed(form),
            // The enumeration is open, and this library is of the same release.
            _ => CDocumentValue::default(),
        }
    }

    fn formed(&mut self, form: &Form) -> CDocumentValue {
        match form {
            Form::Address { text } => {
                let network = CNetwork::parse(text).map(Arc::new);
                let found = CDocumentValue {
                    network: network.as_ref().map_or(ptr::null(), Arc::as_ptr),
                    ..self.texted(ADDRESS, text)
                };
                self.networks.extend(network);
                found
            }
            Form::Time {
                text,
                seconds,
                nanoseconds,
            } => CDocumentValue {
                integer: *seconds,
                nanoseconds: *nanoseconds,
                ..self.texted(TIME, text)
            },
            Form::Secret { value } => CDocumentValue {
                secret: true,
                ..self.value(value)
            },
            Form::Map { entries } => self.map(entries),
            Form::Object { path } => self.texted(BLOCK, path),
            Form::Link { name, to } => {
                let to = self.value(to);
                CDocumentValue {
                    link: self.text(name),
                    ..to
                }
            }
            Form::Device {
                path,
                kinds,
                address,
            } => CDocumentValue {
                names: self.names(kinds),
                count: kinds.len(),
                address: address.as_ref().map_or(ptr::null(), |one| self.text(one)),
                ..self.texted(DEVICE, path)
            },
            Form::Json { value } => self.texted(JSON, &value.to_string()),
            Form::Error { error, text } => {
                let class = match error {
                    Reason::NoObject => Class::NotFound,
                    _ => Class::Invalid,
                };
                let error = Problem::new(class, error.code(), text.clone()).into();
                let error = Arc::new(ErrorHandle::from(&error));
                let found = CDocumentValue {
                    kind: ERROR,
                    error: Arc::as_ptr(&error),
                    ..CDocumentValue::default()
                };
                self.errors.push(error);
                found
            }
            _ => CDocumentValue::default(),
        }
    }
}

/// A link that leads to a block.
#[repr(C)]
pub struct CUser {
    block: *const c_char,
    path: *const c_char,
}

/// The facts of a block, as C reads them.
#[repr(C)]
pub struct CBlock {
    path: *const c_char,
    shown: *const c_char,
    native: *const c_char,
    name: *const c_char,
    class: *const c_char,
    parent: *const c_char,
    others: CDocumentValue,
    given: *const *const c_char,
    given_count: usize,
    unknown: *const *const c_char,
    unknown_count: usize,
    users: *const CUser,
    user_count: usize,
}

/// A block with its values by their names. C sees only the first part.
#[repr(C)]
pub struct BlockHandle {
    facts: CBlock,
    values: HashMap<String, CDocumentValue>,
    _users: Box<[CUser]>,
}

impl BlockHandle {
    fn new(object: &Object, memory: &mut Memory) -> Self {
        let name = object.path.rsplit('/').next().unwrap_or_default();
        let name = name.replace("~1", "/").replace("~0", "~");
        let path = memory.text(&object.path);
        let users = object.used_by.iter().map(|user| CUser {
            block: memory.text(&user.object),
            path: memory.text(&user.path),
        });
        let users: Box<[_]> = users.collect();
        let mut or_null =
            |text: &Option<String>| text.as_ref().map_or(ptr::null(), |text| memory.text(text));
        let (shown, native, class, parent) = (
            or_null(&object.shown),
            or_null(&object.native),
            or_null(&object.class),
            or_null(&object.parent),
        );
        let values = object.values.0.iter();
        Self {
            values: values
                .map(|(name, value)| (name.clone(), memory.value(value)))
                .collect(),
            facts: CBlock {
                shown: if shown.is_null() { path } else { shown },
                native: if native.is_null() { path } else { native },
                path,
                name: memory.text(&name),
                class,
                parent,
                others: memory.map(&object.others),
                given: memory.names(&object.given),
                given_count: object.given.len(),
                unknown: memory.names(&object.unknown),
                unknown_count: object.unknown.len(),
                users: users.as_ptr(),
                user_count: users.len(),
            },
            _users: users,
        }
    }
}

/// What does not follow the types.
#[repr(C)]
pub struct CFinding {
    path: *const c_char,
    rule: *const c_char,
    text: *const c_char,
    property: *const c_char,
    expected: *const *const c_char,
    expected_count: usize,
    is_error: bool,
}

impl CFinding {
    fn new(finding: &Finding, memory: &mut Memory) -> Self {
        let json = serde_json::to_value(finding).unwrap_or_default();
        let expected: Vec<String> = json["expected"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|one| one.as_str().map(Into::into))
            .collect();
        let mut own = |name: &str| {
            json[name]
                .as_str()
                .map_or(ptr::null(), |text| memory.text(text))
        };
        let (path, rule, property) = (own("path"), own("rule"), own("property"));
        Self {
            path,
            rule,
            property,
            text: memory.text(&finding.to_string()),
            expected: memory.names(&expected),
            expected_count: expected.len(),
            is_error: finding.level() == Level::Error,
        }
    }
}

/// A document that the library read. It never changes, and access does no I/O.
pub struct DocumentHandle {
    engine: CString,
    version: CString,
    root: CDocumentValue,
    blocks: Vec<BlockHandle>,
    positions: HashMap<String, usize>,
    findings: Vec<CFinding>,
    view: Result<Option<ViewHandle>, Problem>,
    document: Json,
    _memory: Memory,
}

/// Reads a document of an engine, without I/O.
///
/// # Safety
/// The engine and the document are readable C strings, and so is the class if it
/// is not NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_document_parse(
    engine: *const c_char,
    class: *const c_char,
    document: *const c_char,
    out: Out<'_, Option<Box<DocumentHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable strings.
        let (engine, class, document) = unsafe {
            (
                text_in(engine, "engine")?,
                optional(class, "class")?,
                text_in(document, "document")?,
            )
        };
        // The error of the parser can have a value of the document.
        let document: Json =
            serde_json::from_str(document).map_err(|_| invalid("the document is not JSON"))?;
        let schema =
            Schema::of(engine).ok_or_else(|| invalid("the engine is not one that has types"))?;
        let root = match class {
            Some(class) => schema
                .root_of(class)
                .ok_or_else(|| invalid("the engine has no such class"))?,
            None => schema.root.clone(),
        };
        let mut memory = Memory::default();
        let findings = schema.check_as(&root, &document);
        let findings = findings.iter().map(|one| CFinding::new(one, &mut memory));
        let findings = findings.collect();
        let read = schema.objects_as(&root, &document);
        let blocks = read.objects.iter();
        // An object that is not in a whole document has no name.
        let view = match class {
            Some(_) => Ok(None),
            None => native_objects(engine, "", &document, None),
        };
        let view = view.map(|found| found.map(ViewHandle::native));
        Ok(DocumentHandle {
            engine: text(engine),
            version: text(&schema.version),
            root: memory.value(&read.root),
            blocks: blocks
                .map(|object| BlockHandle::new(object, &mut memory))
                .collect(),
            positions: read
                .objects
                .into_iter()
                .enumerate()
                .map(|(at, object)| (object.path, at))
                .collect(),
            findings,
            view,
            document,
            _memory: memory,
        })
    })
}

/// Frees a document and everything that it lent. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_free(_: Option<Box<DocumentHandle>>) {}

/// The engine, such as `as3`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_engine(document: Option<&DocumentHandle>) -> *const c_char {
    borrowed(document.map(|document| &document.engine))
}

/// The version of the engine that the types are from.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_version(document: Option<&DocumentHandle>) -> *const c_char {
    borrowed(document.map(|document| &document.version))
}

/// The whole document: a block, or a list of them.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_root(
    document: Option<&DocumentHandle>,
) -> Option<&CDocumentValue> {
    document.map(|document| &document.root)
}

/// The number of blocks.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_block_count(document: Option<&DocumentHandle>) -> usize {
    document.map_or(0, |document| document.blocks.len())
}

/// A block by its index, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_block_at(
    document: Option<&DocumentHandle>,
    index: usize,
) -> Option<&BlockHandle> {
    document?.blocks.get(index)
}

/// The block at a JSON pointer, or NULL.
///
/// # Safety
/// The path is NULL or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_document_block(
    document: Option<&DocumentHandle>,
    path: *const c_char,
) -> Option<&BlockHandle> {
    // SAFETY: the caller promises a readable string.
    let path = unsafe { text_in(path, "path") }.ok()?;
    let document = document?;
    document.blocks.get(*document.positions.get(path)?)
}

/// The value of a property, or NULL if it is not set and has no default.
///
/// # Safety
/// The name is NULL or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_block_value(
    block: Option<&BlockHandle>,
    name: *const c_char,
) -> Option<&CDocumentValue> {
    // SAFETY: the caller promises a readable string.
    let name = unsafe { text_in(name, "name") }.ok()?;
    block?.values.get(name)
}

/// The number of findings.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_finding_count(document: Option<&DocumentHandle>) -> usize {
    document.map_or(0, |document| document.findings.len())
}

/// A finding by its index, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_finding_at(
    document: Option<&DocumentHandle>,
    index: usize,
) -> Option<&CFinding> {
    document?.findings.get(index)
}

/// The native objects of a document, or NULL for a document that has none and
/// for a failure.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_document_native_view<'d>(
    document: Option<&'d DocumentHandle>,
    error: ErrorOut<'_>,
) -> Option<&'d ViewHandle> {
    let mut view = None;
    done(error, || {
        let document = document.ok_or_else(|| invalid("missing document"))?;
        view = document.view.as_ref().map_err(Clone::clone)?.as_ref();
        Ok(())
    });
    view
}

/// The JSON of a value of the document, with its secrets.
///
/// # Safety
/// The path is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_document_json(
    document: Option<&DocumentHandle>,
    path: *const c_char,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    json_out(out, error, || {
        // SAFETY: the caller promises a readable string.
        let path = unsafe { text_in(path, "path")? };
        let document = document.ok_or_else(|| invalid("missing document"))?;
        let found = document.document.pointer(path).cloned();
        found.ok_or_else(|| invalid("the document has no value at this path"))
    })
}

/// Always fails: the error of a value that has another type than its property.
///
/// # Safety
/// The path and the name are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_document_misfit(
    block: Option<&BlockHandle>,
    name: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        // SAFETY: the caller promises a readable string, and the block lends its own.
        let (shown, name) = unsafe {
            let block = block.ok_or_else(|| invalid("missing block"))?;
            (text_in(block.facts.shown, "path")?, text_in(name, "name")?)
        };
        let message = format!("{shown}/{name}: the type does not have this value");
        Err(Problem::new(Class::Invalid, Reason::Type.code(), message).into())
    })
}

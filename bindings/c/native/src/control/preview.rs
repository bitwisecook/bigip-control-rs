// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Previews.

use std::ffi::{CString, c_char};

use bigip_control::{Error as CoreError, ObjectRef};
use serde_json::Value as Json;

use super::error::{ErrorHandle, borrowed, text};
use super::key::KeyHandle;
use super::value::{CValue, OwnedValue};
/// One change of a preview, as C reads it.
#[repr(C)]
pub struct CChange {
    key: *const KeyHandle,
    path: *const *const c_char,
    path_count: usize,
    classification: *const c_char,
    before: CValue,
    operation: *const c_char,
    value: CValue,
}

struct ChangeHandle {
    view: CChange,
    _key: Box<KeyHandle>,
    _texts: Vec<CString>,
    _path: Vec<*const c_char>,
    _values: [OwnedValue; 2],
}

pub(super) fn copy(value: &CValue) -> CValue {
    CValue {
        kind: value.kind,
        flag: value.flag,
        integer: value.integer,
        text: value.text,
        items: value.items,
        count: value.count,
    }
}

impl ChangeHandle {
    pub(super) fn new(key: &ObjectRef, change: &Json) -> Self {
        let key = Box::new(KeyHandle::new(key.clone()));
        let field = |name: &str| text(change[name].as_str().unwrap_or_default());
        let classification = field("classification");
        let operation = text(change["edit"]["op"].as_str().unwrap_or_default());
        let path_texts: Vec<CString> = change["path"].as_array().map_or_else(Vec::new, |p| {
            p.iter()
                .map(|s| text(s.as_str().unwrap_or_default()))
                .collect()
        });
        let path: Vec<*const c_char> = path_texts.iter().map(|t| t.as_ptr()).collect();
        let before = OwnedValue::of_json(&change["before"]);
        let value = OwnedValue::of_json(&change["edit"]["value"]);
        let view = CChange {
            key: &raw const *key,
            path: path.as_ptr(),
            path_count: path.len(),
            classification: classification.as_ptr(),
            before: copy(&before.view),
            operation: operation.as_ptr(),
            value: copy(&value.view),
        };
        let mut texts = vec![classification, operation];
        texts.extend(path_texts);
        Self {
            view,
            _key: key,
            _texts: texts,
            _path: path,
            _values: [before, value],
        }
    }
}

/// A preview: the changes, the units and the blockers.
pub struct PreviewHandle {
    digest: CString,
    ready: bool,
    json: CString,
    changes: Vec<ChangeHandle>,
    blockers: Vec<ErrorHandle>,
    irreversible: Vec<ErrorHandle>,
    in_place: Vec<ErrorHandle>,
    warnings: Vec<ErrorHandle>,
    groups: Vec<(CString, Vec<KeyHandle>)>,
}

impl PreviewHandle {
    pub(super) fn new(preview: &bigip_control::Preview) -> Self {
        let json = preview.to_json();
        Self {
            digest: text(&preview.digest()),
            ready: preview.is_ready(),
            changes: preview
                .differences
                .iter()
                .zip(json["differences"].as_array().into_iter().flatten())
                .map(|(difference, change)| ChangeHandle::new(&difference.key, change))
                .collect(),
            blockers: preview
                .blockers
                .iter()
                .map(|p| ErrorHandle::from(&CoreError::from(p.clone())))
                .collect(),
            irreversible: preview
                .irreversible
                .iter()
                .map(|p| ErrorHandle::from(&CoreError::from(p.clone())))
                .collect(),
            in_place: preview
                .in_place
                .iter()
                .map(|p| ErrorHandle::from(&CoreError::from(p.clone())))
                .collect(),
            warnings: preview
                .warnings
                .iter()
                .map(|p| ErrorHandle::from(&CoreError::from(p.clone())))
                .collect(),
            groups: preview
                .groups
                .iter()
                .map(|g| {
                    let keys = g.keys.iter().cloned().map(KeyHandle::new).collect();
                    (text(&g.driver), keys)
                })
                .collect(),
            json: text(&json.to_string()),
        }
    }
}

/// The number of ordered groups: zero when one driver carries the whole
/// change as one switch.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_group_count(preview: Option<&PreviewHandle>) -> usize {
    preview.map_or(0, |p| p.groups.len())
}

/// The driver of a group, such as `tmsh`, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_group_driver(
    preview: Option<&PreviewHandle>,
    index: usize,
) -> *const c_char {
    borrowed(preview.and_then(|p| p.groups.get(index)).map(|g| &g.0))
}

/// The number of keys of a group.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_group_key_count(
    preview: Option<&PreviewHandle>,
    index: usize,
) -> usize {
    preview
        .and_then(|p| p.groups.get(index))
        .map_or(0, |g| g.1.len())
}

/// A key of a group, lent until the preview is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_group_key_at(
    preview: Option<&PreviewHandle>,
    index: usize,
    key: usize,
) -> Option<&KeyHandle> {
    preview
        .and_then(|p| p.groups.get(index))
        .and_then(|g| g.1.get(key))
}

/// Frees a preview. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_free(_: Option<Box<PreviewHandle>>) {}

/// The digest that a stored preview and an approval name.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_digest(preview: Option<&PreviewHandle>) -> *const c_char {
    borrowed(preview.map(|p| &p.digest))
}

/// True when nothing blocks the change.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_ready(preview: Option<&PreviewHandle>) -> bool {
    preview.is_some_and(|p| p.ready)
}

/// The whole preview as JSON: changes, units, requirements and blockers.
/// `requirements` is there only when a load must still read objects.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_json(preview: Option<&PreviewHandle>) -> *const c_char {
    borrowed(preview.map(|p| &p.json))
}

/// The number of changes.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_change_count(preview: Option<&PreviewHandle>) -> usize {
    preview.map_or(0, |p| p.changes.len())
}

/// A change by index, lent until the preview is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_change_at(
    preview: Option<&PreviewHandle>,
    index: usize,
) -> Option<&CChange> {
    preview.and_then(|p| p.changes.get(index)).map(|c| &c.view)
}

/// The number of blockers.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_blocker_count(preview: Option<&PreviewHandle>) -> usize {
    preview.map_or(0, |p| p.blockers.len())
}

/// A blocker by index, lent until the preview is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_blocker_at(
    preview: Option<&PreviewHandle>,
    index: usize,
) -> Option<&ErrorHandle> {
    preview.and_then(|p| p.blockers.get(index))
}

/// The number of steps that have no inverse.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_irreversible_count(preview: Option<&PreviewHandle>) -> usize {
    preview.map_or(0, |p| p.irreversible.len())
}

/// A step that has no inverse, by index, with its reason as the message;
/// lent until the preview is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_irreversible_at(
    preview: Option<&PreviewHandle>,
    index: usize,
) -> Option<&ErrorHandle> {
    preview.and_then(|p| p.irreversible.get(index))
}

/// The number of owners that traffic uses and that change in place.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_in_place_count(preview: Option<&PreviewHandle>) -> usize {
    preview.map_or(0, |p| p.in_place.len())
}

/// An owner that changes in place, by index, with the owner as the target
/// and the effect as the message; lent until the preview is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_in_place_at(
    preview: Option<&PreviewHandle>,
    index: usize,
) -> Option<&ErrorHandle> {
    preview.and_then(|p| p.in_place.get(index))
}

/// The number of warnings. A warning blocks nothing.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_warning_count(preview: Option<&PreviewHandle>) -> usize {
    preview.map_or(0, |p| p.warnings.len())
}

/// What the plan cannot check, by index, with the object as the target and
/// the advice as the message; lent until the preview is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_preview_warning_at(
    preview: Option<&PreviewHandle>,
    index: usize,
) -> Option<&ErrorHandle> {
    preview.and_then(|p| p.warnings.get(index))
}

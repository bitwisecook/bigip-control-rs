// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The links between the objects of a view, the reason for a field without a
//! value, and the comparison of a certificate with a key.

use std::ffi::{CString, c_char};

use bigip_control::{Class, Kind, ObjectRef, Observation, Problem, field, model::dynamic, tls};

use crate::ffi::Out;

use super::error::{ErrorHandle, ErrorOut, Outcome, borrowed, done, invalid, status, text};
use super::key::{KeyHandle, key_of};
use super::value::text_in;
use super::view::ViewHandle;

struct LinkEntry {
    name: Option<CString>,
    key: Option<KeyHandle>,
    field: CString,
    error: Option<ErrorHandle>,
    reason: Option<CString>,
}

/// The links of a field, or the users of an object.
pub struct LinksHandle {
    entries: Vec<LinkEntry>,
    complete: bool,
}

impl LinksHandle {
    fn entry(&self, index: usize) -> Option<&LinkEntry> {
        self.entries.get(index)
    }
}

fn view_of(view: Option<&ViewHandle>) -> Outcome<&bigip_control::View> {
    view.map(|v| &v.view).ok_or_else(|| invalid("missing view"))
}

fn not_loaded(key: &ObjectRef) -> bigip_control::Error {
    let text = format!("{key}: the load did not read it; load it with device.load");
    Problem::new(Class::Invalid, field::NOT_LOADED, text)
        .target(key.to_string())
        .into()
}

pub(super) fn observed<'v>(
    view: Option<&'v ViewHandle>,
    key: Option<&KeyHandle>,
) -> Outcome<&'v Observation> {
    let (view, key) = (view_of(view)?, key_of(key)?);
    let object = view.get(key).ok_or_else(|| not_loaded(key))?;
    object.observation().ok_or_else(|| not_loaded(key))
}

/// # Safety
/// The value is NULL or a readable C string.
unsafe fn optional<'a>(value: *const c_char, what: &str) -> Outcome<Option<&'a str>> {
    if value.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller promises it.
    unsafe { text_in(value, what) }.map(Some)
}

/// The links of a field of an object or a part, in the order of the device.
/// No I/O.
///
/// # Safety
/// The field is a readable C string, and `through` and `kind` are NULL or
/// readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_links(
    view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    field: *const c_char,
    through: *const c_char,
    kind: *const c_char,
    out: Out<'_, Option<Box<LinksHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let (view, key) = (view_of(view)?, key_of(key)?);
        // SAFETY: the caller promises readable strings.
        let (field, through, kind) = unsafe {
            (
                text_in(field, "field")?,
                optional(through, "through")?,
                optional(kind, "kind")?,
            )
        };
        let object = view.get(key).ok_or_else(|| not_loaded(key))?;
        let followed = dynamic::follow(object, field, through, kind)?;
        let entries = followed.into_iter().map(|link| LinkEntry {
            name: link.name.as_deref().map(text),
            field: text(field),
            key: link
                .target
                .as_ref()
                .ok()
                .map(|object| KeyHandle::new(object.reference().clone())),
            error: link.target.err().as_ref().map(ErrorHandle::from),
            reason: link.reason.map(|reason| text(dynamic::reason_name(reason))),
        });
        Ok(LinksHandle {
            entries: entries.collect(),
            complete: true,
        })
    })
}

/// Each object of the view that links to an object. No I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_users(
    view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    out: Out<'_, Option<Box<LinksHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let (view, key) = (view_of(view)?, key_of(key)?);
        let object = view.get(key).ok_or_else(|| not_loaded(key))?;
        let entries = dynamic::users(object).into_iter().map(|user| LinkEntry {
            name: user.object.name().map(text),
            key: Some(KeyHandle::new(user.object.object_ref().clone())),
            field: text(user.field),
            error: None,
            reason: None,
        });
        Ok(LinksHandle {
            entries: entries.collect(),
            complete: object.users_known(),
        })
    })
}

/// The number of links.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_links_count(links: Option<&LinksHandle>) -> usize {
    links.map_or(0, |links| links.entries.len())
}

/// The full path that a link gives, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_links_name_at(links: Option<&LinksHandle>, index: usize) -> *const c_char {
    borrowed(links.and_then(|l| l.entry(index)?.name.as_ref()))
}

/// The key of the target or of the user, or NULL for a link that leads to no
/// object.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_links_key_at(
    links: Option<&LinksHandle>,
    index: usize,
) -> Option<&KeyHandle> {
    links?.entry(index)?.key.as_ref()
}

/// The field of a link.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_links_field_at(links: Option<&LinksHandle>, index: usize) -> *const c_char {
    borrowed(links.and_then(|l| l.entry(index)).map(|entry| &entry.field))
}

/// Why a link leads to no object, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_links_error_at(
    links: Option<&LinksHandle>,
    index: usize,
) -> Option<&ErrorHandle> {
    links?.entry(index)?.error.as_ref()
}

/// The short reason of a link that leads to no object, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_links_reason_at(
    links: Option<&LinksHandle>,
    index: usize,
) -> *const c_char {
    borrowed(links.and_then(|l| l.entry(index)?.reason.as_ref()))
}

/// Whether the view has every object that can be in the list.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_links_complete(links: Option<&LinksHandle>) -> bool {
    links.is_some_and(|links| links.complete)
}

/// Frees the links and everything that they lent. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_links_free(_: Option<Box<LinksHandle>>) {}

/// Gives the error of a field that has no value to read. A field that is not
/// set is no error.
///
/// # Safety
/// The field is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_check_field(
    view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    field: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        // SAFETY: the caller promises a readable string.
        let name = unsafe { text_in(field, "field")? };
        field::value(observed(view, key)?, name)?;
        Ok(())
    })
}

/// Gives the error of an object whose parts the view cannot list. A list that is
/// empty because the object has no part is no error.
///
/// # Safety
/// The field and the kind are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_check_parts(
    view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    field: *const c_char,
    kind: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        // SAFETY: the caller promises readable strings.
        let (field, kind) = unsafe { (text_in(field, "field")?, text_in(kind, "kind")?) };
        let key = key_of(key)?;
        let object = view_of(view)?.get(key).ok_or_else(|| not_loaded(key))?;
        dynamic::parts(object, field, kind)?;
        Ok(())
    })
}

/// Gives the error of a kind whose objects the view cannot list: the source
/// refused the kind, or the load did not read it.
///
/// # Safety
/// The kind is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_check_kind(
    view: Option<&ViewHandle>,
    kind: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        // SAFETY: the caller promises a readable string.
        let kind = unsafe { text_in(kind, "kind")? };
        dynamic::check_kind(view_of(view)?, kind)
    })
}

/// Whether the view can tell if an object exists. No I/O.
///
/// # Safety
/// The kind is a readable C string, and so is the name if it is not NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_check_object(
    view: Option<&ViewHandle>,
    kind: *const c_char,
    name: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        // SAFETY: the caller promises readable strings.
        let (kind, name) = unsafe { (text_in(kind, "kind")?, optional(name, "name")?) };
        let key = ObjectRef {
            parent: None,
            kind: Kind::new(kind),
            name: name.map(Into::into),
        };
        dynamic::find(view_of(view)?, &key)?;
        Ok(())
    })
}

/// Whether a certificate and a key have the same public key. No I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_is_pair(
    certificate_view: Option<&ViewHandle>,
    certificate: Option<&KeyHandle>,
    key_view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    pair: Out<'_, bool>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut found = false;
    let result = done(error, || {
        found = tls::is_pair(
            observed(certificate_view, certificate)?,
            observed(key_view, key)?,
        )?;
        Ok(())
    });
    if let Some(pair) = pair {
        pair.write(found);
    }
    result
}

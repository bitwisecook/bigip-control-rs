// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Values, and the texts and arrays that C gives.

use std::ffi::{CString, c_char};
use std::ptr;

use bigip_control::Value;
use serde_json::Value as Json;

use crate::ffi::{array, string};

use super::error::{Outcome, invalid, text};
use super::preview::copy;
/// The type of a value.
pub const VALUE_NONE: u32 = 0;
pub const VALUE_TEXT: u32 = 1;
pub const VALUE_INTEGER: u32 = 2;
pub const VALUE_FLAG: u32 = 3;
pub const VALUE_ADDRESS: u32 = 4;
pub const VALUE_ENDPOINT: u32 = 5;
pub const VALUE_LIST: u32 = 6;

/// A tagged value in C. As input, NONE is a null, and an address or an
/// endpoint is text.
#[repr(C)]
pub struct CValue {
    pub(super) kind: u32,
    pub(super) flag: bool,
    pub(super) integer: i64,
    pub(super) text: *const c_char,
    pub(super) items: *const CValue,
    pub(super) count: usize,
}

impl Default for CValue {
    fn default() -> Self {
        Self {
            kind: VALUE_NONE,
            flag: false,
            integer: 0,
            text: ptr::null(),
            items: ptr::null(),
            count: 0,
        }
    }
}

/// A value that a handle owns and lends to C. The heap parts never move, so
/// the pointers of the view stay valid while the value exists.
pub(super) struct OwnedValue {
    pub(super) view: CValue,
    _text: Option<CString>,
    _items: Vec<OwnedValue>,
    _views: Vec<CValue>,
}

impl OwnedValue {
    fn scalar(view: CValue) -> Self {
        Self {
            view,
            _text: None,
            _items: vec![],
            _views: vec![],
        }
    }

    pub(super) fn none() -> Self {
        Self::scalar(CValue::default())
    }

    pub(super) fn integer(n: i64) -> Self {
        Self::scalar(CValue {
            kind: VALUE_INTEGER,
            integer: n,
            ..CValue::default()
        })
    }

    pub(super) fn flag(f: bool) -> Self {
        Self::scalar(CValue {
            kind: VALUE_FLAG,
            flag: f,
            ..CValue::default()
        })
    }

    pub(super) fn texted(kind: u32, value: &str) -> Self {
        let value = text(value);
        Self {
            view: CValue {
                kind,
                text: value.as_ptr(),
                ..CValue::default()
            },
            _text: Some(value),
            _items: vec![],
            _views: vec![],
        }
    }

    fn listed(items: Vec<OwnedValue>, shown: &str) -> Self {
        let shown = text(shown);
        let views: Vec<CValue> = items.iter().map(|item| copy(&item.view)).collect();
        Self {
            view: CValue {
                kind: VALUE_LIST,
                text: shown.as_ptr(),
                items: views.as_ptr(),
                count: views.len(),
                ..CValue::default()
            },
            _text: Some(shown),
            _items: items,
            _views: views,
        }
    }

    pub(super) fn of(value: &Value) -> Self {
        match value {
            Value::Text(t) => Self::texted(VALUE_TEXT, t),
            Value::Integer(n) => Self::integer(*n),
            Value::Flag(f) => Self::flag(*f),
            Value::Address(a) => Self::texted(VALUE_ADDRESS, &a.to_string()),
            Value::Endpoint(e) => Self::texted(VALUE_ENDPOINT, &e.to_string()),
            Value::List(items) => {
                Self::listed(items.iter().map(Self::of).collect(), &value.to_string())
            }
        }
    }

    pub(super) fn of_json(value: &Json) -> Self {
        match value {
            Json::Null => Self::none(),
            Json::Bool(f) => Self::flag(*f),
            Json::Number(n) => n
                .as_i64()
                .map_or_else(|| Self::texted(VALUE_TEXT, &n.to_string()), Self::integer),
            Json::String(t) => Self::texted(VALUE_TEXT, t),
            Json::Array(items) => Self::listed(
                items.iter().map(Self::of_json).collect(),
                &value.to_string(),
            ),
            Json::Object(_) => Self::texted(VALUE_TEXT, &value.to_string()),
        }
    }
}

/// # Safety
/// The value and each text and item that it points at are readable.
pub(super) unsafe fn value_in(value: &CValue) -> Outcome<Option<Value>> {
    Ok(Some(match value.kind {
        VALUE_NONE => return Ok(None),
        VALUE_FLAG => Value::Flag(value.flag),
        VALUE_INTEGER => Value::Integer(value.integer),
        VALUE_TEXT | VALUE_ADDRESS | VALUE_ENDPOINT => {
            // SAFETY: the caller promises a readable text.
            Value::Text(
                unsafe { string(value.text) }
                    .map_err(|e| invalid(e.to_string()))?
                    .into(),
            )
        }
        VALUE_LIST => {
            // SAFETY: the caller promises readable items.
            let items = unsafe { array(value.items, value.count, "invalid list") }
                .map_err(|e| invalid(e.to_string()))?;
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                // SAFETY: as for the list.
                values
                    .push(unsafe { value_in(item) }?.ok_or_else(|| invalid("a list has no null"))?);
            }
            Value::List(values)
        }
        other => return Err(invalid(format!("unknown value type {other}"))),
    }))
}

/// # Safety
/// The value is NULL or a readable C string.
pub(super) unsafe fn optional<'a>(value: *const c_char, what: &str) -> Outcome<Option<&'a str>> {
    if value.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller promises it.
    unsafe { text_in(value, what) }.map(Some)
}

/// # Safety
/// A non-null text is readable.
pub(super) unsafe fn text_in<'a>(value: *const c_char, what: &str) -> Outcome<&'a str> {
    // SAFETY: the caller promises it.
    unsafe { string(value) }.map_err(|_| invalid(format!("missing {what}")))
}

/// # Safety
/// The array has `count` readable texts.
pub(super) unsafe fn texts_in(values: *const *const c_char, count: usize) -> Outcome<Vec<String>> {
    // SAFETY: the caller promises it.
    let values = unsafe { array(values, count, "invalid list of texts") }
        .map_err(|e| invalid(e.to_string()))?;
    values
        .iter()
        // SAFETY: each text is readable.
        .map(|v| unsafe { text_in(*v, "text") }.map(str::to_owned))
        .collect()
}

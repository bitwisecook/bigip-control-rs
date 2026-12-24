// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The value of a database variable in its own type, with its range.

use std::ffi::{CString, c_char};
use std::ptr;

use bigip_control::{Observation, Problem, ValueRange, VariableValue, variable};

use crate::ffi::Out;

use super::error::{ErrorOut, Outcome, status, text};
use super::key::KeyHandle;
use super::links::observed;
use super::value::{optional, text_in};
use super::view::ViewHandle;

/// The type of a value.
const UNSET: u32 = 0;
const FLAG: u32 = 1;
const WORD: u32 = 2;
const NUMBER: u32 = 3;
const LARGE_NUMBER: u32 = 4;
const ADDRESS: u32 = 5;
const PORTS: u32 = 6;
const TEXT: u32 = 7;
const OUTSIDE: u32 = 8;

/// The type of a range.
const RANGE_OTHER: u32 = 0;
const RANGE_WORDS: u32 = 1;
const RANGE_INTEGER: u32 = 2;
const RANGE_TEXT: u32 = 3;
const RANGE_ADDRESS: u32 = 4;
const RANGE_PORTS: u32 = 5;

/// `bigip_variable_value`. The text is of the same handle.
#[repr(C)]
pub struct CVariableValue {
    kind: u32,
    flag: bool,
    number: i64,
    large_number: u64,
    text: *const c_char,
}

impl CVariableValue {
    fn new(kind: u32) -> Self {
        Self {
            kind,
            flag: false,
            number: 0,
            large_number: 0,
            text: ptr::null(),
        }
    }

    /// A number that has no form in C stays text.
    fn number(number: i128) -> Self {
        if let Ok(number) = i64::try_from(number) {
            return Self {
                number,
                ..Self::new(NUMBER)
            };
        }
        u64::try_from(number).map_or_else(
            |_| Self::new(TEXT),
            |large_number| Self {
                large_number,
                ..Self::new(LARGE_NUMBER)
            },
        )
    }

    fn limit(limit: Option<i128>) -> Self {
        limit.map_or_else(|| Self::new(UNSET), Self::number)
    }
}

/// `bigip_variable_range`.
#[repr(C)]
pub struct CVariableRange {
    kind: u32,
    min: CVariableValue,
    max: CVariableValue,
    words: *const *const c_char,
    word_count: usize,
    text: *const c_char,
}

/// A typed value and its range. The heap parts never move, so the pointers
/// stay valid while the handle exists.
pub struct VariableHandle {
    value: CVariableValue,
    range: CVariableRange,
    _texts: Vec<CString>,
    _words: Vec<*const c_char>,
}

impl VariableHandle {
    fn new(value: &VariableValue, range: &ValueRange) -> Self {
        let shown = match value {
            VariableValue::Flag(on) => range.word(*on).map(str::to_owned),
            VariableValue::Number(number) => Some(number.to_string()),
            VariableValue::Address(address) => Some(address.to_string()),
            VariableValue::Word(shown)
            | VariableValue::Ports(shown)
            | VariableValue::Text(shown)
            | VariableValue::Outside(shown) => Some(shown.to_string()),
            _ => None,
        };
        let mut view = match value {
            VariableValue::Unset => CVariableValue::new(UNSET),
            VariableValue::Flag(flag) => CVariableValue {
                flag: *flag,
                ..CVariableValue::new(FLAG)
            },
            VariableValue::Word(_) => CVariableValue::new(WORD),
            VariableValue::Number(number) => CVariableValue::number(*number),
            VariableValue::Address(_) => CVariableValue::new(ADDRESS),
            VariableValue::Ports(_) => CVariableValue::new(PORTS),
            VariableValue::Outside(_) => CVariableValue::new(OUTSIDE),
            _ => CVariableValue::new(TEXT),
        };
        let (kind, min, max) = match range {
            ValueRange::Words(_) => (RANGE_WORDS, None, None),
            ValueRange::Integer { limits, .. } => {
                let (min, max) = limits.unzip();
                (RANGE_INTEGER, min, max)
            }
            ValueRange::Text { min, max } => (RANGE_TEXT, min.map(i128::from), max.map(i128::from)),
            ValueRange::Address { .. } => (RANGE_ADDRESS, None, None),
            ValueRange::Ports => (RANGE_PORTS, None, None),
            _ => (RANGE_OTHER, None, None),
        };
        let mut texts = vec![text(&range.to_string())];
        if let ValueRange::Words(words) = range {
            texts.extend(words.iter().map(|word| text(word)));
        }
        let words: Vec<_> = texts[1..].iter().map(|word| word.as_ptr()).collect();
        if let Some(shown) = shown {
            let shown = text(&shown);
            view.text = shown.as_ptr();
            texts.push(shown);
        }
        Self {
            value: view,
            range: CVariableRange {
                kind,
                min: CVariableValue::limit(min),
                max: CVariableValue::limit(max),
                words: words.as_ptr(),
                word_count: words.len(),
                text: texts[0].as_ptr(),
            },
            _texts: texts,
            _words: words,
        }
    }
}

fn read(
    view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    value: fn(&Observation) -> Result<VariableValue, Problem>,
) -> Outcome<VariableHandle> {
    let variable = observed(view, key)?;
    let (value, range) = (value(variable)?, variable::range(variable)?);
    Ok(VariableHandle::new(&value, &range))
}

/// The value of a database variable in its type. No I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_variable(
    view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    out: Out<'_, Option<Box<VariableHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || read(view, key, variable::value))
}

/// The default of a database variable in its type. No I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_variable_default(
    view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    out: Out<'_, Option<Box<VariableHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || read(view, key, variable::default_value))
}

/// The range of a database variable, also of a secret, without a value. No I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_variable_range(
    view: Option<&ViewHandle>,
    key: Option<&KeyHandle>,
    out: Out<'_, Option<Box<VariableHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || read(view, key, |_| Ok(VariableValue::Unset)))
}

/// Reads a text of the device with a range of the device. No I/O.
///
/// # Safety
/// The range is a readable C string, and so is the value if it is not NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_variable_read(
    range: *const c_char,
    value: *const c_char,
    out: Out<'_, Option<Box<VariableHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable strings.
        let (range, value) = unsafe { (text_in(range, "range")?, optional(value, "value")?) };
        let range = ValueRange::read(range);
        let value = value.map_or(VariableValue::Unset, |value| range.value(value));
        Ok(VariableHandle::new(&value, &range))
    })
}

/// The value that the handle lends.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_variable_get(variable: Option<&VariableHandle>) -> Option<&CVariableValue> {
    variable.map(|variable| &variable.value)
}

/// The range that the handle lends.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_variable_permits(
    variable: Option<&VariableHandle>,
) -> Option<&CVariableRange> {
    variable.map(|variable| &variable.range)
}

/// Frees the value and everything that it lent. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_variable_free(_: Option<Box<VariableHandle>>) {}

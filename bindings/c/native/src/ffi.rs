// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The types at the boundary with C.
//!
//! A handle comes in as `Option<&T>`, goes back for release as
//! `Option<Box<T>>`, and the memory for a result is an [`Out`]. Rust gives all
//! three the layout of a C pointer, with null as `None`. The C caller has the
//! same duty as for any Rust reference: the pointer is live, and no output
//! overlaps another argument. Thus only strings, buffers and arrays, which Rust
//! cannot describe in a signature, need `unsafe`.

use std::{
    error::Error,
    ffi::{CStr, CString, c_char},
    mem::MaybeUninit,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr, slice,
};

use bigip_control::Report;

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Memory of the caller for one result. A C caller does not have to initialise
/// it, so it must not become a `&mut T`.
pub type Out<'a, T> = Option<&'a mut MaybeUninit<T>>;

/// Bytes with a length. They can belong to the caller or to a handle.
#[derive(Default)]
#[repr(C)]
pub struct Bytes {
    data: *const u8,
    length: usize,
}

impl Bytes {
    /// # Safety
    /// Non-null data must be readable for the length while the result is in use.
    pub unsafe fn readable(&self) -> Result<&[u8]> {
        // SAFETY: the caller has the same obligation.
        unsafe { array(self.data, self.length, "invalid byte buffer") }
    }
}

impl From<&[u8]> for Bytes {
    fn from(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            return Self::default();
        }
        Self {
            data: bytes.as_ptr(),
            length: bytes.len(),
        }
    }
}

/// An absent text has the same bytes as an empty one. The struct around it tells
/// them apart, if that is necessary.
impl From<Option<&str>> for Bytes {
    fn from(text: Option<&str>) -> Self {
        text.unwrap_or_default().as_bytes().into()
    }
}

/// A string that the caller must release. The default is null.
#[repr(transparent)]
pub struct OwnedText(*mut c_char);

impl Default for OwnedText {
    fn default() -> Self {
        Self(ptr::null_mut())
    }
}

impl From<CString> for OwnedText {
    fn from(text: CString) -> Self {
        Self(text.into_raw())
    }
}

impl Drop for OwnedText {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a non-null pointer comes from `into_raw`, and has one owner.
            drop(unsafe { CString::from_raw(self.0) });
        }
    }
}

/// Runs the work of one entry point. An error and a panic both become a message,
/// because an unwind must not go into C.
pub fn reply<T>(
    error: Out<'_, OwnedText>,
    task: &str,
    run: impl FnOnce() -> Result<T>,
) -> Option<Box<T>> {
    // The caller gets no value after a panic. A session changes only behind its
    // locks, and a lock records the panic.
    let (value, text) = match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(value)) => (Some(Box::new(value)), OwnedText::default()),
        Ok(Err(error)) => (None, message(&Report::new(&*error).to_string())),
        Err(_) => (None, message(task)),
    };
    if let Some(error) = error {
        error.write(text);
    }
    value
}

/// A device can send a NUL byte in the text of an error. C would lose the text
/// after it, so a space takes its place.
fn message(text: &str) -> OwnedText {
    CString::new(text.replace('\0', " "))
        .unwrap_or_default()
        .into()
}

/// Writes a view, and tells the caller if there was a view and a place for it.
pub fn write_view<T>(output: Out<'_, T>, view: Option<T>) -> bool {
    let (Some(output), Some(view)) = (output, view) else {
        return false;
    };
    output.write(view);
    true
}

/// Lends an optional string to C.
pub fn borrowed(text: Option<&CString>) -> *const c_char {
    text.map_or(ptr::null(), |text| text.as_ptr())
}

/// # Safety
/// A non-null input must be a C string that stays readable and unchanged for
/// `'a`.
pub unsafe fn string<'a>(input: *const c_char) -> Result<&'a str> {
    if input.is_null() {
        return Err("missing required string".into());
    }
    // SAFETY: the pointer is not null, and the caller promises the rest.
    Ok(unsafe { CStr::from_ptr(input) }.to_str()?)
}

/// Returns an empty slice for a count of zero, also if the pointer is null.
/// `problem` is the error for an array that cannot exist.
///
/// # Safety
/// Non-null data must be aligned and have `count` values, which stay readable
/// and unchanged for `'a`.
pub unsafe fn array<'a, T>(data: *const T, count: usize, problem: &str) -> Result<&'a [T]> {
    if count == 0 {
        return Ok(&[]);
    }
    if data.is_null() || count > isize::MAX as usize / size_of::<T>() {
        return Err(problem.into());
    }
    // SAFETY: the pointer is not null, the size is in range, and the caller
    // promises the rest.
    Ok(unsafe { slice::from_raw_parts(data, count) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_keeps_the_text_after_a_nul() {
        let mut error = MaybeUninit::uninit();
        let value = reply(Some(&mut error), "task", || {
            Err::<(), _>("before\0after".into())
        });
        assert!(value.is_none());
        // SAFETY: `reply` writes each error output.
        let error = unsafe { error.assume_init() };
        // SAFETY: `error` is a C string that stays here until the end.
        assert_eq!(unsafe { string(error.0) }.unwrap(), "before after");
    }

    #[test]
    fn a_length_needs_a_pointer() {
        // SAFETY: a null pointer is never read.
        assert!(unsafe { array::<u8>(ptr::null(), 0, "problem") }.is_ok_and(<[u8]>::is_empty));
        // SAFETY: a null pointer is never read.
        assert!(unsafe { array::<u8>(ptr::null(), 1, "problem") }.is_err());
    }
}

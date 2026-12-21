// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! C rules checked by the estate coordinator before prepare.

use std::ffi::{c_char, c_void};
use std::sync::Arc;

use bigip_control::Preview;
use bigip_control::blocking;

use crate::ffi::Out;

use super::super::error::{ErrorOut, invalid, status, text};
use super::super::preview::PreviewHandle;
use super::super::value::text_in;

type Check =
    unsafe extern "C" fn(*mut c_void, *const c_char, &PreviewHandle, &mut RuleAnswer) -> bool;

type Release = unsafe extern "C" fn(*mut c_void);

struct Context {
    data: *mut c_void,
    release: Option<Release>,
}

// SAFETY: the C contract permits the callback context to be held and released
// on any thread, and requires simultaneous invocations to be safe.
unsafe impl Send for Context {}
// SAFETY: the C contract also covers sharing the context across stage drafts.
unsafe impl Sync for Context {}

impl Drop for Context {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: this is the last use of the context transferred by the caller.
            unsafe { release(self.data) };
        }
    }
}

struct Callback {
    context: Context,
    check: Check,
}

impl Callback {
    fn check(&self, authority: &str, preview: &Preview) -> Result<(), String> {
        let authority = text(authority);
        let preview = PreviewHandle::new(preview);
        let mut answer = RuleAnswer::default();
        // SAFETY: all arguments are live and the caller registers this function
        // for the stage's declared execution placement.
        let accepted =
            unsafe { (self.check)(self.context.data, authority.as_ptr(), &preview, &mut answer) };
        if accepted {
            Ok(())
        } else {
            Err(answer
                .0
                .unwrap_or_else(|| "the rule refused the preview".into()))
        }
    }
}

/// A caller's estate rule.
pub struct RuleHandle {
    pub(super) name: String,
    pub(super) rule: blocking::Rule,
    pub(super) caller_thread: bool,
}

/// The rejection reason of a rule. The coordinator lends it during the callback.
#[derive(Default)]
pub struct RuleAnswer(Option<String>);

/// Creates a caller's estate rule.
///
/// # Safety
/// The name is a readable C string. The context and functions obey the lifetime
/// and threading contract in `control.h`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_rule_new(
    name: *const c_char,
    caller_thread: bool,
    check: Option<Check>,
    context: *mut c_void,
    release: Option<Release>,
    out: Out<'_, Option<Box<RuleHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let context = Context {
        data: context,
        release,
    };
    status(out, error, move || {
        // SAFETY: the caller promises a readable name.
        let name = unsafe { text_in(name, "rule name") }?;
        if name.is_empty() {
            return Err(invalid("a rule needs a name"));
        }
        let check = check.ok_or_else(|| invalid("a rule needs a callback"))?;
        let callback = Callback { context, check };
        Ok(RuleHandle {
            name: name.to_owned(),
            rule: Arc::new(move |authority, preview| callback.check(authority, preview)),
            caller_thread,
        })
    })
}

/// Frees one reference to the rule.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_estate_rule_free(_: Option<Box<RuleHandle>>) {}

/// Copies a rule's public rejection reason.
///
/// # Safety
/// The reason is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_estate_rule_answer_reason(
    answer: Option<&mut RuleAnswer>,
    reason: *const c_char,
) -> bool {
    // SAFETY: the caller promises a readable reason.
    let (Some(answer), Ok(reason)) = (answer, unsafe { text_in(reason, "rule reason") }) else {
        return false;
    };
    answer.0 = Some(reason.to_owned());
    true
}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Errors: one error of the taxonomy, a list of errors, and the status of
//! each call.

use std::ffi::{CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

use bigip_control::{Class, Error as CoreError, Problem};

use crate::ffi::Out;
/// The call succeeded.
pub const OK: u32 = 0;
/// The call failed, and the error has the reason.
pub const FAILED: u32 = 1;

/// One error of the taxonomy, with each field of its record.
pub struct ErrorHandle {
    kind: CString,
    pub(super) code: CString,
    class: CString,
    message: CString,
    retry: CString,
    pub(super) delivery: CString,
    retryable: bool,
    run: Option<CString>,
    attempt: Option<CString>,
    winner: Option<CString>,
    target: Option<CString>,
    operation: Option<CString>,
    device: Option<CString>,
    source: Option<CString>,
    step: Option<CString>,
    native_status: Option<u16>,
    retry_after: u64,
    attempts: usize,
    cause: Option<Box<ErrorHandle>>,
    /// The items of a partial error. An item without an error succeeded.
    outcomes: Vec<(CString, Option<ErrorHandle>)>,
    record: CString,
}

pub(super) fn text(value: &str) -> CString {
    CString::new(value.replace('\0', " ")).unwrap_or_default()
}

impl ErrorHandle {
    /// The handle of one record of the core: the same record in every binding.
    pub(super) fn of_record(record: &serde_json::Value) -> Self {
        let field = |name: &str| record[name].as_str().map(text);
        let inner = |name: &str, key: &str| record[name][key].as_str().map(text);
        Self {
            kind: field("kind").unwrap_or_default(),
            code: field("code").unwrap_or_default(),
            class: field("class").unwrap_or_default(),
            message: field("message").unwrap_or_default(),
            retry: inner("retry", "advice").unwrap_or_default(),
            delivery: field("delivery").unwrap_or_default(),
            retryable: record["retryable"].as_bool().unwrap_or(false),
            run: field("run"),
            attempt: field("attempt"),
            winner: field("winner"),
            target: inner("target", "object"),
            operation: inner("operation", "name"),
            device: inner("device", "authority"),
            source: field("source"),
            step: field("step"),
            native_status: record["native"]["status"]
                .as_u64()
                .and_then(|s| u16::try_from(s).ok()),
            retry_after: record["retry"]["seconds"].as_u64().unwrap_or(0),
            attempts: record["attempts"].as_array().map_or(0, Vec::len),
            cause: record["cause"]
                .is_object()
                .then(|| Box::new(Self::of_record(&record["cause"]))),
            outcomes: record["outcomes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|item| {
                    let error = item[1].is_object().then(|| Self::of_record(&item[1]));
                    (text(item[0].as_str().unwrap_or_default()), error)
                })
                .collect(),
            record: text(&record.to_string()),
        }
    }
}

impl ErrorHandle {
    pub(super) fn copy(&self) -> Self {
        let record = serde_json::from_slice(self.record.as_bytes()).unwrap_or_default();
        Self::of_record(&record)
    }
}

impl From<&CoreError> for ErrorHandle {
    fn from(error: &CoreError) -> Self {
        Self::of_record(&bigip_control::record::record(error))
    }
}

pub(super) fn invalid(message: impl Into<String>) -> CoreError {
    Problem::new(Class::Invalid, "bigip.c.argument", message).into()
}

pub(super) type Outcome<T> = std::result::Result<T, CoreError>;
pub(crate) type ErrorOut<'a> = Out<'a, Option<Box<ErrorHandle>>>;

/// Runs one entry point: writes the result or the error, and returns the
/// status. A panic becomes an internal error, because an unwind must not go
/// into C.
pub(super) fn status<T>(
    out: Out<'_, Option<Box<T>>>,
    error: ErrorOut<'_>,
    work: impl FnOnce() -> Outcome<T>,
) -> u32 {
    let result = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
        Err(Problem::new(Class::Internal, "bigip.c.panic", "a fault in the library").into())
    });
    match result {
        Ok(value) => {
            if let Some(out) = out {
                out.write(Some(Box::new(value)));
            }
            if let Some(error) = error {
                error.write(None);
            }
            OK
        }
        Err(failure) => {
            if let Some(out) = out {
                out.write(None);
            }
            if let Some(error) = error {
                error.write(Some(Box::new(ErrorHandle::from(&failure))));
            }
            FAILED
        }
    }
}

/// As [`status`], for a call with no result.
pub(super) fn done(error: ErrorOut<'_>, work: impl FnOnce() -> Outcome<()>) -> u32 {
    status::<()>(None, error, work)
}

pub(super) fn json_out(
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
    work: impl FnOnce() -> Outcome<serde_json::Value>,
) -> u32 {
    text_out(out, error, || Ok(work()?.to_string()))
}

/// Gives the caller a text that `bigip_text_free` frees.
pub(super) fn text_out(
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
    work: impl FnOnce() -> Outcome<String>,
) -> u32 {
    let mut value = None;
    let result = done(error, || {
        value = Some(text(&work()?));
        Ok(())
    });
    if let Some(out) = out {
        out.write(value.map_or(ptr::null_mut(), CString::into_raw));
    }
    result
}

pub(super) fn borrowed(text: Option<&CString>) -> *const c_char {
    text.map_or(ptr::null(), |t| t.as_ptr())
}

/// The kind of the error: `error`, `in-doubt`, `lost-race` or `partial`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_kind(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.map(|e| &e.kind))
}

/// The stable code, such as `bigip.preview.changed`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_code(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.map(|e| &e.code))
}

/// The class of the taxonomy, such as `stale`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_class(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.map(|e| &e.class))
}

/// The message for people.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_message(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.map(|e| &e.message))
}

/// The advice: `never`, `refresh`, `after-delay`, `inspect-attempt` or
/// `operator-action`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_retry(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.map(|e| &e.retry))
}

/// The delivery that the transport reported.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_delivery(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.map(|e| &e.delivery))
}

/// The one retry question.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_retryable(error: Option<&ErrorHandle>) -> bool {
    error.is_some_and(|e| e.retryable)
}

/// The run of an error in doubt, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_run(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.and_then(|e| e.run.as_ref()))
}

/// The attempt of an error in doubt, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_attempt(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.and_then(|e| e.attempt.as_ref()))
}

/// The object or field that the error is about, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_target(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.and_then(|e| e.target.as_ref()))
}

/// The run that won a lost race, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_winner(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.and_then(|e| e.winner.as_ref()))
}

/// The name of the operation, such as `adaptor.commit`, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_operation(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.and_then(|e| e.operation.as_ref()))
}

/// The authority of the device, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_device(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.and_then(|e| e.device.as_ref()))
}

/// The layer and the driver, such as `driver:rest`, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_source(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.and_then(|e| e.source.as_ref()))
}

/// The native step that the device refused, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_step(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.and_then(|e| e.step.as_ref()))
}

/// The delay in seconds of `after-delay` advice, or 0.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_retry_after(error: Option<&ErrorHandle>) -> u64 {
    error.map_or(0, |e| e.retry_after)
}

/// The number of failed tries of the exchange.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_attempts(error: Option<&ErrorHandle>) -> usize {
    error.map_or(0, |e| e.attempts)
}

/// The error of the layer below, which the error lends, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_cause(error: Option<&ErrorHandle>) -> Option<&ErrorHandle> {
    error.and_then(|e| e.cause.as_deref())
}

/// The number of items of a partial error, or 0.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_outcome_count(error: Option<&ErrorHandle>) -> usize {
    error.map_or(0, |e| e.outcomes.len())
}

/// The name of an item of a partial error, or NULL after the last one.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_outcome_name(
    error: Option<&ErrorHandle>,
    index: usize,
) -> *const c_char {
    borrowed(
        error
            .and_then(|e| e.outcomes.get(index))
            .map(|item| &item.0),
    )
}

/// The error of an item of a partial error, or NULL if the item succeeded.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_outcome_error(
    error: Option<&ErrorHandle>,
    index: usize,
) -> Option<&ErrorHandle> {
    error?.outcomes.get(index)?.1.as_ref()
}

/// True for an error in doubt: an effect was possibly applied. Never send
/// again; read the outcome of the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_is_in_doubt(error: Option<&ErrorHandle>) -> bool {
    error.is_some_and(|e| e.kind.as_bytes() == b"in-doubt")
}

/// The `errno` of the meaning of the class, such as `ECONNREFUSED`, or 0.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_errno(error: Option<&ErrorHandle>) -> i32 {
    let Some(error) = error else { return 0 };
    // An error in doubt or a partial error is never a network failure or a
    // timeout: some effect may have come.
    if matches!(error.kind.to_str(), Ok("in-doubt" | "partial")) {
        return 0;
    }
    let code = error.code.to_str().unwrap_or_default();
    match error.class.to_str().unwrap_or_default() {
        "invalid" | "missing-input" => libc::EINVAL,
        "unsupported" => libc::ENOTSUP,
        "unauthenticated" | "denied" => libc::EACCES,
        "not-found" => libc::ENOENT,
        "conflict" => libc::EEXIST,
        "unavailable" if code.ends_with(".refused") => libc::ECONNREFUSED,
        "unavailable" if code.ends_with(".no-reply") => libc::ETIMEDOUT,
        "unavailable" => libc::ECONNRESET,
        "exhausted" => libc::EAGAIN,
        "cancelled" => libc::ECANCELED,
        _ => 0,
    }
}

/// The HTTP status of the device, or 0.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_native_status(error: Option<&ErrorHandle>) -> u16 {
    error.and_then(|e| e.native_status).unwrap_or(0)
}

/// The whole record as JSON, with the outcomes of a partial error.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_record(error: Option<&ErrorHandle>) -> *const c_char {
    borrowed(error.map(|e| &e.record))
}

/// The error of a record, such as one that `bigip_error_record()` gave in a
/// different process, or NULL if the text is not a record.
///
/// # Safety
/// A non-null record is a text that ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_error_from_record(
    record: *const c_char,
) -> Option<Box<ErrorHandle>> {
    if record.is_null() {
        return None;
    }
    // SAFETY: the caller gives a text that ends with a zero byte.
    let text = unsafe { std::ffi::CStr::from_ptr(record) }.to_str().ok()?;
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let error = bigip_control::record::error(&value);
    Some(Box::new(ErrorHandle::from(&error)))
}

/// Frees an error. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_free(_: Option<Box<ErrorHandle>>) {}

/// Frees a text that the library gave. NULL is safe.
///
/// # Safety
/// A non-null text must come from the library, and is freed one time.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_text_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: the text comes from `CString::into_raw`.
        drop(unsafe { CString::from_raw(text) });
    }
}

/// A list of errors, such as the problems of a check.
pub struct Errors(pub(super) Vec<ErrorHandle>);

/// The number of errors.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_errors_count(errors: Option<&Errors>) -> usize {
    errors.map_or(0, |e| e.0.len())
}

/// An error, lent until the list is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_errors_at(errors: Option<&Errors>, index: usize) -> Option<&ErrorHandle> {
    errors.and_then(|e| e.0.get(index))
}

/// Frees a list of errors. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_errors_free(_: Option<Box<Errors>>) {}

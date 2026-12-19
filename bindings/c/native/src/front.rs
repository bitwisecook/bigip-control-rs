// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The front door in C: `bigip_adaptor_open`, a device for each authority,
//! loads into views, and transactions with durable runs and outcomes.
//!
//! Each call returns `BIGIP_OK` or `BIGIP_FAILED`, and gives a
//! `bigip_error` through its last parameter. A handle that a call makes
//! belongs to the caller, who frees it with its own function. A text or a
//! struct that a handle lends stays valid until that handle is freed.

use std::{
    ffi::{CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError},
    thread,
    time::{Duration, Instant},
};

use bigip_control::{
    Call, Class, Delivery, Desired, Error as CoreError, FieldState, Kind, ObjectRef, Observation,
    Presence, Problem, Read, Value,
    blocking::{self, Profile, Providers},
    secret::SecretToken,
    transport::{HttpExchange, HttpReply, HttpRequest},
};
use serde_json::Value as Json;

use crate::{
    driver::{Answer, Driver, MessageView, answer_with, request_of},
    ffi::{Bytes, Out, array, string},
    resolver::Resolver,
};

/// The call succeeded.
pub const OK: u32 = 0;
/// The call failed, and the error has the reason.
pub const FAILED: u32 = 1;

// Errors.

/// One error of the taxonomy, with each field of its record.
pub struct ErrorHandle {
    kind: CString,
    code: CString,
    class: CString,
    message: CString,
    retry: CString,
    delivery: CString,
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
    record: CString,
}

fn text(value: &str) -> CString {
    CString::new(value.replace('\0', " ")).unwrap_or_default()
}

impl ErrorHandle {
    /// The handle of one record of the core: the same record in every binding.
    fn of_record(record: &serde_json::Value) -> Self {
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
            record: text(&record.to_string()),
        }
    }
}

impl From<&CoreError> for ErrorHandle {
    fn from(error: &CoreError) -> Self {
        Self::of_record(&bigip_control::record::record(error))
    }
}

fn invalid(message: impl Into<String>) -> CoreError {
    Problem::new(Class::Invalid, "bigip.c.argument", message).into()
}

type Outcome<T> = std::result::Result<T, CoreError>;
type ErrorOut<'a> = Out<'a, Option<Box<ErrorHandle>>>;

/// Runs one entry point: writes the result or the error, and returns the
/// status. A panic becomes an internal error, because an unwind must not go
/// into C.
fn status<T>(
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
fn done(error: ErrorOut<'_>, work: impl FnOnce() -> Outcome<()>) -> u32 {
    status::<()>(None, error, work)
}

fn borrowed(text: Option<&CString>) -> *const c_char {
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

// Values.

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
    kind: u32,
    flag: bool,
    integer: i64,
    text: *const c_char,
    items: *const CValue,
    count: usize,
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
struct OwnedValue {
    view: CValue,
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

    fn none() -> Self {
        Self::scalar(CValue::default())
    }

    fn integer(n: i64) -> Self {
        Self::scalar(CValue {
            kind: VALUE_INTEGER,
            integer: n,
            ..CValue::default()
        })
    }

    fn flag(f: bool) -> Self {
        Self::scalar(CValue {
            kind: VALUE_FLAG,
            flag: f,
            ..CValue::default()
        })
    }

    fn texted(kind: u32, value: &str) -> Self {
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

    fn of(value: &Value) -> Self {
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

    fn of_json(value: &Json) -> Self {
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
unsafe fn value_in(value: &CValue) -> Outcome<Option<Value>> {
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
/// A non-null text is readable.
unsafe fn text_in<'a>(value: *const c_char, what: &str) -> Outcome<&'a str> {
    // SAFETY: the caller promises it.
    unsafe { string(value) }.map_err(|_| invalid(format!("missing {what}")))
}

/// # Safety
/// The array has `count` readable texts.
unsafe fn texts_in(values: *const *const c_char, count: usize) -> Outcome<Vec<String>> {
    // SAFETY: the caller promises it.
    let values = unsafe { array(values, count, "invalid list of texts") }
        .map_err(|e| invalid(e.to_string()))?;
    values
        .iter()
        // SAFETY: each text is readable.
        .map(|v| unsafe { text_in(*v, "text") }.map(str::to_owned))
        .collect()
}

// Profiles and providers.

/// The profiles of an adaptor, keyed by authority.
#[derive(Default)]
pub struct Profiles(Vec<(String, Profile)>);

/// A REST driver of the program, as a transport of the core.
struct Exchange(Driver);

impl HttpExchange for Exchange {
    fn exchange(&self, _call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        self.0.exchange(request).map_err(|_| {
            Problem::new(
                Class::Unavailable,
                "bigip.driver.failed",
                "the function of the driver gave no answer",
            )
            .delivered(Delivery::MaybeDelivered)
        })
    }

    fn protects_secrets(&self) -> bool {
        self.0.verifies_tls()
    }
}

/// Makes an empty set of profiles.
#[unsafe(no_mangle)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "C gets a pointer that it frees"
)]
pub extern "C" fn bigip_profiles_new() -> Box<Profiles> {
    Box::default()
}

/// Frees profiles. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profiles_free(_: Option<Box<Profiles>>) {}

/// Adds iControl REST through a driver of the program for an authority.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profiles_add_driver(
    profiles: Option<&mut Profiles>,
    authority: *const c_char,
    driver: Option<&Driver>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        let driver = driver.ok_or_else(|| invalid("missing driver"))?.clone();
        profiles
            .0
            .push((authority.into(), Profile::rest(Exchange(driver))));
        Ok(())
    })
}

/// Adds an archive (UCS or SCF) from bytes for an authority. Read-only.
///
/// # Safety
/// The texts are readable C strings, and the bytes are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profiles_add_archive(
    profiles: Option<&mut Profiles>,
    authority: *const c_char,
    name: *const c_char,
    content: Bytes,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        // SAFETY: the caller promises readable strings and bytes.
        let (authority, name, content) = unsafe {
            (
                text_in(authority, "authority")?,
                text_in(name, "name")?,
                content.readable().map_err(|e| invalid(e.to_string()))?,
            )
        };
        profiles.0.push((
            authority.into(),
            Profile::archive(bigip_control::transport::file::Bytes::new(
                name,
                content.to_vec(),
            )),
        ));
        Ok(())
    })
}

/// Adds the fixture device, for tests, for an authority.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profiles_add_fixture(
    profiles: Option<&mut Profiles>,
    authority: *const c_char,
    device: Option<&FixtureDevice>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        profiles
            .0
            .push((authority.into(), Profile::rest(device.0.clone())));
        Ok(())
    })
}

/// One way to reach a device, before it goes into the profiles.
pub struct ProfileHandle(Profile);

/// iControl REST through a driver of the program, as a profile value.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profile_driver(
    driver: Option<&Driver>,
    out: Out<'_, Option<Box<ProfileHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let driver = driver.ok_or_else(|| invalid("missing driver"))?.clone();
        Ok(ProfileHandle(Profile::rest(Exchange(driver))))
    })
}

/// iControl REST of the fixture device, as a profile value.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profile_fixture(
    device: Option<&FixtureDevice>,
    out: Out<'_, Option<Box<ProfileHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        Ok(ProfileHandle(Profile::rest(device.0.clone())))
    })
}

/// tmsh of the fixture device, as a profile value.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profile_fixture_tmsh(
    device: Option<&FixtureDevice>,
    out: Out<'_, Option<Box<ProfileHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        Ok(ProfileHandle(Profile::tmsh(device.0.clone())))
    })
}

/// One device through more than one driver, in this order. A read uses the
/// next driver only when the one before it did not send; a write goes
/// through the first driver that carries the whole change. The parts stay
/// the caller's.
///
/// # Safety
/// The array has `count` readable profile pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profile_ordered(
    parts: *const Option<&ProfileHandle>,
    count: usize,
    out: Out<'_, Option<Box<ProfileHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises `count` readable pointers.
        let parts = unsafe { array(parts, count, "invalid list of profiles") }
            .map_err(|e| invalid(e.to_string()))?;
        let parts = parts
            .iter()
            .map(|p| {
                p.map(|p| p.0.clone())
                    .ok_or_else(|| invalid("missing profile"))
            })
            .collect::<Outcome<Vec<_>>>()?;
        Ok(ProfileHandle(Profile::ordered(parts)))
    })
}

/// Frees a profile value. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_profile_free(_: Option<Box<ProfileHandle>>) {}

/// Adds a profile value for an authority. The profile stays the caller's.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_profiles_add(
    profiles: Option<&mut Profiles>,
    authority: *const c_char,
    profile: Option<&ProfileHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        let profile = profile.ok_or_else(|| invalid("missing profile"))?;
        profiles.0.push((authority.into(), profile.0.clone()));
        Ok(())
    })
}

/// The providers of an adaptor: the journal and the resolver of secrets.
pub struct ProvidersHandle(Providers);

/// Providers with a journal in memory, which ends with the process.
#[unsafe(no_mangle)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "C gets a pointer that it frees"
)]
pub extern "C" fn bigip_providers_in_memory() -> Box<ProvidersHandle> {
    Box::new(ProvidersHandle(Providers::in_memory()))
}

/// Providers with a durable journal in a directory.
///
/// # Safety
/// The directory is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_providers_journal(
    directory: *const c_char,
    out: Out<'_, Option<Box<ProvidersHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises a readable string.
        let directory = unsafe { text_in(directory, "directory") }?;
        Ok(ProvidersHandle(Providers::journal(directory)?))
    })
}

/// Gives the providers a resolver of secrets. The driver calls it just
/// before the send.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_providers_set_secrets(
    providers: Option<&mut ProvidersHandle>,
    resolver: Option<&Resolver>,
) -> bool {
    let (Some(providers), Some(resolver)) = (providers, resolver) else {
        return false;
    };
    providers.0 = providers.0.clone().secrets(Arc::new(resolver.clone()));
    true
}

/// Frees providers. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_providers_free(_: Option<Box<ProvidersHandle>>) {}

// The adaptor and its devices.

/// An open adaptor.
pub struct AdaptorHandle(blocking::Adaptor);

/// Opens an adaptor for the profiles. NULL providers keep the journal in
/// memory.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_adaptor_open(
    profiles: Option<&Profiles>,
    providers: Option<&ProvidersHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<AdaptorHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let profiles = profiles.ok_or_else(|| invalid("missing profiles"))?;
        let profiles: Vec<(String, Profile)> = profiles.0.clone();
        let providers = providers.map_or_else(Providers::in_memory, |p| p.0.clone());
        let adaptor = wait(
            call,
            || None,
            move |_| {
                blocking::Adaptor::open(
                    profiles.iter().map(|(a, p)| (a.as_str(), p.clone())),
                    providers,
                )
            },
        )?;
        Ok(AdaptorHandle(adaptor))
    })
}

/// Frees an adaptor. A device, a transaction or a run that it gave stays
/// usable. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_adaptor_free(_: Option<Box<AdaptorHandle>>) {}

/// A device of the adaptor.
pub struct DeviceHandle {
    device: blocking::Device,
    authority: CString,
}

/// The device of an authority. No I/O.
///
/// # Safety
/// The authority is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_adaptor_device(
    adaptor: Option<&AdaptorHandle>,
    authority: *const c_char,
    out: Out<'_, Option<Box<DeviceHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let adaptor = adaptor.ok_or_else(|| invalid("missing adaptor"))?;
        // SAFETY: the caller promises a readable string.
        let authority = unsafe { text_in(authority, "authority") }?;
        Ok(DeviceHandle {
            device: adaptor.0.device(authority)?,
            authority: text(authority),
        })
    })
}

/// Finds a run by its ID, from this or another process.
///
/// # Safety
/// The ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_adaptor_run(
    adaptor: Option<&AdaptorHandle>,
    id: *const c_char,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let adaptor = adaptor.ok_or_else(|| invalid("missing adaptor"))?.0.clone();
        // SAFETY: the caller promises a readable string.
        let id = unsafe { text_in(id, "run ID") }?.to_owned();
        let run = wait(call, || None, move |_| adaptor.run(&id))?;
        Ok(RunHandle::new(run))
    })
}

/// The statuses of the runs that a recovery continued.
pub struct RunStatuses(Vec<RunStatusHandle>);

/// Continues each run of the journal that has no final outcome.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_adaptor_recover(
    adaptor: Option<&AdaptorHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatuses>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let adaptor = adaptor.ok_or_else(|| invalid("missing adaptor"))?.0.clone();
        let statuses = wait(call, || None, move |call| adaptor.recover(call))?;
        Ok(RunStatuses(
            statuses.iter().map(RunStatusHandle::new).collect(),
        ))
    })
}

/// The number of statuses.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_statuses_count(statuses: Option<&RunStatuses>) -> usize {
    statuses.map_or(0, |s| s.0.len())
}

/// A status, lent until the list is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_statuses_at(
    statuses: Option<&RunStatuses>,
    index: usize,
) -> Option<&RunStatusHandle> {
    statuses.and_then(|s| s.0.get(index))
}

/// Frees a list of statuses. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_statuses_free(_: Option<Box<RunStatuses>>) {}

/// Frees a device. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_free(_: Option<Box<DeviceHandle>>) {}

/// The authority of a device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_device_authority(device: Option<&DeviceHandle>) -> *const c_char {
    borrowed(device.map(|d| &d.authority))
}

/// The key of an object: its catalogue kind and its full name.
pub struct KeyHandle {
    key: ObjectRef,
    kind: CString,
    name: CString,
}

impl KeyHandle {
    fn new(key: ObjectRef) -> Self {
        Self {
            kind: text(&key.kind.path()),
            name: text(key.name.as_deref().unwrap_or_default()),
            key,
        }
    }
}

/// The key of an object of a catalogue kind, such as `ltm/pool`. No I/O.
///
/// # Safety
/// The kind and the path are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_key(
    device: Option<&DeviceHandle>,
    kind: *const c_char,
    path: *const c_char,
    out: Out<'_, Option<Box<KeyHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable strings.
        let (kind, path) = unsafe { (text_in(kind, "kind")?, text_in(path, "path")?) };
        Ok(KeyHandle::new(device.device.key(kind, path)?))
    })
}

/// The catalogue kind of a key.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_key_kind(key: Option<&KeyHandle>) -> *const c_char {
    borrowed(key.map(|k| &k.kind))
}

/// The full name of a key.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_key_name(key: Option<&KeyHandle>) -> *const c_char {
    borrowed(key.map(|k| &k.name))
}

/// Frees a key. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_key_free(_: Option<Box<KeyHandle>>) {}

/// What a load reads, and the limit of its wait.
#[repr(C)]
pub struct LoadOptions {
    kind: *const c_char,
    keys: *const Option<&'static KeyHandle>,
    key_count: usize,
    follow: *const *const c_char,
    follow_count: usize,
    whole: bool,
    call: Option<&'static CallHandle>,
}

/// A call: the limit and the cancellation of the waits that use it.
pub struct CallHandle(Arc<CallShared>);

struct CallShared {
    deadline: Option<Instant>,
    cancelled: Mutex<bool>,
    wake: Condvar,
}

impl CallShared {
    fn cancelled(&self) -> MutexGuard<'_, bool> {
        self.cancelled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// A new call. Its limit counts from now, for every wait that uses it, and 0
/// has no limit.
#[unsafe(no_mangle)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "the C caller owns the handle"
)]
pub extern "C" fn bigip_call_new(timeout_ms: u32) -> Box<CallHandle> {
    let deadline =
        (timeout_ms > 0).then(|| Instant::now() + Duration::from_millis(u64::from(timeout_ms)));
    Box::new(CallHandle(Arc::new(CallShared {
        deadline,
        cancelled: Mutex::new(false),
        wake: Condvar::new(),
    })))
}

/// Ends each wait that uses the call, now and later. Any thread can call it,
/// also while a wait is in progress. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_call_cancel(call: Option<&CallHandle>) {
    if let Some(call) = call {
        *call.0.cancelled() = true;
        call.0.wake.notify_all();
    }
}

/// True after `bigip_call_cancel()`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_call_cancelled(call: Option<&CallHandle>) -> bool {
    call.is_some_and(|call| *call.0.cancelled())
}

/// Frees a call. Free it only after each wait that uses it has returned.
/// NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_call_free(_: Option<Box<CallHandle>>) {}

/// Runs a wait. Without a call, the work runs on the thread of the caller.
/// With a call, it runs on a thread of the library, and the wait ends when the
/// work ends, the call is cancelled, or its limit passes. Then work before an
/// admission stops at its next check, and a run continues on its own call.
fn wait<T: Send + 'static>(
    call: Option<&CallHandle>,
    run: impl FnOnce() -> Option<String>,
    work: impl FnOnce(&Call) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    let Some(handle) = call else {
        return work(&Call::new());
    };
    let shared = Arc::clone(&handle.0);
    let ended = |code: &str, message: &str| {
        let mut problem = Problem::new(Class::Cancelled, code, message);
        if let Some(run) = run() {
            problem = problem.target(run);
        }
        Err(problem.into())
    };
    if *shared.cancelled() {
        return ended(
            bigip_control::record::WAIT_CANCELLED,
            "the call was cancelled before the work started",
        );
    }
    let core = Call::new();
    let worker = core.clone();
    let slot: Arc<Mutex<Option<Outcome<T>>>> = Arc::new(Mutex::new(None));
    let (put, notify) = (Arc::clone(&slot), Arc::clone(&shared));
    thread::Builder::new()
        .name("bigip-call".into())
        .spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| work(&worker))).unwrap_or_else(|_| {
                Err(Problem::new(Class::Internal, "bigip.c.panic", "a fault in the library").into())
            });
            // The result goes in under the lock of the call, so the wait
            // never misses the wake.
            let _held = notify.cancelled();
            *put.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
            notify.wake.notify_all();
        })
        .map_err(|e| Problem::new(Class::Internal, "bigip.c.thread", e.to_string()))?;
    let mut cancelled = shared.cancelled();
    loop {
        if let Some(result) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() {
            return result;
        }
        if *cancelled {
            drop(cancelled);
            core.cancel();
            return ended(
                bigip_control::record::WAIT_CANCELLED,
                "the wait was cancelled; a run that was admitted continues",
            );
        }
        let now = Instant::now();
        match shared.deadline {
            Some(deadline) if now >= deadline => {
                drop(cancelled);
                core.cancel();
                return ended(
                    bigip_control::record::WAIT_TIMEOUT,
                    "the wait ended at its limit; a run that was admitted continues",
                );
            }
            Some(deadline) => {
                cancelled = shared
                    .wake
                    .wait_timeout(cancelled, deadline - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            None => {
                cancelled = shared
                    .wake
                    .wait(cancelled)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

/// Loads objects into an immutable view: every object of `kind`, or the
/// `keys`, and every object that a `follow` path reaches.
///
/// # Safety
/// The options and each text, key and array that they point at are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_load(
    device: Option<&DeviceHandle>,
    options: Option<&LoadOptions>,
    out: Out<'_, Option<Box<ViewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let options = options.ok_or_else(|| invalid("missing options"))?;
        // SAFETY: the caller promises readable arrays and texts.
        let (keys, follow) = unsafe {
            (
                array(options.keys, options.key_count, "invalid keys")
                    .map_err(|e| invalid(e.to_string()))?,
                texts_in(options.follow, options.follow_count)?,
            )
        };
        let mut read = Read {
            names: keys
                .iter()
                .map(|k| {
                    k.map(|k| k.key.clone())
                        .ok_or_else(|| invalid("missing key"))
                })
                .collect::<Outcome<_>>()?,
            follow,
            whole: options.whole,
            ..Read::default()
        };
        if !options.kind.is_null() {
            // SAFETY: a non-null kind is readable.
            read.kind = Some(Kind::new(unsafe { text_in(options.kind, "kind") }?));
        } else if read.names.is_empty() {
            return Err(invalid("give a kind or keys"));
        }
        let device = device.device.clone();
        let view = wait(options.call, || None, move |call| device.load(call, read))?;
        Ok(ViewHandle::new(&view))
    })
}

// Views.

/// The state of a field.
pub const FIELD_KNOWN: u32 = 0;
pub const FIELD_NULL: u32 = 1;
pub const FIELD_UNSET: u32 = 2;
pub const FIELD_UNREAD: u32 = 3;
pub const FIELD_OPAQUE: u32 = 4;

/// One field of an observation, as C reads it.
#[repr(C)]
pub struct CField {
    name: *const c_char,
    state: u32,
    value: CValue,
}

struct FieldHandle {
    view: CField,
    name: CString,
    _value: OwnedValue,
}

/// The facts about one object from one source.
pub struct ObservationHandle {
    key: KeyHandle,
    source: CString,
    present: bool,
    absent: bool,
    revision: Option<u64>,
    fields: Vec<FieldHandle>,
    parts: Vec<(CString, ObservationHandle)>,
    /// The source of each field that another driver gave.
    sources: Vec<(String, CString)>,
}

impl FieldHandle {
    fn new(name: &str, state: &FieldState) -> Self {
        let name = text(name);
        let (state, value) = match state {
            FieldState::Known { value, .. } => (FIELD_KNOWN, OwnedValue::of(value)),
            FieldState::ExplicitNull => (FIELD_NULL, OwnedValue::none()),
            FieldState::Unset => (FIELD_UNSET, OwnedValue::none()),
            FieldState::Unread(_) => (FIELD_UNREAD, OwnedValue::none()),
            FieldState::Opaque(raw) => (FIELD_OPAQUE, OwnedValue::texted(VALUE_TEXT, raw)),
        };
        let view = CField {
            name: name.as_ptr(),
            state,
            value: copy(&value.view),
        };
        Self {
            view,
            name,
            _value: value,
        }
    }
}

impl ObservationHandle {
    fn new(observation: &Observation) -> Self {
        let fields = observation
            .fields
            .iter()
            .map(|(name, state)| FieldHandle::new(name, state))
            .collect();
        Self {
            sources: observation
                .sources
                .iter()
                .map(|(name, p)| (name.to_string(), text(&p.source)))
                .collect(),
            key: KeyHandle::new(observation.key.clone()),
            source: text(&observation.provenance.source),
            present: observation.presence == Presence::Present,
            absent: observation.presence == Presence::Absent,
            revision: observation.provenance.revision,
            fields,
            parts: observation
                .parts
                .iter()
                .map(|(name, part)| (text(name), Self::new(part)))
                .collect(),
        }
    }
}

/// One field that two drivers of a device give with different values.
#[repr(C)]
pub struct CDifference {
    key: *const KeyHandle,
    field: *const c_char,
    kept_source: *const c_char,
    kept: *const CField,
    source: *const c_char,
    other: *const CField,
}

/// A difference and the storage that its pointers lend. Each pointer points
/// to the heap, so a move of the handle keeps them valid.
struct DifferenceHandle {
    view: CDifference,
    _key: Box<KeyHandle>,
    _field: CString,
    _kept_source: CString,
    _kept: Option<Box<FieldHandle>>,
    _source: CString,
    _other: Box<FieldHandle>,
}

impl DifferenceHandle {
    fn new(
        difference: &bigip_control::SourceDifference<'_>,
        source: &bigip_control::Provenance,
        state: &FieldState,
    ) -> Self {
        let key = Box::new(KeyHandle::new(difference.key.clone()));
        let field = text(difference.field);
        let kept_source = text(&difference.source.source);
        let kept = difference
            .kept
            .map(|state| Box::new(FieldHandle::new(difference.field, state)));
        let other_source = text(&source.source);
        let other = Box::new(FieldHandle::new(difference.field, state));
        Self {
            view: CDifference {
                key: &raw const *key,
                field: field.as_ptr(),
                kept_source: kept_source.as_ptr(),
                kept: kept
                    .as_ref()
                    .map_or(std::ptr::null(), |k| &raw const k.view),
                source: other_source.as_ptr(),
                other: &raw const other.view,
            },
            _key: key,
            _field: field,
            _kept_source: kept_source,
            _kept: kept,
            _source: other_source,
            _other: other,
        }
    }
}

/// A loaded view. It never changes, and access does no I/O.
pub struct ViewHandle {
    authority: CString,
    observations: Vec<ObservationHandle>,
    differences: Vec<DifferenceHandle>,
    /// The view itself, for a call that compares with it, such as an adoption.
    view: bigip_control::View,
}

impl ViewHandle {
    fn new(view: &bigip_control::View) -> Self {
        Self {
            differences: view
                .differences()
                .iter()
                .flat_map(|d| {
                    d.others
                        .iter()
                        .map(move |(source, state)| DifferenceHandle::new(d, source, state))
                })
                .collect(),
            authority: text(view.authority()),
            observations: view
                .observations()
                .values()
                .map(ObservationHandle::new)
                .collect(),
            view: view.clone(),
        }
    }
}

/// Frees a view and everything that it lent. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_free(_: Option<Box<ViewHandle>>) {}

/// The authority of a view.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_authority(view: Option<&ViewHandle>) -> *const c_char {
    borrowed(view.map(|v| &v.authority))
}

/// The number of objects.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_count(view: Option<&ViewHandle>) -> usize {
    view.map_or(0, |v| v.observations.len())
}

/// An object by index, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_at(
    view: Option<&ViewHandle>,
    index: usize,
) -> Option<&ObservationHandle> {
    view.and_then(|v| v.observations.get(index))
}

/// The object of a key, or NULL if the view does not have it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_get<'a>(
    view: Option<&'a ViewHandle>,
    key: Option<&KeyHandle>,
) -> Option<&'a ObservationHandle> {
    let (view, key) = (view?, key?);
    view.observations.iter().find(|o| o.key.key == key.key)
}

/// The number of fields that two drivers give with different values: one
/// for each other driver of each field.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_difference_count(view: Option<&ViewHandle>) -> usize {
    view.map_or(0, |v| v.differences.len())
}

/// A difference by index, lent until the view is freed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_difference_at(
    view: Option<&ViewHandle>,
    index: usize,
) -> Option<&CDifference> {
    view.and_then(|v| v.differences.get(index)).map(|d| &d.view)
}

/// The driver that gave a field: the source of the observation, or another
/// driver of the device when the first does not give the field.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_observation_field_source(
    observation: Option<&ObservationHandle>,
    name: *const c_char,
) -> *const c_char {
    let Some(observation) = observation else {
        return std::ptr::null();
    };
    // SAFETY: the caller promises a readable string.
    let Ok(name) = (unsafe { text_in(name, "name") }) else {
        return std::ptr::null();
    };
    observation
        .sources
        .iter()
        .find(|(field, _)| field == name)
        .map_or(observation.source.as_ptr(), |(_, source)| source.as_ptr())
}

/// The key of an observation.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_key(
    observation: Option<&ObservationHandle>,
) -> Option<&KeyHandle> {
    observation.map(|o| &o.key)
}

/// The source of the facts, such as `rest`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_source(
    observation: Option<&ObservationHandle>,
) -> *const c_char {
    borrowed(observation.map(|o| &o.source))
}

/// 1 when the object exists, 0 when a read proved that it does not, and -1
/// when no source can tell.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_presence(observation: Option<&ObservationHandle>) -> i32 {
    match observation {
        Some(o) if o.present => 1,
        Some(o) if o.absent => 0,
        _ => -1,
    }
}

/// The revision of the object, if the source gives one.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_revision(
    observation: Option<&ObservationHandle>,
    revision: Out<'_, u64>,
) -> bool {
    let (Some(r), Some(out)) = (observation.and_then(|o| o.revision), revision) else {
        return false;
    };
    out.write(r);
    true
}

/// The number of fields.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_field_count(observation: Option<&ObservationHandle>) -> usize {
    observation.map_or(0, |o| o.fields.len())
}

/// A field by index, in name order, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_field_at(
    observation: Option<&ObservationHandle>,
    index: usize,
) -> Option<&CField> {
    observation
        .and_then(|o| o.fields.get(index))
        .map(|f| &f.view)
}

/// A field by its catalogue name, or NULL if the source did not give it.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_observation_field(
    observation: Option<&ObservationHandle>,
    name: *const c_char,
) -> Option<&CField> {
    // SAFETY: the caller promises a readable string.
    let name = unsafe { text_in(name, "name") }.ok()?;
    observation?
        .fields
        .iter()
        .find(|f| f.name.to_bytes() == name.as_bytes())
        .map(|f| &f.view)
}

/// The number of parts, such as the members of a pool.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_part_count(observation: Option<&ObservationHandle>) -> usize {
    observation.map_or(0, |o| o.parts.len())
}

/// A part by index, in name order, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_part_at(
    observation: Option<&ObservationHandle>,
    index: usize,
) -> Option<&ObservationHandle> {
    observation.and_then(|o| o.parts.get(index)).map(|(_, p)| p)
}

/// The name of a part by index, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_observation_part_name(
    observation: Option<&ObservationHandle>,
    index: usize,
) -> *const c_char {
    borrowed(observation.and_then(|o| o.parts.get(index)).map(|(n, _)| n))
}

// Transactions.

/// The draft of a transaction, and its run from admission. The draft is
/// locked only while it changes, so the run answers during a wait.
struct Draft {
    tx: Mutex<blocking::Transaction>,
    run: Mutex<Option<blocking::Run>>,
}

/// A transaction: a draft bound to a device and its journal.
pub struct TransactionHandle {
    draft: Arc<Draft>,
    request_id: CString,
}

impl TransactionHandle {
    fn new(tx: blocking::Transaction) -> Self {
        Self {
            request_id: text(tx.request_id()),
            draft: Arc::new(Draft {
                run: Mutex::new(tx.run().cloned()),
                tx: Mutex::new(tx),
            }),
        }
    }
}

/// A transaction has one owner: a second concurrent user gets
/// `bigip.transaction.busy`.
fn draft(draft: &Draft) -> Outcome<MutexGuard<'_, blocking::Transaction>> {
    match draft.tx.try_lock() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => Err(Problem::new(
            Class::Conflict,
            "bigip.transaction.busy",
            "another call uses this transaction: a transaction has one owner",
        )
        .into()),
    }
}

fn submit(tx: &Draft, call: &Call) -> Outcome<blocking::Run> {
    let run = draft(tx)?.submit(call)?;
    *tx.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(run.clone());
    Ok(run)
}

fn run_of(tx: &Draft) -> Option<blocking::Run> {
    tx.run
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn edit(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
    work: impl FnOnce(&mut blocking::Transaction) -> Outcome<()>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        work(&mut *draft(&tx.draft)?)
    })
}

/// A transaction on the device. `request_id` can be NULL. No I/O.
///
/// # Safety
/// A non-null request ID is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_transaction(
    device: Option<&DeviceHandle>,
    request_id: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        let request_id = if request_id.is_null() {
            None
        } else {
            // SAFETY: a non-null ID is readable.
            Some(unsafe { text_in(request_id, "request ID") }?)
        };
        Ok(TransactionHandle::new(
            device.device.transaction(request_id),
        ))
    })
}

/// What an adoption or a relinquishment records, and the limit of its wait.
#[repr(C)]
pub struct AdoptionOptions {
    owner: *const c_char,
    managed: *const *const c_char,
    managed_count: usize,
    actor: *const c_char,
    approval: *const c_char,
    expected: Option<&'static ViewHandle>,
    call: Option<&'static CallHandle>,
}

/// # Safety
/// The texts of the options are readable.
unsafe fn adoption_in(options: Option<&AdoptionOptions>) -> Outcome<bigip_control::Adoption> {
    let options = options.ok_or_else(|| invalid("missing adoption"))?;
    let text_or_empty = |value: *const c_char, what: &str| -> Outcome<String> {
        if value.is_null() {
            Ok(String::new())
        } else {
            // SAFETY: a non-null text is readable.
            Ok(unsafe { text_in(value, what) }?.to_owned())
        }
    };
    Ok(bigip_control::Adoption {
        owner: text_or_empty(options.owner, "owner")?,
        // SAFETY: the caller promises readable texts.
        managed: unsafe { texts_in(options.managed, options.managed_count) }?,
        actor: text_or_empty(options.actor, "actor")?,
        approval: text_or_empty(options.approval, "approval")?,
    })
}

/// # Safety
/// The keys are `count` readable handles.
unsafe fn keys_in(keys: *const Option<&KeyHandle>, count: usize) -> Outcome<Vec<ObjectRef>> {
    // SAFETY: the caller promises it.
    unsafe { array(keys, count, "invalid keys") }
        .map_err(|e| invalid(e.to_string()))?
        .iter()
        .map(|k| key_of(*k).cloned())
        .collect()
}

/// The claims of a call: one for each key, or none.
pub struct ClaimsHandle(Vec<Option<ClaimHandle>>);

/// One ownership claim, as C reads it.
pub struct ClaimHandle {
    authority: CString,
    key: KeyHandle,
    owner: CString,
    managed: Vec<CString>,
    revision: Option<u64>,
    digest: CString,
    actor: CString,
    approval: CString,
    at: u64,
}

impl ClaimHandle {
    fn new(claim: &bigip_control::journal::Claim) -> Outcome<Self> {
        let key = claim
            .object()
            .ok_or_else(|| invalid("a claim has a key that does not parse"))?;
        Ok(Self {
            authority: text(&claim.authority),
            key: KeyHandle::new(key),
            owner: text(&claim.owner),
            managed: claim.managed.iter().map(|m| text(m)).collect(),
            revision: claim.revision,
            digest: text(&claim.digest),
            actor: text(&claim.actor),
            approval: text(&claim.approval),
            at: claim.at,
        })
    }
}

fn claims_out(
    claims: impl IntoIterator<Item = Option<bigip_control::journal::Claim>>,
) -> Outcome<ClaimsHandle> {
    claims
        .into_iter()
        .map(|c| c.as_ref().map(ClaimHandle::new).transpose())
        .collect::<Outcome<_>>()
        .map(ClaimsHandle)
}

/// Records ownership claims of existing objects, with no change to their
/// fields: the live revision, the managed fields, the actor and the approval.
/// With `expected`, each object must be as that view read it. All claims are
/// written, or none.
///
/// # Safety
/// The keys are `key_count` readable handles, and the texts of the options
/// are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_adopt(
    device: Option<&DeviceHandle>,
    keys: *const Option<&KeyHandle>,
    key_count: usize,
    options: Option<&AdoptionOptions>,
    out: Out<'_, Option<Box<ClaimsHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable input.
        let (keys, adoption) = unsafe { (keys_in(keys, key_count)?, adoption_in(options)?) };
        let expected = options.and_then(|o| o.expected).map(|v| v.view.clone());
        let call = options.and_then(|o| o.call);
        let device = device.device.clone();
        let claims = wait(
            call,
            || None,
            move |call| device.adopt(call, &keys, &adoption, expected.as_ref()),
        )?;
        claims_out(claims.into_iter().map(Some))
    })
}

/// The ownership claim of each key, or none. Reads the journal only.
///
/// # Safety
/// The keys are `key_count` readable handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_claims(
    device: Option<&DeviceHandle>,
    keys: *const Option<&KeyHandle>,
    key_count: usize,
    out: Out<'_, Option<Box<ClaimsHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable keys.
        let keys = unsafe { keys_in(keys, key_count) }?;
        claims_out(device.device.claims(&keys)?)
    })
}

/// Ends the management of objects by their owner, and leaves the objects in
/// place. Refused while a run that is not final changes one. The managed
/// fields and the expected view of the options are not used.
///
/// # Safety
/// The keys are `key_count` readable handles, and the texts of the options
/// are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_relinquish(
    device: Option<&DeviceHandle>,
    keys: *const Option<&KeyHandle>,
    key_count: usize,
    options: Option<&AdoptionOptions>,
    out: Out<'_, Option<Box<ClaimsHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises readable input.
        let (keys, mut adoption) = unsafe { (keys_in(keys, key_count)?, adoption_in(options)?) };
        adoption.managed.clear();
        claims_out(
            device
                .device
                .relinquish(&keys, &adoption)?
                .into_iter()
                .map(Some),
        )
    })
}

/// Frees claims. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claims_free(_: Option<Box<ClaimsHandle>>) {}

/// The number of entries: one for each key.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claims_count(claims: Option<&ClaimsHandle>) -> usize {
    claims.map_or(0, |c| c.0.len())
}

/// The claim of an entry, or NULL when its object has none.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claims_at(
    claims: Option<&ClaimsHandle>,
    index: usize,
) -> Option<&ClaimHandle> {
    claims.and_then(|c| c.0.get(index)).and_then(Option::as_ref)
}

/// The authority of a claim.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_authority(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.authority))
}

/// The key of the object, lent until the claims are freed.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_key(claim: Option<&ClaimHandle>) -> Option<&KeyHandle> {
    claim.map(|c| &c.key)
}

/// The owner.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_owner(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.owner))
}

/// The number of managed fields. None is the full object.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_managed_count(claim: Option<&ClaimHandle>) -> usize {
    claim.map_or(0, |c| c.managed.len())
}

/// A managed field by index, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_managed_at(
    claim: Option<&ClaimHandle>,
    index: usize,
) -> *const c_char {
    borrowed(claim.and_then(|c| c.managed.get(index)))
}

/// The revision of the object when the owner adopted it. False when the
/// source gave none.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_revision(
    claim: Option<&ClaimHandle>,
    revision: Out<'_, u64>,
) -> bool {
    let (Some(r), Some(out)) = (claim.and_then(|c| c.revision), revision) else {
        return false;
    };
    out.write(r);
    true
}

/// The digest of the object when the owner adopted it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_digest(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.digest))
}

/// Who adopted it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_actor(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.actor))
}

/// The approval of the adoption.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_approval(claim: Option<&ClaimHandle>) -> *const c_char {
    borrowed(claim.map(|c| &c.approval))
}

/// Seconds since 1970 of the adoption.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_claim_at(claim: Option<&ClaimHandle>) -> u64 {
    claim.map_or(0, |c| c.at)
}

/// Sets when the run audits a commit: `on-recovery`, the default, or
/// `always`, which also audits a commit with no failure. No I/O.
///
/// # Safety
/// The policy is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set_audit(
    tx: Option<&TransactionHandle>,
    policy: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable string.
        let name = unsafe { text_in(policy, "audit policy") }?;
        let policy = bigip_control::AuditPolicy::parse(name)
            .ok_or_else(|| invalid(format!("no audit policy {name}: on-recovery or always")))?;
        tx.set_audit(policy);
        Ok(())
    })
}

/// Changes objects for an owner. A claim of another owner is a blocker of
/// the preview; without an owner, a transaction changes only unclaimed
/// objects. No I/O.
///
/// # Safety
/// The owner is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set_owner(
    tx: Option<&TransactionHandle>,
    owner: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable string.
        let owner = unsafe { text_in(owner, "owner") }?;
        tx.set_owner(owner);
        Ok(())
    })
}

/// A transaction from the stored form of a preview. Qualify reads again.
///
/// # Safety
/// The stored form is a readable C string of JSON.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_device_restore(
    device: Option<&DeviceHandle>,
    stored: *const c_char,
    out: Out<'_, Option<Box<TransactionHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing device"))?;
        // SAFETY: the caller promises a readable string.
        let stored = unsafe { text_in(stored, "stored preview") }?;
        let stored: Json =
            serde_json::from_str(stored).map_err(|e| invalid(format!("stored preview: {e}")))?;
        Ok(TransactionHandle::new(device.device.restore(&stored)?))
    })
}

/// Frees a transaction. A draft without a submit is discarded; a run that
/// was submitted continues. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_free(_: Option<Box<TransactionHandle>>) {}

/// The request ID.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_request_id(tx: Option<&TransactionHandle>) -> *const c_char {
    borrowed(tx.map(|t| &t.request_id))
}

/// # Safety
/// The path has `count` readable texts.
unsafe fn path_in(path: *const *const c_char, count: usize) -> Outcome<Vec<String>> {
    // SAFETY: the caller promises it.
    let path = unsafe { texts_in(path, count) }?;
    if path.is_empty() {
        return Err(invalid("a path has at least one field"));
    }
    Ok(path)
}

fn key_of(key: Option<&KeyHandle>) -> Outcome<&ObjectRef> {
    key.map(|k| &k.key).ok_or_else(|| invalid("missing key"))
}

/// Sets a field. A null is not a value: give the field back its default with
/// `bigip_transaction_clear()`.
///
/// # Safety
/// The path has `path_count` readable texts, and the value is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_set(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    value: Option<&CValue>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let (path, value) = unsafe {
            (
                path_in(path, path_count)?,
                value_in(value.ok_or_else(|| invalid("missing value"))?)?,
            )
        };
        let value =
            value.ok_or_else(|| invalid("a null is not a value: use bigip_transaction_clear"))?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.set(key_of(key)?, &path, value);
        Ok(())
    })
}

/// Gives a field back its default.
///
/// # Safety
/// The path has `path_count` readable texts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_clear(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable path.
        let path = unsafe { path_in(path, path_count) }?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.clear(key_of(key)?, &path);
        Ok(())
    })
}

/// A value that is known only after another resource applies. Qualify
/// refuses until a later edit gives the value.
///
/// # Safety
/// The path has `path_count` readable texts, and the source is readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_pending(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    source: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let (path, source) = unsafe { (path_in(path, path_count)?, text_in(source, "source")?) };
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.pending(key_of(key)?, &path, source);
        Ok(())
    })
}

/// A field with its value, for an add and a converge. A non-null `pending`
/// is a value that another resource gives later; then `value` is not read.
#[repr(C)]
pub struct CFieldValue {
    name: *const c_char,
    value: CValue,
    pending: *const c_char,
}

/// # Safety
/// The array has `count` readable fields.
unsafe fn fields_in<'a>(fields: *const CFieldValue, count: usize) -> Outcome<&'a [CFieldValue]> {
    // SAFETY: the caller promises it.
    unsafe { array(fields, count, "invalid fields") }.map_err(|e| invalid(e.to_string()))
}

/// Creates an object with these fields.
///
/// # Safety
/// The array has `field_count` readable fields.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_add(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    fields: *const CFieldValue,
    field_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        let mut values = Vec::new();
        // SAFETY: the caller promises readable fields.
        for field in unsafe { fields_in(fields, field_count) }? {
            // SAFETY: as for the array.
            let (name, value) = unsafe { (text_in(field.name, "name")?, value_in(&field.value)?) };
            let value = value.ok_or_else(|| invalid(format!("{name} has no value")))?;
            values.push((name.to_owned(), value));
        }
        tx.add(key_of(key)?, values);
        Ok(())
    })
}

/// Deletes an object.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_delete(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        tx.delete(key_of(key)?);
        Ok(())
    })
}

/// Sets how the change of an owner that traffic uses, a WAF policy or an
/// access profile, goes into effect: `copy` or `in-place`. With `in-place`
/// the store and the apply run before the switch, and the preview lists the
/// owner in its in-place list.
///
/// # Safety
/// The mode is a readable text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_activation(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    mode: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises a readable text.
        let text = unsafe { text_in(mode, "mode")? };
        let mode = bigip_control::Activation::parse(text)
            .ok_or_else(|| invalid(format!("no activation {text}: copy or in-place")))?;
        tx.activation(key_of(key)?, mode);
        Ok(())
    })
}

/// Makes each managed field have its desired value: a value, a null (NONE)
/// or a pending value. A managed field with no desired value is cleared, and
/// a field that is not managed does not change. NULL `managed` manages
/// exactly the fields given.
///
/// # Safety
/// The arrays have their counts of readable items.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_converge(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    fields: *const CFieldValue,
    field_count: usize,
    managed: *const *const c_char,
    managed_count: usize,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        let mut desired = Vec::new();
        // SAFETY: the caller promises readable fields.
        for field in unsafe { fields_in(fields, field_count) }? {
            // SAFETY: as for the array.
            let name = unsafe { text_in(field.name, "name") }?.to_owned();
            let value = if field.pending.is_null() {
                // SAFETY: as for the array.
                match unsafe { value_in(&field.value) }? {
                    Some(value) => Desired::Value(value),
                    None => Desired::Null,
                }
            } else {
                // SAFETY: a non-null source is readable.
                Desired::Pending(unsafe { text_in(field.pending, "source") }?.into())
            };
            desired.push((name, value));
        }
        let managed = if managed.is_null() {
            desired.iter().map(|(name, _)| name.clone()).collect()
        } else {
            // SAFETY: the caller promises readable names.
            unsafe { texts_in(managed, managed_count) }?
        };
        tx.converge(key_of(key)?, desired, managed);
        Ok(())
    })
}

/// Sets a field for a secret to a token. The value exists only in the
/// driver, which gets it from the resolver of the providers.
///
/// # Safety
/// The path has `path_count` readable texts, and the token and its texts
/// are readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_transaction_secret(
    tx: Option<&TransactionHandle>,
    key: Option<&KeyHandle>,
    path: *const *const c_char,
    path_count: usize,
    token: Option<&crate::secrets::TokenInput>,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        // SAFETY: the caller promises readable input.
        let path = unsafe { path_in(path, path_count) }?;
        // SAFETY: as for the path.
        let token: SecretToken = unsafe { token.ok_or_else(|| invalid("missing token"))?.token() }
            .map_err(|e| invalid(e.to_string()))?;
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        tx.secret(key_of(key)?, &path, token);
        Ok(())
    })
}

/// The stored form of the preview, as JSON with no secret. Free it with
/// `bigip_text_free()`. `bigip_device_restore()` qualifies it again.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_stored(
    tx: Option<&TransactionHandle>,
    out: Out<'_, *mut c_char>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut stored = None;
    let result = done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        stored = Some(text(&draft(&tx.draft)?.stored().to_string()));
        Ok(())
    });
    if let Some(out) = out {
        out.write(stored.map_or(ptr::null_mut(), CString::into_raw));
    }
    result
}

fn io<T: Send + 'static>(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    work: impl FnOnce(&Draft, &Call) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
    let shared = Arc::clone(&tx.draft);
    let waited = Arc::clone(&tx.draft);
    wait(
        call,
        move || run_of(&waited).map(|r| r.id().to_owned()),
        move |call| work(&shared, call),
    )
}

/// Reads the baseline of each object that the edits name.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_load(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || io(tx, call, |tx, call| draft(tx)?.load(call)))
}

/// The pure preview. It does no I/O.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_preview(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        Ok(PreviewHandle::new(&draft(&tx.draft)?.preview()))
    })
}

/// Every reason why the end result of the edits is not valid. Pure.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_check(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<Errors>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        let problems = draft(&tx.draft)?.check();
        Ok(Errors(
            problems
                .into_iter()
                .map(|p| ErrorHandle::from(&CoreError::from(p)))
                .collect(),
        ))
    })
}

/// Accepts the steps of the plan that have no inverse. Without this, submit
/// and commit refuse such a plan with `bigip.qualify.irreversible`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_accept_irreversible(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.accept_irreversible();
        Ok(())
    })
}

/// Accepts an ordered plan: a change that no single driver carries runs as
/// ordered groups, each in its own native transaction. Without this, submit
/// and commit refuse such a plan with `bigip.plan.ordered`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_accept_ordered(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.accept_ordered();
        Ok(())
    })
}

/// Refuses every step of the plan that has no inverse, also after an
/// accept, with `bigip.call.irreversible`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_forbid_irreversible(
    tx: Option<&TransactionHandle>,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let tx = tx.ok_or_else(|| invalid("missing transaction"))?;
        draft(&tx.draft)?.forbid_irreversible();
        Ok(())
    })
}

/// Reads the footprint again and checks it. No effect.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_qualify(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let preview = io(tx, call, |tx, call| draft(tx)?.qualify(call))?;
        Ok(PreviewHandle::new(&preview))
    })
}

/// Qualifies, admits with the request ID, and gives the run without a wait.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_submit(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || io(tx, call, submit).map(RunHandle::new))
}

/// Submits, then waits for the outcome. When the limit passes before the
/// admission, the request ends; after it, the run continues, and
/// `bigip_transaction_run()` gives its handle.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_commit(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        io(tx, call, |tx, call| submit(tx, call)?.outcome(&Call::new())).map(OutcomeHandle::new)
    })
}

/// Locks, runs each step before the switch, and stops before it. The
/// handle renews the locks until commit, stop, free or the hold limit.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_prepare(
    tx: Option<&TransactionHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<PreparedHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        io(tx, call, |tx, call| {
            let prepared = draft(tx)?.prepare(call)?;
            *tx.run.lock().unwrap_or_else(PoisonError::into_inner) = Some(prepared.run().clone());
            Ok(prepared)
        })
        .map(PreparedHandle::new)
    })
}

/// Sets how long a prepared transaction waits for the program before it
/// aborts, in seconds.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_set_hold_limit(
    tx: Option<&TransactionHandle>,
    seconds: u64,
    error: ErrorOut<'_>,
) -> u32 {
    edit(tx, error, |tx| {
        tx.set_hold_limit(std::time::Duration::from_secs(seconds));
        Ok(())
    })
}

/// A prepared transaction. Commit or stop uses it up.
pub struct PreparedHandle {
    prepared: Mutex<Option<blocking::Prepared>>,
    run: blocking::Run,
    preview: bigip_control::Preview,
}

impl PreparedHandle {
    fn new(prepared: blocking::Prepared) -> Self {
        Self {
            run: prepared.run().clone(),
            preview: prepared.preview().clone(),
            prepared: Mutex::new(Some(prepared)),
        }
    }

    fn take(&self) -> Outcome<blocking::Prepared> {
        self.prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| {
                Problem::new(
                    Class::Conflict,
                    "bigip.prepare.done",
                    "the prepared transaction was committed or stopped already",
                )
                .into()
            })
    }
}

/// Frees a prepared transaction. Without a commit or a stop, its locks
/// expire, and the hold limit aborts the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_free(_: Option<Box<PreparedHandle>>) {}

/// The run of a prepared transaction.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_run(
    prepared: Option<&PreparedHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
) -> bool {
    let run = prepared.map(|p| RunHandle::new(p.run.clone()));
    let found = run.is_some();
    if let Some(out) = out {
        out.write(run.map(Box::new));
    }
    found
}

/// The qualified preview that the run prepared.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_preview(
    prepared: Option<&PreparedHandle>,
    out: Out<'_, Option<Box<PreviewHandle>>>,
) -> bool {
    let preview = prepared.map(|p| PreviewHandle::new(&p.preview));
    let found = preview.is_some();
    if let Some(out) = out {
        out.write(preview.map(Box::new));
    }
    found
}

/// Sends the switch, then waits for the outcome. The limit ends the wait,
/// never the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_commit(
    prepared: Option<&PreparedHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let prepared = prepared.ok_or_else(|| invalid("missing prepared transaction"))?;
        let id = prepared.run.id().to_owned();
        let taken = prepared.take()?;
        wait(call, move || Some(id), move |_| taken.commit(&Call::new())).map(OutcomeHandle::new)
    })
}

/// Aborts before the switch and gives up the locks.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_prepared_stop(
    prepared: Option<&PreparedHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatusHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let prepared = prepared.ok_or_else(|| invalid("missing prepared transaction"))?;
        let taken = prepared.take()?;
        let status = wait(call, || None, move |_| taken.stop())?;
        Ok(RunStatusHandle::new(&status))
    })
}

/// The run, from admission. Returns false before it.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_transaction_run(
    tx: Option<&TransactionHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
) -> bool {
    let run = tx.and_then(|t| run_of(&t.draft)).map(RunHandle::new);
    let found = run.is_some();
    if let Some(out) = out {
        out.write(run.map(Box::new));
    }
    found
}

/// A list of errors, such as the problems of a check.
pub struct Errors(Vec<ErrorHandle>);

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

// Previews.

/// One change of a preview, as C reads it.
#[repr(C)]
pub struct CChange {
    kind: *const c_char,
    name: *const c_char,
    path: *const *const c_char,
    path_count: usize,
    classification: *const c_char,
    before: CValue,
    operation: *const c_char,
    value: CValue,
}

struct ChangeHandle {
    view: CChange,
    _texts: Vec<CString>,
    _path: Vec<*const c_char>,
    _values: [OwnedValue; 2],
}

fn copy(value: &CValue) -> CValue {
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
    fn new(change: &Json) -> Self {
        let field = |name: &str| text(change[name].as_str().unwrap_or_default());
        let kind = text(change["key"]["kind"].as_str().unwrap_or_default());
        let name = text(change["key"]["name"].as_str().unwrap_or_default());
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
            kind: kind.as_ptr(),
            name: name.as_ptr(),
            path: path.as_ptr(),
            path_count: path.len(),
            classification: classification.as_ptr(),
            before: copy(&before.view),
            operation: operation.as_ptr(),
            value: copy(&value.view),
        };
        let mut texts = vec![kind, name, classification, operation];
        texts.extend(path_texts);
        Self {
            view,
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
    groups: Vec<(CString, Vec<KeyHandle>)>,
}

impl PreviewHandle {
    fn new(preview: &bigip_control::Preview) -> Self {
        let json = preview.to_json();
        Self {
            digest: text(&preview.digest()),
            ready: preview.is_ready(),
            changes: json["differences"]
                .as_array()
                .map_or_else(Vec::new, |c| c.iter().map(ChangeHandle::new).collect()),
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

// Runs and outcomes.

/// A durable run.
pub struct RunHandle {
    run: blocking::Run,
    id: CString,
}

impl RunHandle {
    fn new(run: blocking::Run) -> Self {
        Self {
            id: text(run.id()),
            run,
        }
    }
}

/// The status of a run, from the journal.
pub struct RunStatusHandle {
    id: CString,
    state: CString,
    attempts: u32,
}

impl RunStatusHandle {
    fn new(status: &blocking::RunStatus) -> Self {
        Self {
            id: text(&status.id),
            state: text(&status.state),
            attempts: u32::try_from(status.attempts).unwrap_or(u32::MAX),
        }
    }
}

/// Frees a run. The run continues. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_free(_: Option<Box<RunHandle>>) {}

/// The run ID. `bigip_adaptor_run()` finds it from another process.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_id(run: Option<&RunHandle>) -> *const c_char {
    borrowed(run.map(|r| &r.id))
}

/// The status. It reads only the journal.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_of(
    run: Option<&RunHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatusHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        let status = wait(call, || None, move |_| run.status())?;
        Ok(RunStatusHandle::new(&status))
    })
}

/// Continues the run until it has an outcome or is in doubt. The limit ends
/// the wait, never the run.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_outcome(
    run: Option<&RunHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        let id = run.id().to_owned();
        wait(call, move || Some(id), move |_| run.outcome(&Call::new())).map(OutcomeHandle::new)
    })
}

/// Asks the core to stop the run at the next safe point.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_stop(
    run: Option<&RunHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RunStatusHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let run = run.ok_or_else(|| invalid("missing run"))?.run.clone();
        let status = wait(call, || None, move |_| run.stop())?;
        Ok(RunStatusHandle::new(&status))
    })
}

/// The run ID of a status.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_id(status: Option<&RunStatusHandle>) -> *const c_char {
    borrowed(status.map(|s| &s.id))
}

/// The state, such as `admitted`, `committed` or `in-doubt`.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_state(status: Option<&RunStatusHandle>) -> *const c_char {
    borrowed(status.map(|s| &s.state))
}

/// The number of attempts.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_attempts(status: Option<&RunStatusHandle>) -> u32 {
    status.map_or(0, |s| s.attempts)
}

/// Frees a status. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_run_status_free(_: Option<Box<RunStatusHandle>>) {}

/// The outcome of a run.
pub struct OutcomeHandle {
    outcome: Mutex<blocking::CommitOutcome>,
    attempt: Option<CString>,
    audit: Option<CString>,
}

impl OutcomeHandle {
    fn new(outcome: blocking::CommitOutcome) -> Self {
        Self {
            attempt: outcome.attempt().map(text),
            audit: outcome.audit().map(|a| text(&a.to_string())),
            outcome: Mutex::new(outcome),
        }
    }

    fn outcome(&self) -> MutexGuard<'_, blocking::CommitOutcome> {
        self.outcome.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Frees an outcome. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_free(_: Option<Box<OutcomeHandle>>) {}

/// The audit of the commit as JSON, or null when the run has none. The
/// outcome owns the text.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_audit(outcome: Option<&OutcomeHandle>) -> *const c_char {
    borrowed(outcome.and_then(|o| o.audit.as_ref()))
}

/// True when the run committed. False when the device already had the
/// values, so the run owns nothing.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_committed(outcome: Option<&OutcomeHandle>) -> bool {
    outcome.is_some_and(|o| o.outcome().is_committed())
}

/// The attempt that committed, or NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_attempt(outcome: Option<&OutcomeHandle>) -> *const c_char {
    borrowed(outcome.and_then(|o| o.attempt.as_ref()))
}

/// The run of the outcome.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_run(
    outcome: Option<&OutcomeHandle>,
    out: Out<'_, Option<Box<RunHandle>>>,
) -> bool {
    let run = outcome.map(|o| RunHandle::new(o.outcome().run().clone()));
    let found = run.is_some();
    if let Some(out) = out {
        out.write(run.map(Box::new));
    }
    found
}

/// Accepts the steps of the revert that have no inverse. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_accept_irreversible(outcome: Option<&OutcomeHandle>) {
    if let Some(outcome) = outcome {
        outcome.outcome().accept_irreversible();
    }
}

/// Accepts a revert that runs as ordered groups. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_accept_ordered(outcome: Option<&OutcomeHandle>) {
    if let Some(outcome) = outcome {
        outcome.outcome().accept_ordered();
    }
}

/// Refuses every step of the revert that has no inverse, also after an
/// accept. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_forbid_irreversible(outcome: Option<&OutcomeHandle>) {
    if let Some(outcome) = outcome {
        outcome.outcome().forbid_irreversible();
    }
}

/// A new transaction that restores the values before the run, and its
/// outcome.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_outcome_revert(
    outcome: Option<&OutcomeHandle>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<OutcomeHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let outcome = outcome
            .ok_or_else(|| invalid("missing outcome"))?
            .outcome()
            .clone();
        wait(call, || None, move |_| outcome.revert(&Call::new())).map(OutcomeHandle::new)
    })
}

// The fixture device, for tests.

/// A device in memory, for tests.
pub struct FixtureDevice(bigip_transport_fixture::Device);

/// A member of a pool of the fixture.
#[repr(C)]
pub struct FixtureMember {
    name: *const c_char,
    ratio: i64,
}

/// A fixture device with one pool and its members.
///
/// # Safety
/// The pool and each member name are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_pool(
    pool: *const c_char,
    members: *const FixtureMember,
    member_count: usize,
    out: Out<'_, Option<Box<FixtureDevice>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        // SAFETY: the caller promises readable input.
        let (pool, members) = unsafe {
            (
                text_in(pool, "pool")?,
                array(members, member_count, "invalid members")
                    .map_err(|e| invalid(e.to_string()))?,
            )
        };
        let members = members
            .iter()
            // SAFETY: each name is readable.
            .map(|m| Ok((unsafe { text_in(m.name, "member") }?, m.ratio)))
            .collect::<Outcome<Vec<_>>>()?;
        Ok(FixtureDevice(bigip_transport_fixture::Device::with_pool(
            pool, &members,
        )))
    })
}

/// A copy of the fixture that verifies its transport, so it carries secrets.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_verified(
    device: Option<&FixtureDevice>,
) -> Option<Box<FixtureDevice>> {
    device.map(|d| Box::new(FixtureDevice(d.0.clone().verified())))
}

/// Adds an HTTP monitor.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_add_monitor(
    device: Option<&FixtureDevice>,
    name: *const c_char,
    interval: i64,
) -> bool {
    // SAFETY: the caller promises a readable string.
    let (Some(device), Ok(name)) = (device, unsafe { text_in(name, "name") }) else {
        return false;
    };
    device.0.add_monitor(name, interval);
    true
}

/// Adds an access profile, applied, with a policy of two items: `<profile>_ent`
/// with the caption `Start`, and `<profile>_end` with `Allow`. A change of an
/// item is an apply cycle, so with another change it makes a switch.
///
/// # Safety
/// The profile is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_add_portal(
    device: Option<&FixtureDevice>,
    profile: *const c_char,
) -> bool {
    // SAFETY: the caller promises a readable string.
    let (Some(device), Ok(profile)) = (device, unsafe { text_in(profile, "profile") }) else {
        return false;
    };
    let (entry, end) = (format!("{profile}_ent"), format!("{profile}_end"));
    device.0.add_access_profile(profile, 1);
    device.0.add_access_policy(
        profile,
        &format!("{profile}_ap"),
        &[(&entry, "Start"), (&end, "Allow")],
    );
    true
}

/// Adds a virtual server that uses the profile, so traffic uses it.
///
/// # Safety
/// Both are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_serve(
    device: Option<&FixtureDevice>,
    virtual_server: *const c_char,
    profile: *const c_char,
) -> bool {
    // SAFETY: the caller promises readable strings.
    let texts = unsafe {
        (
            text_in(virtual_server, "virtual"),
            text_in(profile, "profile"),
        )
    };
    let (Some(device), (Ok(virtual_server), Ok(profile))) = (device, texts) else {
        return false;
    };
    device
        .0
        .add_virtual(virtual_server, &["/Common/http", profile]);
    true
}

/// The number of profiles of a virtual server.
///
/// # Safety
/// The name is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_virtual_profiles(
    device: Option<&FixtureDevice>,
    virtual_server: *const c_char,
) -> usize {
    // SAFETY: the caller promises a readable string.
    let (Some(device), Ok(name)) = (device, unsafe { text_in(virtual_server, "virtual") }) else {
        return 0;
    };
    device.0.virtual_profiles(name).len()
}

/// The number of lock and token data groups on the device.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_locks(device: Option<&FixtureDevice>) -> usize {
    device.map_or(0, |d| {
        d.0.state()
            .data_groups
            .keys()
            .filter(|n| n.contains("bigip_lock_") || n.contains("bigip_held_"))
            .count()
    })
}

/// The ratio of a member, or false if it has none.
///
/// # Safety
/// The pool and the member are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_ratio(
    device: Option<&FixtureDevice>,
    pool: *const c_char,
    member: *const c_char,
    ratio: Out<'_, i64>,
) -> bool {
    // SAFETY: the caller promises readable strings.
    let (Ok(pool), Ok(member)) = (unsafe { (text_in(pool, "pool"), text_in(member, "member")) })
    else {
        return false;
    };
    let (Some(value), Some(out)) = (device.and_then(|d| d.0.ratio(pool, member)), ratio) else {
        return false;
    };
    out.write(value);
    true
}

/// True once a monitor has a password. The fixture never gives it back.
///
/// # Safety
/// The monitor is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_has_password(
    device: Option<&FixtureDevice>,
    monitor: *const c_char,
) -> bool {
    // SAFETY: the caller promises a readable string.
    let (Some(device), Ok(monitor)) = (device, unsafe { text_in(monitor, "monitor") }) else {
        return false;
    };
    device
        .0
        .state()
        .monitors
        .get(monitor)
        .is_some_and(|m| m.password.is_some())
}

/// The number of commits that the device applied.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_commits(device: Option<&FixtureDevice>) -> u32 {
    device.map_or(0, |d| d.0.state().commits)
}

/// The number of requests that changed the device: each that is not a GET.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_writes(device: Option<&FixtureDevice>) -> usize {
    device.map_or(0, |d| {
        d.0.state().log.iter().filter(|(m, _)| m != "GET").count()
    })
}

/// Answers one request, as a driver of the program sends it, so a test
/// driver can give the fixture its requests.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_answer(
    device: Option<&FixtureDevice>,
    message: Option<&MessageView>,
    answer: Option<&mut Answer>,
) -> bool {
    let (Some(device), Some(message), Some(answer)) = (device, message, answer) else {
        return false;
    };
    // SAFETY: the library lends the message for this call.
    let Ok(request) = (unsafe { request_of(message) }) else {
        return false;
    };
    match device.0.exchange(&Call::new(), &request) {
        Ok(reply) => answer_with(answer, &reply),
        Err(_) => false,
    }
}

/// Sends one request to the fixture and gives its reply as a response, so a
/// test driver can forward a request and return the reply as its own. Free
/// it with `bigip_rest_response_free()`.
///
/// # Safety
/// The message is readable, as the library lends it to a driver function.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_fixture_device_exchange(
    device: Option<&FixtureDevice>,
    message: Option<&MessageView>,
    out: Out<'_, Option<Box<crate::rest::RestResponse>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        let device = device.ok_or_else(|| invalid("missing fixture"))?;
        let message = message.ok_or_else(|| invalid("missing request"))?;
        // SAFETY: the caller promises a readable message.
        let request = unsafe { request_of(message) }.map_err(|e| invalid(e.to_string()))?;
        let reply = device.0.exchange(&Call::new(), &request)?;
        crate::rest::RestResponse::of(&reply).map_err(|e| invalid(e.to_string()))
    })
}

/// Frees a fixture. NULL is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_fixture_device_free(_: Option<Box<FixtureDevice>>) {}

// The interface of the generated classes.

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
    use bigip_control_generator::{Form, module_name};
    let kinds: Vec<Json> = module
        .kinds
        .iter()
        .map(|kind| {
            let fields: Vec<Json> = kind
                .fields
                .iter()
                .filter_map(|field| {
                    let part = if field.form == Form::Parts {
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
                    Some(serde_json::json!({
                        "name": field.name(language),
                        "id": &*field.id,
                        "form": field.form.as_str(),
                        "editable": field.editable(),
                        "clear": field.clear_name(language),
                        "doc": field.doc(),
                        "part": part,
                    }))
                })
                .collect();
            serde_json::json!({
                "class": kind.class(language),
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

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The native half of the Tcl extension. `bigip.c` is its only caller, so no item
//! is public.

use std::{ffi::c_void, panic::catch_unwind, slice, str};

use bigip_control_protocol::{
    Code, Failure, MAX_REQUEST_BYTES, invoke_bytes, invoke_value, invoke_value_over,
};
use serde_json::{Map, Number, Value};

mod driver;

// The C files of the adaptor command call the C ABI of control.h, so its symbols are in this archive.
use bigip_control_c as _;

use driver::{Command, SendFunction};

const NULL: u32 = 0;
const TEXT: u32 = 1;
const NUMBER: u32 = 2;
const FALSE: u32 = 3;
const TRUE: u32 = 4;
const LIST: u32 = 5;
const DICT: u32 = 6;
const JSON: u32 = 7;
const BYTES: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy)]
struct Token {
    kind: u32,
    start: usize,
    len: usize,
}

#[repr(C)]
struct View {
    tokens: *const Token,
    count: usize,
    bytes: *const u8,
    size: usize,
}

#[repr(C)]
struct Response {
    view: View,
    failed: bool,
}

#[derive(Default)]
struct Reply {
    tokens: Vec<Token>,
    bytes: Vec<u8>,
    failed: bool,
}

impl Reply {
    fn push(&mut self, kind: u32, len: usize) {
        self.tokens.push(Token {
            kind,
            start: 0,
            len,
        });
    }

    fn data(&mut self, kind: u32, value: &[u8]) {
        self.tokens.push(Token {
            kind,
            start: self.bytes.len(),
            len: value.len(),
        });
        self.bytes.extend_from_slice(value);
    }

    fn text(&mut self, kind: u32, value: &str) {
        self.data(kind, value.as_bytes());
    }

    /// The view borrows from this reply.
    fn view(&self) -> View {
        View {
            tokens: self.tokens.as_ptr(),
            count: self.tokens.len(),
            bytes: self.bytes.as_ptr(),
            size: self.bytes.len(),
        }
    }

    fn encode(&mut self, value: &Value) {
        match value {
            Value::Null => self.push(NULL, 0),
            Value::Bool(value) => self.push(if *value { TRUE } else { FALSE }, 0),
            Value::Number(value) => self.text(NUMBER, &value.to_string()),
            Value::String(value) => self.text(TEXT, value),
            Value::Array(values) => {
                self.push(LIST, values.len());
                for value in values {
                    self.encode(value);
                }
            }
            Value::Object(entries) => {
                self.push(DICT, entries.len());
                for (key, value) in entries {
                    self.text(TEXT, key);
                    self.encode(value);
                }
            }
        }
    }

    fn from_result(result: Result<Value, Failure>) -> Self {
        let mut reply = Self::default();
        match result {
            Ok(value) => reply.encode(&value),
            Err(error) => {
                reply.failed = true;
                reply.push(LIST, 2 + usize::from(error.detail.is_some()));
                reply.text(TEXT, error.taxonomy_code());
                reply.text(TEXT, &error.message);
                if let Some(detail) = &error.detail {
                    reply.encode(detail);
                }
            }
        }
        reply
    }
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure::new(Code::InvalidRequest, message)
}

fn data(token: Token, bytes: &[u8]) -> Result<&[u8], Failure> {
    let end = token
        .start
        .checked_add(token.len)
        .ok_or_else(|| invalid("invalid string length"))?;
    bytes
        .get(token.start..end)
        .ok_or_else(|| invalid("invalid string range"))
}

fn text(token: Token, bytes: &[u8]) -> Result<&str, Failure> {
    str::from_utf8(data(token, bytes)?).map_err(|error| invalid(error.to_string()))
}

fn take(tokens: &mut slice::Iter<'_, Token>) -> Result<Token, Failure> {
    tokens
        .next()
        .copied()
        .ok_or_else(|| invalid("incomplete typed value"))
}

fn decode(
    tokens: &mut slice::Iter<'_, Token>,
    bytes: &[u8],
    depth: usize,
) -> Result<Value, Failure> {
    if depth > 128 {
        return Err(invalid("typed values are limited to 128 levels"));
    }
    let token = take(tokens)?;
    match token.kind {
        NULL => Ok(Value::Null),
        TEXT => Ok(Value::String(text(token, bytes)?.into())),
        NUMBER => Ok(Value::Number(text(token, bytes)?.parse::<Number>()?)),
        FALSE | TRUE => Ok(Value::Bool(token.kind == TRUE)),
        JSON => Ok(serde_json::from_str(text(token, bytes)?)?),
        LIST => (0..token.len)
            .map(|_| decode(tokens, bytes, depth + 1))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        DICT => {
            let mut fields = Map::new();
            for _ in 0..token.len {
                let key = take(tokens)?;
                if key.kind != TEXT {
                    return Err(invalid("expected a dictionary key"));
                }
                let key = text(key, bytes)?.to_owned();
                let value = decode(tokens, bytes, depth + 1)?;
                fields.insert(key, value);
            }
            Ok(Value::Object(fields))
        }
        _ => Err(invalid("unknown native value type")),
    }
}

fn dispatch(
    operation: &[u8],
    tokens: &[Token],
    bytes: &[u8],
    raw: bool,
    driver: Option<Command>,
) -> Result<Value, Failure> {
    if raw {
        return Ok(Value::String(invoke_bytes(operation)?));
    }
    let mut tokens = tokens.iter();
    let input = decode(&mut tokens, bytes, 0)?;
    if tokens.len() != 0 {
        return Err(invalid("trailing typed values"));
    }
    let operation = str::from_utf8(operation).map_err(|error| invalid(error.to_string()))?;
    match driver {
        Some(driver) => invoke_value_over(operation, input, driver),
        None => invoke_value(operation, input),
    }
}

/// Returns a reply for each call, also for an error. The caller releases it with
/// `bigip_tcl_free`. With `send`, the operation uses a driver in Tcl, which gets a
/// secret only if it `verifies` the certificate of the appliance.
///
/// # Safety
/// Each non-null buffer must be aligned, and readable for its length. This thread
/// must be able to call `send` with the context until this function returns.
#[unsafe(no_mangle)]
unsafe extern "C" fn bigip_tcl_call(
    operation: *const u8,
    length: usize,
    input: View,
    raw: bool,
    send: Option<SendFunction>,
    context: *mut c_void,
    verifies: bool,
) -> *mut Reply {
    let result = catch_unwind(|| {
        if length > MAX_REQUEST_BYTES
            || input.size > MAX_REQUEST_BYTES
            || input.count > MAX_REQUEST_BYTES / size_of::<Token>()
        {
            return Err(Failure::new(
                Code::RequestTooLarge,
                "requests are limited to 16 MiB per input buffer",
            ));
        }
        // SAFETY: the caller passes a readable operation.
        let operation = unsafe { borrowed(operation, length) }?;
        // SAFETY: the caller passes `count` aligned tokens.
        let tokens = unsafe { borrowed(input.tokens, input.count) }?;
        // SAFETY: the caller passes `size` readable bytes.
        let bytes = unsafe { borrowed(input.bytes, input.size) }?;
        // SAFETY: the operation drops the driver before this function returns.
        let driver = send.map(|send| unsafe { Command::new(send, context, verifies) });
        dispatch(operation, tokens, bytes, raw, driver)
    })
    .unwrap_or_else(|_| {
        Err(Failure::new(
            Code::InternalError,
            "native BIG-IP operation failed",
        ))
    });
    Box::into_raw(Box::new(Reply::from_result(result)))
}

/// Accepts a null pointer only for an empty buffer.
///
/// # Safety
/// Non-null data must be aligned and have `len` values, which stay readable and
/// unchanged for `'a`. They must not be larger than `isize::MAX` bytes.
unsafe fn borrowed<'a, T>(data: *const T, len: usize) -> Result<&'a [T], Failure> {
    if len == 0 {
        return Ok(&[]);
    }
    if data.is_null() {
        return Err(invalid("missing input buffer"));
    }
    // SAFETY: the pointer is not null, and the caller promises the rest.
    Ok(unsafe { slice::from_raw_parts(data, len) })
}

/// The view borrows from the reply, so it is not valid after `bigip_tcl_free`.
#[unsafe(no_mangle)]
extern "C" fn bigip_tcl_response(reply: &Reply) -> Response {
    Response {
        view: reply.view(),
        failed: reply.failed,
    }
}

/// Releases a reply.
#[unsafe(no_mangle)]
extern "C" fn bigip_tcl_free(_: Box<Reply>) {}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::*;

    #[test]
    fn a_length_needs_a_pointer() {
        let input = View {
            tokens: ptr::null(),
            count: 1,
            bytes: ptr::null(),
            size: 0,
        };
        // SAFETY: the operation is readable, and a null pointer is never read.
        let reply = unsafe {
            bigip_tcl_call(
                b"capabilities".as_ptr(),
                12,
                input,
                false,
                None,
                ptr::null_mut(),
                false,
            )
        };
        // SAFETY: the call gives each reply to its caller.
        let reply = unsafe { Box::from_raw(reply) };
        assert!(reply.failed);
        assert!(reply.bytes.starts_with(b"bigip.protocol.invalid-request"));
    }
}

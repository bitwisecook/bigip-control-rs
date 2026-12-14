// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{panic::catch_unwind, slice, str};

use serde_json::{Map, Number, Value};
use tcl_bigip_rest::bindings::{Failure, MAX_REQUEST_BYTES, invoke_bytes, invoke_value};

const NULL: u32 = 0;
const TEXT: u32 = 1;
const NUMBER: u32 = 2;
const FALSE: u32 = 3;
const TRUE: u32 = 4;
const LIST: u32 = 5;
const DICT: u32 = 6;
const JSON: u32 = 7;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Token {
    kind: u32,
    start: usize,
    len: usize,
}

#[repr(C)]
pub struct View {
    tokens: *const Token,
    count: usize,
    bytes: *const u8,
    size: usize,
}

#[repr(C)]
pub struct Response {
    view: View,
    failed: bool,
}

#[derive(Default)]
pub struct Reply {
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

    fn text(&mut self, kind: u32, value: &str) {
        self.tokens.push(Token {
            kind,
            start: self.bytes.len(),
            len: value.len(),
        });
        self.bytes.extend_from_slice(value.as_bytes());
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
                reply.push(LIST, 2);
                reply.text(TEXT, error.code);
                reply.text(TEXT, &error.message);
            }
        }
        reply
    }
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure {
        code: "invalid_request",
        message: message.into(),
    }
}

fn text(token: Token, bytes: &[u8]) -> Result<&str, Failure> {
    let end = token
        .start
        .checked_add(token.len)
        .ok_or_else(|| invalid("invalid string length"))?;
    let data = bytes
        .get(token.start..end)
        .ok_or_else(|| invalid("invalid string range"))?;
    str::from_utf8(data).map_err(|error| invalid(error.to_string()))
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
        NUMBER => text(token, bytes)?
            .parse::<Number>()
            .map(Value::Number)
            .map_err(|error| invalid(error.to_string())),
        FALSE | TRUE => Ok(Value::Bool(token.kind == TRUE)),
        JSON => {
            serde_json::from_str(text(token, bytes)?).map_err(|error| invalid(error.to_string()))
        }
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

fn dispatch(operation: &[u8], tokens: &[Token], bytes: &[u8], raw: bool) -> Result<Value, Failure> {
    if raw {
        return invoke_bytes(operation)
            .map(Value::String)
            .map_err(|error| invalid(error.to_string()));
    }
    let mut tokens = tokens.iter();
    let input = decode(&mut tokens, bytes, 0)?;
    if tokens.len() != 0 {
        return Err(invalid("trailing typed values"));
    }
    invoke_value(
        str::from_utf8(operation).map_err(|error| invalid(error.to_string()))?,
        input,
    )
}

/// # Safety
/// All non-empty slices must be aligned, readable and live for the call.
/// The caller owns the returned reply and must release it with `bigip_tcl_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tcl_call(
    operation: *const u8,
    length: usize,
    input: View,
    raw: bool,
) -> *mut Reply {
    let result = catch_unwind(|| {
        if length > MAX_REQUEST_BYTES
            || input.size > MAX_REQUEST_BYTES
            || input.count > MAX_REQUEST_BYTES / size_of::<Token>()
        {
            return Err(Failure {
                code: "request_too_large",
                message: "requests are limited to 16 MiB per input buffer".into(),
            });
        }
        // The C caller supplies allocated slices; empty buffers may be null.
        let operation = unsafe { borrowed(operation, length) };
        let tokens = unsafe { borrowed(input.tokens, input.count) };
        let bytes = unsafe { borrowed(input.bytes, input.size) };
        dispatch(operation, tokens, bytes, raw)
    })
    .unwrap_or_else(|_| {
        Err(Failure {
            code: "internal_error",
            message: "native BIG-IP operation failed".into(),
        })
    });
    Box::into_raw(Box::new(Reply::from_result(result)))
}

unsafe fn borrowed<'a, T>(data: *const T, len: usize) -> &'a [T] {
    if len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(data, len) }
    }
}

/// # Safety
/// `reply` must be a live pointer returned by `bigip_tcl_call`. The view
/// borrows that allocation and expires when the reply is freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tcl_response(reply: *const Reply) -> Response {
    let reply = unsafe { &*reply };
    Response {
        view: View {
            tokens: reply.tokens.as_ptr(),
            count: reply.tokens.len(),
            bytes: reply.bytes.as_ptr(),
            size: reply.bytes.len(),
        },
        failed: reply.failed,
    }
}

/// # Safety
/// `reply` must have been returned by `bigip_tcl_call` and never freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_tcl_free(reply: *mut Reply) {
    drop(unsafe { Box::from_raw(reply) });
}

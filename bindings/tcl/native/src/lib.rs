// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The native half of the Tcl extension. `bigip.c` is its only caller, so no item
//! is public.

use std::{panic::catch_unwind, slice, str};

use bigip_control_protocol::{Code, Failure, MAX_REQUEST_BYTES, invoke_bytes, invoke_value};
use serde_json::{Map, Number, Value, json};

// The C files of the adaptor command call the C ABI of control.h, so its symbols are in this archive.
use bigip_control_c as _;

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

    /// A failure has its record, its message and its detail, if it has one. The
    /// message is also apart because the text of a C string ends at a null.
    fn fail(&mut self, record: &Value) {
        self.failed = true;
        self.push(LIST, 2 + usize::from(record.get("detail").is_some()));
        self.text(TEXT, &record.to_string());
        self.encode(&record["message"]);
        if let Some(detail) = record.get("detail") {
            self.encode(detail);
        }
    }

    fn from_result(result: Result<Outcome, Failure>) -> Self {
        let mut reply = Self::default();
        match result {
            Ok(Ok(value)) => reply.encode(&value),
            Ok(Err(record)) => reply.fail(&record),
            Err(failure) => reply.fail(&json!(failure)),
        }
        reply
    }
}

/// A value, or the record of an error.
type Outcome = Result<Value, Value>;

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

/// The number of `Mode::Reply`.
const REPLY: u32 = 3;

/// What a call does.
#[derive(Clone, Copy)]
enum Mode {
    /// Runs an operation on typed values.
    Run,
    /// Runs a JSON request, and returns the JSON reply.
    Json,
    /// Returns the JSON request of an operation on typed values.
    Request,
    /// Reads a JSON reply.
    Reply,
}

impl Mode {
    /// The numbers are those of `enum Mode` in `bigip.c`.
    fn from_number(number: u32) -> Result<Self, Failure> {
        Ok(match number {
            0 => Self::Run,
            1 => Self::Json,
            2 => Self::Request,
            REPLY => Self::Reply,
            _ => return Err(invalid("unknown native call")),
        })
    }
}

fn typed(tokens: &[Token], bytes: &[u8]) -> Result<Value, Failure> {
    let mut tokens = tokens.iter();
    let input = decode(&mut tokens, bytes, 0)?;
    if tokens.len() != 0 {
        return Err(invalid("trailing typed values"));
    }
    Ok(input)
}

fn dispatch(text: &[u8], tokens: &[Token], bytes: &[u8], mode: Mode) -> Result<Outcome, Failure> {
    let operation = || str::from_utf8(text).map_err(|error| invalid(error.to_string()));
    Ok(Ok(match mode {
        Mode::Run => invoke_value(operation()?, typed(tokens, bytes)?)?,
        Mode::Json => Value::String(invoke_bytes(text)?),
        Mode::Request => {
            let input = typed(tokens, bytes)?;
            json!({"version": 1, "operation": operation()?, "input": input})
                .to_string()
                .into()
        }
        Mode::Reply => {
            let mut reply: Value = serde_json::from_slice(text)?;
            match reply.get_mut("error") {
                Some(record) => return Ok(Err(record.take())),
                None => reply["result"].take(),
            }
        }
    }))
}

/// Returns a reply for each call, also for an error. The caller releases it with
/// `bigip_tcl_free`. The text is the operation, the JSON request or the JSON reply.
///
/// # Safety
/// Each non-null buffer must be aligned, and readable for its length.
#[unsafe(no_mangle)]
unsafe extern "C" fn bigip_tcl_call(
    text: *const u8,
    length: usize,
    input: View,
    mode: u32,
) -> *mut Reply {
    let result = catch_unwind(|| {
        if (length > MAX_REQUEST_BYTES && mode != REPLY)
            || input.size > MAX_REQUEST_BYTES
            || input.count > MAX_REQUEST_BYTES / size_of::<Token>()
        {
            return Err(Failure::new(
                Code::RequestTooLarge,
                "requests are limited to 16 MiB per input buffer",
            ));
        }
        // SAFETY: the caller passes a readable text.
        let text = unsafe { borrowed(text, length) }?;
        // SAFETY: the caller passes `count` aligned tokens.
        let tokens = unsafe { borrowed(input.tokens, input.count) }?;
        // SAFETY: the caller passes `size` readable bytes.
        let bytes = unsafe { borrowed(input.bytes, input.size) }?;
        dispatch(text, tokens, bytes, Mode::from_number(mode)?)
    })
    .unwrap_or_else(|_| {
        Err(Failure::new(
            Code::InternalError,
            "native BIG-IP operation failed",
        ))
    });
    // The device can have made the change whose reply this call cannot read.
    let result = match result {
        Err(failure) if mode == REPLY => {
            let mut record = json!(failure);
            record["delivery"] = "maybe-delivered".into();
            Ok(Err(record))
        }
        result => result,
    };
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
        let reply = unsafe { bigip_tcl_call(b"capabilities".as_ptr(), 12, input, 0) };
        // SAFETY: the call gives each reply to its caller.
        let reply = unsafe { Box::from_raw(reply) };
        assert!(reply.failed);
        let record: Value = serde_json::from_slice(&reply.bytes[..reply.tokens[1].len]).unwrap();
        assert_eq!(record["code"], "bigip.protocol.invalid-request");
    }
}

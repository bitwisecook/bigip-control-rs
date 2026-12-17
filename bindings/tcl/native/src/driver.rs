// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A driver that the user writes in Tcl.

use std::{ffi::c_void, thread};

use bigip_control::{
    http::{
        Request, Response, StatusCode,
        header::{HeaderName, HeaderValue},
    },
    transport::{Error, Transport},
};
use bigip_control_protocol::Failure;

use crate::{BYTES, DICT, LIST, Reply, TEXT, Token, View, borrowed, data, invalid, text};

/// Gives a request to a Tcl command, and its answer to `bigip_tcl_answer`.
pub(crate) type SendFunction = unsafe extern "C" fn(*mut c_void, View, &mut Answer);

/// The place for an answer. An error is the text from the binding, and not the
/// text of the error in the command, because that can repeat a request.
pub(crate) struct Answer(Result<Response<Vec<u8>>, String>);

pub(crate) struct Command {
    send: SendFunction,
    context: *mut c_void,
    thread: thread::ThreadId,
    verifies: bool,
}

// SAFETY: `send` uses the context only in the thread that made this value.
unsafe impl Send for Command {}
// SAFETY: as for `Send`.
unsafe impl Sync for Command {}

impl Command {
    /// # Safety
    /// This thread must be able to call the function with the context for the life
    /// of this value.
    pub(crate) unsafe fn new(send: SendFunction, context: *mut c_void, verifies: bool) -> Self {
        Self {
            send,
            context,
            thread: thread::current().id(),
            verifies,
        }
    }
}

impl Transport for Command {
    fn protects_secrets(&self) -> bool {
        self.verifies
    }

    fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Error> {
        if thread::current().id() != self.thread {
            return Err(Error::Other("a Tcl driver works only in its thread".into()));
        }
        let mut message = Reply::default();
        message.push(DICT, 4);
        message.text(TEXT, "method");
        message.text(TEXT, request.method().as_str());
        message.text(TEXT, "target");
        message.text(TEXT, &request.uri().to_string());
        message.text(TEXT, "headers");
        message.push(LIST, request.headers().len() * 2);
        for (name, value) in request.headers() {
            let value = value
                .to_str()
                .map_err(|error| Error::Request(Box::new(error)))?;
            message.text(TEXT, name.as_str());
            message.text(TEXT, value);
        }
        message.text(TEXT, "body");
        message.data(BYTES, request.body());

        let mut answer = Answer(Err("the command of the driver gave no answer".into()));
        // SAFETY: this is the thread of `new`, and its caller promises the rest.
        unsafe { (self.send)(self.context, message.view(), &mut answer) };
        answer.0.map_err(|reason| Error::Other(reason.into()))
    }
}

/// Reads the status, the body, and then each header as a name and a value.
fn response(tokens: &[Token], bytes: &[u8]) -> Result<Response<Vec<u8>>, Failure> {
    let refused = || invalid("the answer of the driver is not correct");
    let [status, body, headers @ ..] = tokens else {
        return Err(refused());
    };
    let mut response = Response::new(data(*body, bytes)?.to_vec());
    *response.status_mut() =
        StatusCode::from_bytes(data(*status, bytes)?).map_err(|_| refused())?;
    for pair in headers.chunks(2) {
        let [name, value] = pair else {
            return Err(refused());
        };
        let name = HeaderName::from_bytes(data(*name, bytes)?).map_err(|_| refused())?;
        // ISO 8859-1 keeps a byte that is not ASCII.
        let value: Vec<u8> = text(*value, bytes)?
            .chars()
            .map(|character| u8::try_from(character).map_err(|_| refused()))
            .collect::<Result<_, _>>()?;
        let value = HeaderValue::from_bytes(&value).map_err(|_| refused())?;
        response.headers_mut().append(name, value);
    }
    Ok(response)
}

/// Sets the answer to a request. A failed one has only the reason.
///
/// # Safety
/// Each non-null buffer must be aligned, and readable for its length.
#[unsafe(no_mangle)]
unsafe extern "C" fn bigip_tcl_answer(answer: &mut Answer, input: View, failed: bool) {
    // SAFETY: the caller passes `count` aligned tokens.
    let tokens = unsafe { borrowed(input.tokens, input.count) };
    // SAFETY: the caller passes `size` readable bytes.
    let bytes = unsafe { borrowed(input.bytes, input.size) };
    answer.0 = tokens
        .and_then(|tokens| {
            let bytes = bytes?;
            match tokens {
                [reason] if failed => Err(invalid(text(*reason, bytes)?)),
                _ => response(tokens, bytes),
            }
        })
        .map_err(|failure| failure.message);
}

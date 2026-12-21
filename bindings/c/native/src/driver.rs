// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A driver that the user writes in C, C++ or Java.

use std::{
    ffi::{CStr, CString, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use bigip_control::{
    Call, Class, Delivery, Problem,
    http::{
        Method, StatusCode, Uri,
        header::{HeaderName, HeaderValue},
    },
    transport::{HttpExchange, HttpReply, HttpRequest},
};
use bigip_control_protocol::invoke_bytes_over;

use bigip_control_protocol::adaptor::session::Session as Reader;

use crate::{
    ffi::{Bytes, Out, OwnedText, Result, array, reply, string},
    resolver::Resolver,
    rest::Header,
    session::Session,
    writer::Writer,
};

/// A session and a writer each keep their own copy of this, so the caller can
/// release a driver at any time.
#[derive(Clone)]
pub struct Driver(Arc<Callback>);

/// The request in C. The headers and the body belong to the library.
#[repr(C)]
pub struct MessageView {
    method: *const c_char,
    target: *const c_char,
    headers: *const Header,
    header_count: usize,
    body: Bytes,
}

/// The place for the answer that a function gives.
#[derive(Default)]
pub struct Answer {
    status: Option<StatusCode>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_answer_set_status(answer: Option<&mut Answer>, status: u16) -> bool {
    let (Some(answer), Ok(status)) = (answer, StatusCode::from_u16(status)) else {
        return false;
    };
    answer.status = Some(status);
    true
}

/// # Safety
/// Each non-null string must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_answer_add_header(
    answer: Option<&mut Answer>,
    name: *const c_char,
    value: *const c_char,
) -> bool {
    let Some(answer) = answer.filter(|_| !name.is_null() && !value.is_null()) else {
        return false;
    };
    // SAFETY: the pointers are not null, and the caller promises the rest.
    let (name, value) = unsafe { (CStr::from_ptr(name), CStr::from_ptr(value)) };
    let (Ok(name), Ok(value)) = (
        HeaderName::from_bytes(name.to_bytes()),
        HeaderValue::from_bytes(value.to_bytes()),
    ) else {
        return false;
    };
    answer.headers.push((
        name.as_str().into(),
        value.as_bytes().iter().copied().map(char::from).collect(),
    ));
    true
}

/// # Safety
/// Non-null data must be readable for the length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_answer_add_body(
    answer: Option<&mut Answer>,
    data: *const c_void,
    length: usize,
) -> bool {
    // SAFETY: the caller has the same obligation.
    let data = unsafe { array(data.cast::<u8>(), length, "invalid body") };
    let (Some(answer), Ok(data)) = (answer, data) else {
        return false;
    };
    answer.body.extend_from_slice(data);
    true
}

type SendFunction = unsafe extern "C" fn(*mut c_void, &MessageView, &mut Answer) -> bool;
type ReleaseFunction = unsafe extern "C" fn(*mut c_void);

/// The function of a C caller, and its context.
struct Callback {
    send: SendFunction,
    context: *mut c_void,
    release: Option<ReleaseFunction>,
    /// The caller says that the function verifies the certificate of the
    /// appliance.
    verifies_tls: AtomicBool,
}

// SAFETY: the header tells the caller that each thread that uses the driver can
// call the functions with this context.
unsafe impl Send for Callback {}
// SAFETY: as for `Send`.
unsafe impl Sync for Callback {}

impl Drop for Callback {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: the context is valid until this call, and this is the
            // last use of it.
            unsafe { release(self.context) }
        }
    }
}

impl HttpExchange for Driver {
    fn protects_secrets(&self) -> bool {
        self.0.verifies_tls.load(Ordering::Relaxed)
    }

    fn exchange(
        &self,
        call: &Call,
        request: &HttpRequest,
    ) -> std::result::Result<HttpReply, Problem> {
        call.check()?;
        let invalid = || {
            Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                "invalid HTTP request",
            )
        };
        let method = Method::from_bytes(request.method.as_bytes()).map_err(|_| invalid())?;
        let target: Uri = request.path.parse().map_err(|_| invalid())?;
        let method = CString::new(method.as_str()).map_err(|_| invalid())?;
        let target = CString::new(target.to_string()).map_err(|_| invalid())?;
        let pairs = request
            .headers
            .iter()
            .map(|(name, value)| {
                let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid())?;
                let value: Vec<_> = value
                    .chars()
                    .map(u8::try_from)
                    .collect::<std::result::Result<_, _>>()
                    .map_err(|_| invalid())?;
                let value = HeaderValue::from_bytes(&value).map_err(|_| invalid())?;
                Ok((name, value))
            })
            .collect::<std::result::Result<Vec<_>, Problem>>()?;
        let headers: Vec<_> = pairs
            .iter()
            .map(|(name, value)| Header::new(name.as_str(), value.as_bytes()))
            .collect();
        let message = MessageView {
            method: method.as_ptr(),
            target: target.as_ptr(),
            headers: headers.as_ptr(),
            header_count: headers.len(),
            body: request.body.as_slice().into(),
        };
        let Callback { send, context, .. } = &*self.0;
        let mut answer = Answer::default();
        let failed = |message| {
            Problem::new(Class::Unavailable, "bigip.driver.failed", message)
                .delivered(Delivery::MaybeDelivered)
        };
        // SAFETY: the caller keeps the context until the last copy is dropped.
        if !unsafe { send(*context, &message, &mut answer) } {
            return Err(failed("the function of the driver failed"));
        }
        let status = answer
            .status
            .ok_or_else(|| failed("the function of the driver gave no HTTP status"))?;
        Ok(HttpReply {
            status: status.as_u16(),
            headers: answer.headers,
            body: answer.body,
        })
    }
}

/// The request of the core from a message that the library lends to C.
///
/// # Safety
/// The message and its texts, headers and body are readable for the call.
pub unsafe fn request_of(message: &MessageView) -> Result<HttpRequest> {
    // SAFETY: the caller has the same obligation.
    let (method, target, headers, body) = unsafe {
        (
            string(message.method)?,
            string(message.target)?,
            array(message.headers, message.header_count, "invalid headers")?,
            message.body.readable()?,
        )
    };
    let mut pairs = Vec::with_capacity(headers.len());
    for header in headers {
        // SAFETY: as for the message.
        let (name, value) = unsafe { header.pair() }?;
        pairs.push((
            String::from_utf8_lossy(name).into_owned(),
            value.iter().copied().map(char::from).collect(),
        ));
    }
    Ok(HttpRequest {
        method: method.to_owned(),
        path: target.to_owned(),
        headers: pairs,
        body: body.to_vec(),
    })
}

/// Fills the place for an answer with a reply of the core.
pub fn answer_with(answer: &mut Answer, reply: &HttpReply) -> bool {
    let Ok(status) = StatusCode::from_u16(reply.status) else {
        return false;
    };
    answer.status = Some(status);
    for (name, value) in &reply.headers {
        let Ok(value) = value
            .chars()
            .map(u8::try_from)
            .collect::<std::result::Result<Vec<_>, _>>()
        else {
            return false;
        };
        let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_bytes(&value),
        ) else {
            return false;
        };
        answer.headers.push((
            name.as_str().into(),
            value.as_bytes().iter().copied().map(char::from).collect(),
        ));
    }
    answer.body.extend_from_slice(&reply.body);
    true
}

/// # Safety
/// The context must stay valid until the library calls `release`. If there is no
/// `release`, it must stay valid until the caller released the driver and each
/// object that uses it. Each thread that uses the driver must be able to call
/// the two functions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_exchange_new(
    send: Option<SendFunction>,
    context: *mut c_void,
    release: Option<ReleaseFunction>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Driver>> {
    reply(error, "REST driver failed", || {
        Ok(Driver(Arc::new(Callback {
            send: send.ok_or("missing function of a REST driver")?,
            context,
            release,
            verifies_tls: AtomicBool::new(false),
        })))
    })
}

/// Records whether the function of a driver verifies the certificate of the
/// appliance. Only then does the library send a secret through it. Null is
/// safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_exchange_set_verifies_tls(driver: Option<&Driver>, verifies: bool) {
    if let Some(driver) = driver {
        driver.0.verifies_tls.store(verifies, Ordering::Relaxed);
    }
}

/// Releases a driver. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_exchange_free(_: Option<Box<Driver>>) {}

fn shared(driver: Option<&Driver>) -> Result<Driver> {
    Ok(driver.ok_or("missing REST driver")?.clone())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_session_open_driver(
    driver: Option<&Driver>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Session>> {
    reply(error, "REST session failed", || {
        Ok(Session {
            reader: Reader::over(shared(driver)?)?,
            authority: "default".into(),
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_writer_open_driver(
    driver: Option<&Driver>,
    secrets: Option<&Resolver>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Writer>> {
    reply(error, "REST writer failed", || {
        Ok(Writer::over_driver(shared(driver)?, secrets)?)
    })
}

/// # Safety
/// A non-null request must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_exchange_invoke(
    driver: Option<&Driver>,
    request: *const c_char,
) -> OwnedText {
    let run = || -> Result<OwnedText> {
        // SAFETY: the caller has the same obligation.
        let request = unsafe { string(request) }?;
        let reply = invoke_bytes_over(request.as_bytes(), shared(driver)?)?;
        Ok(CString::new(reply)?.into())
    };
    // An unwind must not go into C. The reply has all the other errors.
    catch_unwind(AssertUnwindSafe(run))
        .unwrap_or_else(|_| Ok(OwnedText::default()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn echo(_: *mut c_void, message: &MessageView, answer: &mut Answer) -> bool {
        // SAFETY: the C driver lends the header array and its bytes for this call.
        let bytes = unsafe {
            array(message.headers, message.header_count, "invalid header list").and_then(
                |headers| {
                    headers
                        .iter()
                        .map(|header| header.pair())
                        .collect::<Result<Vec<_>>>()
                },
            )
        };
        let Ok(bytes) = bytes else {
            return false;
        };
        if bytes
            != [
                (b"x-note".as_slice(), b"caf\xe9".as_slice()),
                (b"x-other", b"\xff"),
                (b"x-note", b"second"),
            ]
        {
            return false;
        }
        // SAFETY: the C driver lends a valid view for the duration of this call.
        let Ok(request) = (unsafe { request_of(message) }) else {
            return false;
        };
        answer_with(
            answer,
            &HttpReply {
                status: 200,
                headers: request.headers,
                body: request.body,
            },
        )
    }

    #[test]
    fn the_c_exchange_preserves_repeated_header_bytes() {
        let driver = Driver(Arc::new(Callback {
            send: echo,
            context: std::ptr::null_mut(),
            release: None,
            verifies_tls: AtomicBool::new(false),
        }));
        let request = HttpRequest::new("GET", "/mgmt/tm/sys/version")
            .header("x-note", "café")
            .header("x-other", "ÿ")
            .header("x-note", "second");
        let reply = driver.exchange(&Call::new(), &request).unwrap();
        assert_eq!(reply.headers, request.headers);

        let problem = driver
            .exchange(&Call::new(), &request.header("x-bad", "\u{100}"))
            .unwrap_err();
        assert_eq!(problem.class, Class::Invalid);
        assert_eq!(problem.delivery, Delivery::NotSent);
    }
}

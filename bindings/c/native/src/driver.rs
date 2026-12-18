// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A driver that the user writes in C, C++ or Java.

use std::{
    ffi::{CStr, CString, NulError, c_char, c_void},
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use bigip_control::{
    api::Api,
    appliance::Appliance,
    http::{
        HeaderMap, Request, Response, StatusCode,
        header::{HeaderName, HeaderValue},
    },
    managed::{ReadError, ReadSession},
    transport::{Error, HttpReply, HttpRequest, Transport},
};
use bigip_control_protocol::invoke_bytes_over;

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
    headers: HeaderMap,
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
    answer.headers.try_append(name, value).is_ok()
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

/// Why there is no answer. The text has no part of the request or the answer,
/// because each of them can have a secret.
#[derive(Debug)]
enum NoAnswer {
    Failed,
    NoStatus,
}

impl fmt::Display for NoAnswer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Failed => "the function of the driver failed",
            Self::NoStatus => "the function of the driver gave no HTTP status",
        })
    }
}

impl std::error::Error for NoAnswer {}

impl Transport for Driver {
    fn protects_secrets(&self) -> bool {
        self.0.verifies_tls.load(Ordering::Relaxed)
    }

    fn send(&self, request: Request<Vec<u8>>) -> std::result::Result<Response<Vec<u8>>, Error> {
        let text = |text: &str| {
            CString::new(text).map_err(|error: NulError| Error::Request(Box::new(error)))
        };
        let method = text(request.method().as_str())?;
        let target = text(&request.uri().to_string())?;
        let headers: Vec<_> = request
            .headers()
            .iter()
            .map(|(name, value)| Header::new(name.as_str(), value.as_bytes()))
            .collect();
        let message = MessageView {
            method: method.as_ptr(),
            target: target.as_ptr(),
            headers: headers.as_ptr(),
            header_count: headers.len(),
            body: request.body().as_slice().into(),
        };
        let Callback { send, context, .. } = &*self.0;
        let mut answer = Answer::default();
        // SAFETY: the caller of `bigip_rest_driver_new` keeps the context until
        // the last copy of this value is dropped.
        if !unsafe { send(*context, &message, &mut answer) } {
            return Err(Error::Other(Box::new(NoAnswer::Failed)));
        }
        let status = answer
            .status
            .ok_or_else(|| Error::Other(Box::new(NoAnswer::NoStatus)))?;
        let mut response = Response::new(answer.body);
        *response.status_mut() = status;
        *response.headers_mut() = answer.headers;
        Ok(response)
    }
}

impl Driver {
    /// True if the function verifies the certificate of the appliance.
    pub fn verifies_tls(&self) -> bool {
        self.0.verifies_tls.load(Ordering::Relaxed)
    }

    /// Sends one request of the core through the function of the program.
    pub fn exchange(&self, request: &HttpRequest) -> std::result::Result<HttpReply, Error> {
        let mut builder = Request::builder()
            .method(request.method.as_str())
            .uri(request.path.as_str());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let request = builder
            .body(request.body.clone())
            .map_err(|e| Error::Request(Box::new(e)))?;
        let response = self.send(request)?;
        Ok(HttpReply {
            status: response.status().as_u16(),
            headers: response
                .headers()
                .iter()
                .map(|(n, v)| {
                    (
                        n.as_str().to_owned(),
                        String::from_utf8_lossy(v.as_bytes()).into(),
                    )
                })
                .collect(),
            body: response.into_body(),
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
            String::from_utf8_lossy(value).into_owned(),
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
        let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) else {
            return false;
        };
        answer.headers.append(name, value);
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
pub unsafe extern "C" fn bigip_rest_driver_new(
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
pub extern "C" fn bigip_rest_driver_set_verifies_tls(driver: Option<&Driver>, verifies: bool) {
    if let Some(driver) = driver {
        driver.0.verifies_tls.store(verifies, Ordering::Relaxed);
    }
}

/// Releases a driver. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_driver_free(_: Option<Box<Driver>>) {}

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
            reader: ReadSession::over(shared(driver)?)?,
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
        let device = Appliance::connect(Api::new(shared(driver)?)).map_err(ReadError::from)?;
        Ok(Writer::over_driver(device, secrets))
    })
}

/// # Safety
/// A non-null request must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_driver_invoke(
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

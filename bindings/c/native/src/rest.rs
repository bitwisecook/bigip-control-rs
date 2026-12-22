// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::ffi::{CString, c_char};

use bigip_control::{
    driver::rest::routes::{EndpointPath, InspectMethod, bind_catalogued},
    http::{
        StatusCode,
        header::{HeaderName, HeaderValue},
    },
    transport::HttpReply,
};

use bigip_control_protocol::driver::rest::inspect_session;

use bigip_control_protocol::adaptor::{session::Session as Reader, settings::RestSettings};

use crate::{
    control::{
        CallHandle, DriverHandle, ErrorOut, ProvidersHandle,
        raw::{On, argument},
    },
    ffi::{Bytes, Out, OwnedText, Result, array, reply, string, write_view},
    session::Session,
};

#[repr(C)]
pub struct RestOptions {
    host: *const c_char,
    username: *const c_char,
    password: *const c_char,
    port: u16,
    insecure: bool,
}

#[repr(C)]
struct Query {
    name: *const c_char,
    value: *const c_char,
}

#[repr(C)]
pub struct RestRequest {
    route: *const c_char,
    parameters: *const *const c_char,
    parameter_count: usize,
    query: *const Query,
    query_count: usize,
    method: u32,
}

#[repr(C)]
pub struct Header {
    name: Bytes,
    value: Bytes,
}

impl Header {
    /// The name and the value.
    ///
    /// # Safety
    /// The header that C lends is readable for the call.
    pub unsafe fn pair(&self) -> Result<(&[u8], &[u8])> {
        // SAFETY: the caller has the same obligation.
        unsafe { Ok((self.name.readable()?, self.value.readable()?)) }
    }

    /// Lends a header to C, for as long as the name and the value exist.
    pub fn new(name: &str, value: &[u8]) -> Self {
        Self {
            name: name.as_bytes().into(),
            value: value.into(),
        }
    }
}

pub struct RestResponse {
    status: StatusCode,
    headers: Vec<(HeaderName, HeaderValue)>,
    body: Vec<u8>,
}

impl RestResponse {
    /// A response from the reply of a transport.
    pub(crate) fn of(reply: HttpReply) -> Result<Self> {
        let status = StatusCode::from_u16(reply.status)?;
        let headers = reply
            .headers
            .into_iter()
            .map(|(name, value)| {
                let name = HeaderName::from_bytes(name.as_bytes())?;
                let value = value
                    .chars()
                    .map(u8::try_from)
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Ok((name, HeaderValue::from_bytes(&value)?))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            status,
            headers,
            body: reply.body,
        })
    }
}

/// # Safety
/// Each non-null string in the options must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_open_rest(
    options: Option<&RestOptions>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Session>> {
    // SAFETY: the caller has the same obligation.
    unsafe { open_https(options, error, false) }
}

/// # Safety
/// Each non-null string in the options must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_open_tmsh_rest(
    options: Option<&RestOptions>,
    error: Out<'_, OwnedText>,
) -> Option<Box<Session>> {
    // SAFETY: the caller has the same obligation.
    unsafe { open_https(options, error, true) }
}

/// # Safety
/// Each non-null string in the options must be a readable C string.
unsafe fn open_https(
    options: Option<&RestOptions>,
    error: Out<'_, OwnedText>,
    tmsh: bool,
) -> Option<Box<Session>> {
    reply(error, "REST session failed", || {
        // SAFETY: the caller has the same obligation.
        let mut connection = unsafe { connection(options) }?;
        connection.tmsh = tmsh;
        let authority = connection.host.clone();
        let reader = Reader::open_rest(&connection)?;
        Ok(Session { reader, authority })
    })
}

/// # Safety
/// Each non-null string in the options must be a readable C string.
pub unsafe fn connection(options: Option<&RestOptions>) -> Result<RestSettings> {
    let options = options.ok_or("missing REST options")?;
    // SAFETY: each string in the options is null or a readable C string.
    let text = |field| unsafe { string(field) };
    let mut connection = RestSettings::new(
        text(options.host)?,
        text(options.username)?,
        text(options.password)?,
    );
    if options.port != 0 {
        connection.port = options.port;
    }
    connection.verify_tls = !options.insecure;
    Ok(connection)
}

fn inspect_method(method: u32) -> Result<InspectMethod> {
    match method {
        1 => Ok(InspectMethod::Get),
        2 => Ok(InspectMethod::Head),
        3 => Ok(InspectMethod::Options),
        _ => Err("unsupported REST inspection method".into()),
    }
}

/// # Safety
/// The counted arrays of the request must be readable, and each non-null string
/// in it must be a readable C string.
unsafe fn bind_request(request: &RestRequest) -> Result<EndpointPath> {
    const PROBLEM: &str = "invalid REST argument array";
    // SAFETY: each string in the request is null or a readable C string.
    let text = |field| unsafe { string(field) };
    // SAFETY: the array has `parameter_count` values.
    let parameters = unsafe { array(request.parameters, request.parameter_count, PROBLEM) }?
        .iter()
        .map(|&value| text(value))
        .collect::<Result<Vec<_>>>()?;
    // SAFETY: the array has `query_count` values.
    let query = unsafe { array(request.query, request.query_count, PROBLEM) }?
        .iter()
        .map(|pair| Ok((text(pair.name)?, text(pair.value)?)))
        .collect::<Result<Vec<_>>>()?;
    Ok(bind_catalogued(text(request.route)?, &parameters)?.with_query(&query))
}

/// # Safety
/// The counted arrays of the request must be readable, and each non-null string
/// in it must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_request_target(
    request: Option<&RestRequest>,
    error: Out<'_, OwnedText>,
) -> OwnedText {
    let target = reply(error, "REST request binding failed", || {
        let request = request.ok_or("missing REST request")?;
        // SAFETY: the caller has the same obligation.
        let endpoint = unsafe { bind_request(request) }?;
        Ok(OwnedText::from(CString::new(endpoint.as_str())?))
    });
    target.map_or_default(|target| *target)
}

/// # Safety
/// The counted arrays of the request must be readable, and each non-null string
/// in it must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_inspect_rest(
    session: Option<&Session>,
    request: Option<&RestRequest>,
    error: Out<'_, OwnedText>,
) -> Option<Box<RestResponse>> {
    reply(error, "REST inspection failed", || {
        let session = session.ok_or("missing managed session")?;
        let request = request.ok_or("missing REST request")?;
        let method = inspect_method(request.method)?;
        // SAFETY: the caller has the same obligation.
        let endpoint = unsafe { bind_request(request) }?;
        RestResponse::of(inspect_session(&session.reader, &endpoint, method)?)
    })
}

/// Sends one read of a catalogue route through a REST driver.
///
/// # Safety
/// The counted arrays of the request must be readable, and each non-null string
/// in it must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_inspect_rest(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    request: Option<&RestRequest>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<RestResponse>>>,
    error: ErrorOut<'_>,
) -> u32 {
    let on = On {
        driver,
        providers,
        call,
    };
    on.read(out, error, || {
        let request = request.ok_or_else(|| argument("missing REST request"))?;
        let method = inspect_method(request.method).map_err(argument)?;
        // SAFETY: the caller has the same obligation.
        let endpoint = unsafe { bind_request(request) }.map_err(argument)?;
        Ok(move |session: &Reader| {
            let reply = inspect_session(session, &endpoint, method)?;
            RestResponse::of(reply).map_err(argument)
        })
    })
}

/// Releases a response. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_response_free(_: Option<Box<RestResponse>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_response_status(response: Option<&RestResponse>) -> u16 {
    response.map_or(0, |response| response.status.as_u16())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_response_body(response: Option<&RestResponse>) -> Bytes {
    response.map_or_default(|response| response.body.as_slice().into())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_response_header_count(response: Option<&RestResponse>) -> usize {
    response.map_or(0, |response| response.headers.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_response_header(
    response: Option<&RestResponse>,
    index: usize,
    output: Out<'_, Header>,
) -> bool {
    let header = response.and_then(|response| response.headers.get(index));
    write_view(
        output,
        header.map(|(name, value)| Header::new(name.as_str(), value.as_bytes())),
    )
}

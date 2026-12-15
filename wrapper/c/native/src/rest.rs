// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    slice,
};

use tcl_bigip_rest::{
    http::Response,
    managed::{ReadConnection, ReadSession},
    routes::{EndpointPath, InspectMethod, RouteCatalog},
};

use crate::{
    Bytes,
    archive::{Result, string},
    boxed_reply,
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

pub struct RestResponse(Response<Vec<u8>>);

unsafe fn array<'a, T>(data: *const T, count: usize) -> Result<&'a [T]> {
    if count == 0 {
        return Ok(&[]);
    }
    if data.is_null() || count > isize::MAX as usize / size_of::<T>() {
        return Err("invalid REST argument array".into());
    }
    Ok(unsafe { slice::from_raw_parts(data, count) })
}

/// # Safety
/// Non-null options and its NUL-terminated strings are readable. Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_open_rest(
    options: *const RestOptions,
    error: *mut *mut c_char,
) -> *mut Session {
    unsafe { open_https(options, error, false) }
}

/// # Safety
/// Non-null options and its NUL-terminated strings are readable. Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_open_tmsh_rest(
    options: *const RestOptions,
    error: *mut *mut c_char,
) -> *mut Session {
    unsafe { open_https(options, error, true) }
}

unsafe fn open_https(
    options: *const RestOptions,
    error: *mut *mut c_char,
    tmsh: bool,
) -> *mut Session {
    let result = catch_unwind(|| {
        let options = unsafe { options.as_ref() }.ok_or("missing REST options")?;
        let host = unsafe { string(options.host) }?.to_owned();
        let authority = host.clone();
        let reader = ReadSession::open(ReadConnection::Rest {
            host,
            username: unsafe { string(options.username) }?.into(),
            password: unsafe { string(options.password) }?.into(),
            port: if options.port == 0 { 443 } else { options.port },
            verify_tls: !options.insecure,
            timeout_seconds: 30.0,
            tmsh,
        })?;
        Ok(Session { reader, authority })
    });
    unsafe { boxed_reply(result, "REST session failed", error) }
}

unsafe fn bind_request(request: &RestRequest) -> Result<EndpointPath> {
    let route = RouteCatalog::v21()
        .endpoint(unsafe { string(request.route) }?)
        .ok_or("route is not in the v21 catalogue")?;
    let parameters = unsafe { array(request.parameters, request.parameter_count) }?
        .iter()
        .map(|&value| unsafe { string(value) })
        .collect::<Result<Vec<_>>>()?;
    let query = unsafe { array(request.query, request.query_count) }?
        .iter()
        .map(|pair| {
            Ok((unsafe { string(pair.name) }?, unsafe {
                string(pair.value)
            }?))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(route.bind(&parameters)?.with_query(&query))
}

/// # Safety
/// Non-null request and its counted arrays are readable. All supplied
/// strings are NUL-terminated. Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_request_target(
    request: *const RestRequest,
    error: *mut *mut c_char,
) -> *mut c_char {
    let result = catch_unwind(|| {
        let request = unsafe { request.as_ref() }.ok_or("missing REST request")?;
        let endpoint = unsafe { bind_request(request) }?;
        Ok(CString::new(endpoint.as_str())?)
    });
    let target = unsafe { boxed_reply(result, "REST request binding failed", error) };
    if target.is_null() {
        target.cast()
    } else {
        unsafe { *Box::from_raw(target) }.into_raw()
    }
}

/// # Safety
/// Non-null session is live. Non-null request and its counted arrays are readable.
/// All supplied strings are NUL-terminated. Non-null error is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_session_inspect_rest(
    session: *const Session,
    request: *const RestRequest,
    error: *mut *mut c_char,
) -> *mut RestResponse {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { session.as_ref() }.ok_or("missing managed session")?;
        let request = unsafe { request.as_ref() }.ok_or("missing REST request")?;
        let method = match request.method {
            1 => InspectMethod::Get,
            2 => InspectMethod::Head,
            3 => InspectMethod::Options,
            _ => return Err("unsupported REST inspection method".into()),
        };
        let endpoint = unsafe { bind_request(request) }?;
        Ok(RestResponse(
            session.reader.inspect_endpoint(&endpoint, method)?,
        ))
    }));
    unsafe { boxed_reply(result, "REST inspection failed", error) }
}

/// # Safety
/// A non-null response is an owned handle returned by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_response_free(response: *const RestResponse) {
    if !response.is_null() {
        drop(unsafe { Box::from_raw(response.cast_mut()) });
    }
}

/// # Safety
/// A non-null response is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_response_status(response: *const RestResponse) -> u16 {
    unsafe { response.as_ref() }.map_or(0, |reply| reply.0.status().as_u16())
}

/// # Safety
/// A non-null response is live. Its bytes remain borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_response_body(response: *const RestResponse) -> Bytes {
    unsafe { response.as_ref() }
        .map_or(&[][..], |reply| reply.0.body().as_slice())
        .into()
}

/// # Safety
/// A non-null response is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_response_header_count(response: *const RestResponse) -> usize {
    unsafe { response.as_ref() }.map_or(0, |reply| reply.0.headers().len())
}

/// # Safety
/// A non-null response is live and a non-null header is writable.
/// The name and value remain borrowed from the response.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_rest_response_header(
    response: *const RestResponse,
    index: usize,
    header: *mut Header,
) -> bool {
    let (Some(response), Some(header)) = (unsafe { response.as_ref() }, unsafe { header.as_mut() })
    else {
        return false;
    };
    let Some((name, value)) = response.0.headers().iter().nth(index) else {
        return false;
    };
    *header = Header {
        name: name.as_str().as_bytes().into(),
        value: value.as_bytes().into(),
    };
    true
}

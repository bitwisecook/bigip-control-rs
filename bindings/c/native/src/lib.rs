// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

mod application;
mod archive;
mod connections;
mod fixture;
mod profile;
mod rest;
mod session;

use bigip_conf_tree::value::{Address, Destination};
use std::ffi::{CStr, CString, c_char};
use std::net::IpAddr;
use std::ptr;

#[derive(Default)]
#[repr(C)]
pub struct Bytes {
    data: *const u8,
    length: usize,
}

impl Bytes {
    unsafe fn readable(&self) -> archive::Result<&[u8]> {
        if self.length == 0 {
            return Ok(&[]);
        }
        if self.data.is_null() || self.length > isize::MAX as usize {
            return Err("invalid byte buffer".into());
        }
        Ok(unsafe { std::slice::from_raw_parts(self.data, self.length) })
    }
}

unsafe fn write_view<T>(output: *mut T, value: T) -> bool {
    if output.is_null() {
        return false;
    }
    unsafe { output.write(value) };
    true
}

impl From<&[u8]> for Bytes {
    fn from(bytes: &[u8]) -> Self {
        Self {
            data: if bytes.is_empty() {
                ptr::null()
            } else {
                bytes.as_ptr()
            },
            length: bytes.len(),
        }
    }
}

#[repr(C)]
pub struct Endpoint {
    address: *mut c_char,
    folder: *mut c_char,
    port_spelling: *mut c_char,
    route_domain: u32,
    port: u16,
    has_route_domain: bool,
    family: u8,
    ip_bytes: [u8; 16],
}

fn ip_octets(address: IpAddr) -> (u8, [u8; 16]) {
    match address {
        IpAddr::V4(address) => {
            let mut bytes = [0; 16];
            bytes[..4].copy_from_slice(&address.octets());
            (4, bytes)
        }
        IpAddr::V6(address) => (6, address.octets()),
    }
}

impl Endpoint {
    fn parse(source: &str) -> Result<Self, Box<dyn std::error::Error>> {
        Self::from_destination(Destination::parse(source)?)
    }

    fn from_destination(value: Destination) -> Result<Self, Box<dyn std::error::Error>> {
        let (address, family, scoped_domain, ip_bytes) = match value.address {
            Address::Ip(ip) => {
                let (family, bytes) = ip_octets(ip.addr);
                (ip.addr.to_string(), family, ip.route_domain, bytes)
            }
            Address::Fqdn(name) => (name.to_string(), 0, None, [0; 16]),
        };
        let route_domain = value.route_domain.map(|domain| domain.id).or(scoped_domain);
        let address = CString::new(address)?;
        let folder = value
            .folder
            .map(|folder| CString::new(folder.to_string()))
            .transpose()?;
        let port_spelling = (!value.port.spelling.is_empty())
            .then(|| CString::new(value.port.spelling))
            .transpose()?;
        Ok(Self {
            address: address.into_raw(),
            folder: folder.map_or(ptr::null_mut(), CString::into_raw),
            port_spelling: port_spelling.map_or(ptr::null_mut(), CString::into_raw),
            route_domain: route_domain.unwrap_or_default(),
            port: value.port.port,
            has_route_domain: route_domain.is_some(),
            family,
            ip_bytes,
        })
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        for field in [self.address, self.folder, self.port_spelling] {
            unsafe { bigip_parse_error_free(field) };
        }
    }
}

/// # Safety
/// Non-null input must be a readable C string. Non-null error must be writable and may
/// not alias input. Release a returned endpoint or error using the paired destructor.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_endpoint_parse(
    source: *const c_char,
    error: *mut *mut c_char,
) -> *mut Endpoint {
    let result = std::panic::catch_unwind(|| {
        if source.is_null() {
            return Err("missing endpoint".into());
        }
        let source = unsafe { CStr::from_ptr(source) }.to_str()?;
        Endpoint::parse(source)
    });
    unsafe { boxed_reply(result, "endpoint parser failed", error) }
}

unsafe fn boxed_reply<T>(
    result: std::thread::Result<Result<T, Box<dyn std::error::Error>>>,
    panic_message: &str,
    error: *mut *mut c_char,
) -> *mut T {
    let (value, message) = match result {
        Ok(Ok(value)) => (Box::into_raw(Box::new(value)), None),
        Ok(Err(error)) => (ptr::null_mut(), Some(error.to_string())),
        Err(_) => (ptr::null_mut(), Some(panic_message.to_owned())),
    };
    if !error.is_null() {
        let message = message.and_then(|message| CString::new(message).ok());
        unsafe { *error = message.map_or(ptr::null_mut(), CString::into_raw) };
    }
    value
}

/// # Safety
/// Endpoint must be null or a live pointer returned by this library's parser.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_endpoint_free(endpoint: *const Endpoint) {
    if !endpoint.is_null() {
        drop(unsafe { Box::from_raw(endpoint.cast_mut()) });
    }
}

/// # Safety
/// Error must be null or a live error pointer returned by this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_parse_error_free(error: *mut c_char) {
    if !error.is_null() {
        drop(unsafe { CString::from_raw(error) });
    }
}

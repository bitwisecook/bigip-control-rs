// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CString, c_char},
    net::IpAddr,
};

use bigip_conf_tree::value::{Address, Destination};

use crate::ffi::{Out, OwnedText, Result, reply, string};

#[repr(C)]
pub struct Endpoint {
    address: OwnedText,
    folder: OwnedText,
    port_spelling: OwnedText,
    route_domain: u32,
    port: u16,
    has_route_domain: bool,
    family: u8,
    ip_bytes: [u8; 16],
}

pub fn ip_octets(address: IpAddr) -> (u8, [u8; 16]) {
    match address {
        IpAddr::V4(address) => {
            let mut bytes = [0; 16];
            bytes[..4].copy_from_slice(&address.octets());
            (4, bytes)
        }
        IpAddr::V6(address) => (6, address.octets()),
    }
}

impl TryFrom<Destination> for Endpoint {
    type Error = Box<dyn std::error::Error>;

    fn try_from(value: Destination) -> Result<Self> {
        let (address, family, scoped_domain, ip_bytes) = match value.address {
            Address::Ip(ip) => {
                let (family, bytes) = ip_octets(ip.addr);
                (ip.addr.to_string(), family, ip.route_domain, bytes)
            }
            Address::Fqdn(name) => (name.to_string(), 0, None, [0; 16]),
        };
        let route_domain = value.route_domain.map(|domain| domain.id).or(scoped_domain);
        let folder = value
            .folder
            .map(|folder| CString::new(folder.to_string()))
            .transpose()?;
        let port_spelling = (!value.port.spelling.is_empty())
            .then(|| CString::new(value.port.spelling))
            .transpose()?;
        Ok(Self {
            address: CString::new(address)?.into(),
            folder: folder.map_or_default(OwnedText::from),
            port_spelling: port_spelling.map_or_default(OwnedText::from),
            route_domain: route_domain.unwrap_or_default(),
            port: value.port.port,
            has_route_domain: route_domain.is_some(),
            family,
            ip_bytes,
        })
    }
}

/// # Safety
/// A non-null source must be a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_endpoint_parse(
    source: *const c_char,
    error: Out<'_, OwnedText>,
) -> Option<Box<Endpoint>> {
    reply(error, "endpoint parser failed", || {
        if source.is_null() {
            return Err("missing endpoint".into());
        }
        // SAFETY: the caller passes a readable C string.
        Destination::parse(unsafe { string(source) }?)?.try_into()
    })
}

/// Releases an endpoint. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_endpoint_free(_: Option<Box<Endpoint>>) {}

/// Releases a string that this library gave to the caller. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_parse_error_free(_: OwnedText) {}

// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{
    ffi::{CString, c_char},
    net::IpAddr,
};

use bigip_conf_tree::value::{
    Address, Destination, Endpoint as ManagedEndpoint, Folder, RouteDomain,
};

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
        let port =
            (!value.port.spelling.is_empty()).then_some((value.port.port, value.port.spelling));
        Self::new(value.address, value.folder, value.route_domain, port)
    }
}

impl Endpoint {
    pub fn parse(source: &str) -> Result<Self> {
        Destination::parse(source)?.try_into()
    }

    /// An address without a port, such as `10.0.0.1%5` or `any6`.
    pub fn address(source: &str) -> Option<Self> {
        let address: bigip_control::model::Address = source.parse().ok()?;
        let domain = address.route_domain.map(|id| RouteDomain { id });
        let ip = Destination::parse(&address.ip.to_string()).ok()?.address;
        Self::new(ip, None, domain, None).ok()
    }

    /// The endpoint of a configured pool member.
    pub fn member(name: &str, address: Option<&str>) -> Option<Self> {
        let endpoint = bigip_control::projection::resolve_pool_member_endpoint(name, address)?;
        Self::from_member(endpoint).ok()
    }

    fn new(
        address: Address,
        folder: Option<Folder>,
        route_domain: Option<RouteDomain>,
        port: Option<(u16, String)>,
    ) -> Result<Self> {
        let (address, family, scoped_domain, ip_bytes) = match address {
            Address::Ip(ip) => {
                let (family, bytes) = ip_octets(ip.addr);
                (ip.addr.to_string(), family, ip.route_domain, bytes)
            }
            Address::Fqdn(name) => (name.to_string(), 0, None, [0; 16]),
        };
        let route_domain = route_domain.map(|domain| domain.id).or(scoped_domain);
        let folder = folder
            .map(|folder| CString::new(folder.to_string()))
            .transpose()?;
        let (port, port_spelling) = match port {
            Some((port, spelling)) => (port, CString::new(spelling)?.into()),
            None => (0, OwnedText::default()),
        };
        Ok(Self {
            address: CString::new(address)?.into(),
            folder: folder.map_or_default(OwnedText::from),
            port_spelling,
            route_domain: route_domain.unwrap_or_default(),
            port,
            has_route_domain: route_domain.is_some(),
            family,
            ip_bytes,
        })
    }

    fn from_member(value: ManagedEndpoint) -> Result<Self> {
        let port = value.port.map(|port| (port, port.to_string()));
        Self::new(value.address, value.folder, value.route_domain, port)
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
        Endpoint::parse(unsafe { string(source) }?)
    })
}

/// Resolves a configured pool member without reading a device.
///
/// # Safety
/// Non-null inputs must be readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_pool_member_endpoint(
    name: *const c_char,
    address: *const c_char,
) -> Option<Box<Endpoint>> {
    if name.is_null() {
        return None;
    }
    // SAFETY: the caller passes readable strings or NULL.
    let name = unsafe { string(name) }.ok()?;
    let address = if address.is_null() {
        None
    } else {
        // SAFETY: the caller passes a readable string for a non-null address.
        Some(unsafe { string(address) }.ok()?)
    };
    Endpoint::member(name, address).map(Box::new)
}

/// Releases an endpoint. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_endpoint_free(_: Option<Box<Endpoint>>) {}

/// Releases a string that this library gave to the caller. Null is safe.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_parse_error_free(_: OwnedText) {}

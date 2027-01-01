// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Links and parsed values that a view makes once, and lends until it is
//! freed. So a getter of the typed headers gives nothing that a program frees.

use std::collections::{BTreeMap, btree_map::Entry};
use std::ffi::{CString, c_char};
use std::sync::{Arc, Mutex, PoisonError};

use bigip_control::{
    Class, ObjectRef, Problem,
    model::{Network, ProbeTarget},
};

use crate::endpoint::{Endpoint, ip_octets};
use crate::policy::MonitorPolicy;

use super::error::{ErrorHandle, ErrorOut, Outcome, done, invalid, text};
use super::key::{KeyHandle, key_of};
use super::links::{self, LinksHandle, view_of};
use super::value::{optional, text_in};
use super::view::ViewHandle;

/// A network, as C reads it, and the text that it lends.
#[repr(C)]
pub struct CNetwork {
    text: *const c_char,
    address: *const c_char,
    route_domain: u32,
    has_route_domain: bool,
    family: u8,
    prefix: u8,
    ip_bytes: [u8; 16],
    _texts: [CString; 2],
}

impl CNetwork {
    /// BIG-IP does not see `192.0.2.5` and `192.0.2.5/32` as the same entry of a
    /// list, so the text stays as it was read.
    pub(super) fn parse(source: &str) -> Option<Self> {
        let network: Network = source.parse().ok()?;
        let texts = [source, &network.address.ip.to_string()].map(text);
        let (family, ip_bytes) = ip_octets(network.address.ip);
        Some(Self {
            text: texts[0].as_ptr(),
            address: texts[1].as_ptr(),
            route_domain: network.address.route_domain.unwrap_or_default(),
            has_route_domain: network.address.route_domain.is_some(),
            family,
            prefix: network.length,
            ip_bytes,
            _texts: texts,
        })
    }
}

/// The destination of a monitor, as C reads it, and what it lends.
#[repr(C)]
pub struct CProbeTarget {
    text: *const c_char,
    address: *const Endpoint,
    port: u16,
    has_port: bool,
    bare: bool,
    _text: CString,
    _address: Option<Box<Endpoint>>,
}

impl CProbeTarget {
    fn parse(source: &str) -> Option<Self> {
        let target: ProbeTarget = source.parse().ok()?;
        let owned = text(source);
        let address = match target.address {
            Some(address) => Some(Box::new(Endpoint::address(&address.to_string())?)),
            None => None,
        };
        Some(Self {
            text: owned.as_ptr(),
            address: address
                .as_deref()
                .map_or(std::ptr::null(), std::ptr::from_ref),
            port: target.port.unwrap_or_default(),
            has_port: target.port.is_some(),
            bare: target.bare,
            _text: owned,
            _address: address,
        })
    }
}

type LinksOf = (ObjectRef, String, Option<String>, Option<String>);

/// The values of one type that a view lends. It only grows, and each value is on
/// the heap, so a reference to it is valid as long as the view.
struct Store<K, T>(Mutex<BTreeMap<K, Arc<T>>>);

impl<K, T> Default for Store<K, T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

// SAFETY: a value does not change after the store has it. Its pointers go to its
// own heap memory, which is freed only with the store.
unsafe impl<K: Send, T> Send for Store<K, T> {}
// SAFETY: as above, and the lock guards the map.
unsafe impl<K: Send, T> Sync for Store<K, T> {}

impl<K: Ord, T> Store<K, T> {
    fn lend<E>(&self, key: K, make: impl FnOnce() -> Result<T, E>) -> Result<&T, E> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let value = match map.entry(key) {
            Entry::Occupied(entry) => Arc::as_ptr(entry.get()),
            Entry::Vacant(entry) => Arc::as_ptr(entry.insert(Arc::new(make()?))),
        };
        // SAFETY: the value stays in the map until the store is dropped.
        Ok(unsafe { &*value })
    }
}

/// What a view lent.
#[derive(Default)]
pub struct Lent {
    links: Store<LinksOf, LinksHandle>,
    users: Store<ObjectRef, LinksHandle>,
    addresses: Store<String, Endpoint>,
    endpoints: Store<String, Endpoint>,
    members: Store<(String, Option<String>), Endpoint>,
    networks: Store<String, CNetwork>,
    targets: Store<String, CProbeTarget>,
    policies: Store<String, MonitorPolicy>,
}

/// Writes the error of a call that lends a value.
fn lend<'v, T>(error: ErrorOut<'_>, work: impl FnOnce() -> Outcome<&'v T>) -> Option<&'v T> {
    let mut lent = None;
    done(error, || {
        lent = Some(work()?);
        Ok(())
    });
    lent
}

/// Lends the value of a text, or NULL if the text has another syntax.
///
/// # Safety
/// The text is NULL or a readable C string.
unsafe fn parsed<'v, T>(
    view: Option<&'v ViewHandle>,
    text: *const c_char,
    store: impl FnOnce(&'v Lent) -> &'v Store<String, T>,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Option<&'v T> {
    // SAFETY: the caller promises a readable string.
    let text = unsafe { text_in(text, "text") }.ok()?;
    let make = || parse(text).ok_or(());
    store(&view?.lent).lend(text.to_owned(), make).ok()
}

/// The links of a field, as `bigip_view_links` gives them. The view lends them.
///
/// # Safety
/// The field is a readable C string, and `through` and `kind` are NULL or
/// readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_lend_links<'v>(
    view: Option<&'v ViewHandle>,
    key: Option<&KeyHandle>,
    field: *const c_char,
    through: *const c_char,
    kind: *const c_char,
    error: ErrorOut<'_>,
) -> Option<&'v LinksHandle> {
    lend(error, || {
        // SAFETY: the caller promises readable strings.
        let (field, through, kind) = unsafe {
            (
                text_in(field, "field")?,
                optional(through, "through")?,
                optional(kind, "kind")?,
            )
        };
        let key = key_of(key)?;
        let lent = &view.ok_or_else(|| invalid("missing view"))?.lent;
        let of = (
            key.clone(),
            field.to_owned(),
            through.map(Into::into),
            kind.map(Into::into),
        );
        lent.links.lend(of, || {
            links::of_field(view_of(view)?, key, field, through, kind)
        })
    })
}

/// Each object that links to an object, as `bigip_view_users` gives them. The
/// view lends them.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_view_lend_users<'v>(
    view: Option<&'v ViewHandle>,
    key: Option<&KeyHandle>,
    error: ErrorOut<'_>,
) -> Option<&'v LinksHandle> {
    lend(error, || {
        let key = key_of(key)?;
        let lent = &view.ok_or_else(|| invalid("missing view"))?.lent;
        lent.users
            .lend(key.clone(), || links::users_of(view_of(view)?, key))
    })
}

/// The address of a text, or NULL.
///
/// # Safety
/// The text is NULL or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_lend_address(
    view: Option<&ViewHandle>,
    text: *const c_char,
) -> Option<&Endpoint> {
    // SAFETY: the caller promises a readable string.
    unsafe { parsed(view, text, |lent| &lent.addresses, Endpoint::address) }
}

/// The address and the port of a text, or NULL.
///
/// # Safety
/// The text is NULL or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_lend_endpoint(
    view: Option<&ViewHandle>,
    text: *const c_char,
) -> Option<&Endpoint> {
    let parse = |text: &str| Endpoint::parse(text).ok();
    // SAFETY: the caller promises a readable string.
    unsafe { parsed(view, text, |lent| &lent.endpoints, parse) }
}

/// The network of a text, or NULL.
///
/// # Safety
/// The text is NULL or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_lend_network(
    view: Option<&ViewHandle>,
    text: *const c_char,
) -> Option<&CNetwork> {
    // SAFETY: the caller promises a readable string.
    unsafe { parsed(view, text, |lent| &lent.networks, CNetwork::parse) }
}

/// The destination of a monitor of a text, or NULL.
///
/// # Safety
/// The text is NULL or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_lend_probe_target(
    view: Option<&ViewHandle>,
    text: *const c_char,
) -> Option<&CProbeTarget> {
    // SAFETY: the caller promises a readable string.
    unsafe { parsed(view, text, |lent| &lent.targets, CProbeTarget::parse) }
}

/// The monitor policy of a text, or NULL.
///
/// # Safety
/// The text is NULL or a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_lend_monitor_policy(
    view: Option<&ViewHandle>,
    text: *const c_char,
) -> Option<&MonitorPolicy> {
    let parse = |text: &str| MonitorPolicy::parse(text).ok();
    // SAFETY: the caller promises a readable string.
    unsafe { parsed(view, text, |lent| &lent.policies, parse) }
}

/// The address and the port of a pool member, or NULL.
///
/// # Safety
/// The name and the address are NULL or readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_lend_member_endpoint(
    view: Option<&ViewHandle>,
    name: *const c_char,
    address: *const c_char,
) -> Option<&Endpoint> {
    // SAFETY: the caller promises readable strings.
    let (name, address) = unsafe {
        (
            text_in(name, "name").ok()?,
            optional(address, "address").ok()?,
        )
    };
    let make = || Endpoint::member(name, address).ok_or(());
    let of = (name.to_owned(), address.map(Into::into));
    view?.lent.members.lend(of, make).ok()
}

/// Gives the error of a value that does not fit its field.
///
/// # Safety
/// The field and the text are readable C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_view_misfit(
    key: Option<&KeyHandle>,
    field: *const c_char,
    text: *const c_char,
    error: ErrorOut<'_>,
) -> u32 {
    done(error, || {
        let key = key_of(key)?;
        // SAFETY: the caller promises readable strings.
        let (field, text) = unsafe { (text_in(field, "field")?, text_in(text, "text")?) };
        let message = format!("{key} {field}: {text} does not fit the field");
        Err(
            Problem::new(Class::Invalid, "bigip.view.not-recognised", message)
                .target(key.to_string())
                .into(),
        )
    })
}

/// A copy of an error that another handle lends. NULL gives NULL.
#[unsafe(no_mangle)]
pub extern "C" fn bigip_error_copy(error: Option<&ErrorHandle>) -> Option<Box<ErrorHandle>> {
    error.map(|error| Box::new(error.copy()))
}

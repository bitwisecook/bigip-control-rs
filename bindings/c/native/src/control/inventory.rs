// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Projected REST inventory and its borrowed observations.

use std::ffi::{CString, c_char};
use std::num::NonZeroUsize;
use std::time::SystemTime;

use bigip_control::{
    Kind,
    managed::{InventoryRequest, ProjectedInventory},
};
use bigip_control_protocol::adaptor::session::Session;

use crate::ffi::Out;

use super::error::{borrowed, invalid, text};
use super::raw::On;
use super::value::{text_in, texts_in};
use super::view::ObservationHandle;
use super::{CallHandle, DriverHandle, ErrorOut, ProvidersHandle};

#[repr(C)]
pub struct CInventoryRequest {
    authority: *const c_char,
    kind: *const c_char,
    partition: *const c_char,
    fields: *const *const c_char,
    field_count: usize,
    page_size: usize,
    max_rows: usize,
}

pub struct InventoryHandle {
    authority: CString,
    member: CString,
    version: CString,
    build: CString,
    read_at_ms: u64,
    rows: Vec<ObservationHandle>,
}

impl From<ProjectedInventory> for InventoryHandle {
    fn from(result: ProjectedInventory) -> Self {
        let read_at_ms = result
            .read_at
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |time| {
                u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
            });
        Self {
            authority: text(&result.authority),
            member: text(&result.identity.member),
            version: text(&result.identity.version),
            build: text(&result.identity.build),
            read_at_ms,
            rows: result
                .observations
                .iter()
                .map(ObservationHandle::new)
                .collect(),
        }
    }
}

/// Reads a bounded field projection from a native REST driver.
///
/// # Safety
/// Every string in the request and its counted field array must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_driver_inventory_rest(
    driver: Option<&DriverHandle>,
    providers: Option<&ProvidersHandle>,
    request: Option<&CInventoryRequest>,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventoryHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    On {
        driver,
        providers,
        call,
    }
    .read_map(
        out,
        error,
        || {
            let request = request.ok_or_else(|| invalid("missing inventory request"))?;
            // SAFETY: the caller supplies readable text and a valid counted array.
            let request = unsafe {
                InventoryRequest {
                    authority: text_in(request.authority, "inventory authority")?.into(),
                    kind: Kind::new(text_in(request.kind, "inventory kind")?),
                    partition: text_in(request.partition, "inventory partition")?.into(),
                    fields: texts_in(request.fields, request.field_count)?
                        .into_iter()
                        .collect(),
                    page_size: NonZeroUsize::new(request.page_size)
                        .ok_or_else(|| invalid("inventory page size must be positive"))?,
                    max_rows: NonZeroUsize::new(request.max_rows)
                        .ok_or_else(|| invalid("inventory row budget must be positive"))?,
                }
            };
            Ok(move |session: &Session| Ok(session.rest_inventory(&request)?))
        },
        InventoryHandle::from,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_free(_: Option<Box<InventoryHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_authority(
    inventory: Option<&InventoryHandle>,
) -> *const c_char {
    borrowed(inventory.map(|inventory| &inventory.authority))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_member(
    inventory: Option<&InventoryHandle>,
) -> *const c_char {
    borrowed(inventory.map(|inventory| &inventory.member))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_version(
    inventory: Option<&InventoryHandle>,
) -> *const c_char {
    borrowed(inventory.map(|inventory| &inventory.version))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_build(inventory: Option<&InventoryHandle>) -> *const c_char {
    borrowed(inventory.map(|inventory| &inventory.build))
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_read_at_ms(inventory: Option<&InventoryHandle>) -> u64 {
    inventory.map_or(0, |inventory| inventory.read_at_ms)
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_count(inventory: Option<&InventoryHandle>) -> usize {
    inventory.map_or(0, |inventory| inventory.rows.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_rest_inventory_at(
    inventory: Option<&InventoryHandle>,
    index: usize,
) -> Option<&ObservationHandle> {
    inventory.and_then(|inventory| inventory.rows.get(index))
}

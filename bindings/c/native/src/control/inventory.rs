// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Projected REST inventory and its borrowed observations.

use std::ffi::{CString, c_char};
use std::num::NonZeroUsize;
use std::time::SystemTime;

use bigip_control::{
    Kind,
    inventory::{LinkReason, ProjectedSnapshot},
    managed::{InventoryRequest, ProjectedInventory},
};
use bigip_control_protocol::adaptor::session::Session;

use crate::ffi::{Out, array};

use super::call::with_call_budget;
use super::error::{borrowed, done, invalid, status, text};
use super::key::KeyHandle;
use super::raw::On;
use super::value::{text_in, texts_in};
use super::view::{ObservationHandle, ViewHandle, bigip_view_get};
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
    capture: ProjectedInventory,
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
            capture: result,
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

/// One immutable view assembled from independent projected captures.
pub struct InventorySnapshotHandle {
    projected: ProjectedSnapshot,
    view: ViewHandle,
}

/// Assembles projected captures without making device requests.
///
/// # Safety
/// The caller supplies a readable array of `count` live inventory handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_inventory_snapshot_new(
    captures: *const Option<&InventoryHandle>,
    count: usize,
    call: Option<&CallHandle>,
    out: Out<'_, Option<Box<InventorySnapshotHandle>>>,
    error: ErrorOut<'_>,
) -> u32 {
    status(out, error, || {
        with_call_budget(call, "inventory snapshot", |call| {
            // SAFETY: the C caller supplies the counted array and live handles.
            let sources = unsafe { array(captures, count, "invalid inventory capture list") }
                .map_err(|error| invalid(error.to_string()))?;
            let captures = sources
                .iter()
                .map(|source| {
                    call.check()?;
                    let source = source.ok_or_else(|| invalid("missing inventory capture"))?;
                    Ok(source.capture.clone())
                })
                .collect::<super::error::Outcome<Vec<_>>>()?;
            let projected = ProjectedSnapshot::new(call, captures)?;
            let view = ViewHandle::new(projected.snapshot().view());
            call.check()?;
            Ok(InventorySnapshotHandle { projected, view })
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_snapshot_free(_: Option<Box<InventorySnapshotHandle>>) {}

#[unsafe(no_mangle)]
pub extern "C" fn bigip_inventory_snapshot_view(
    snapshot: Option<&InventorySnapshotHandle>,
) -> Option<&ViewHandle> {
    snapshot.map(|snapshot| &snapshot.view)
}

/// The outcome of a link lookup in a pinned view.
#[repr(C)]
pub enum InventoryLink {
    Resolved,
    NotConfigured,
    NotFound,
    NotLoaded,
}

/// Resolves a direct link in the snapshot without making device requests.
///
/// # Safety
/// The field is a readable C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bigip_inventory_snapshot_link<'a>(
    snapshot: Option<&'a InventorySnapshotHandle>,
    source: Option<&KeyHandle>,
    field: *const c_char,
    out: Out<'_, Option<&'a ObservationHandle>>,
    reason: Out<'_, InventoryLink>,
    error: ErrorOut<'_>,
) -> u32 {
    let mut observation = None;
    let mut link = InventoryLink::NotLoaded;
    let result = done(error, || {
        let snapshot = snapshot.ok_or_else(|| invalid("missing inventory snapshot"))?;
        let source = source.ok_or_else(|| invalid("missing source key"))?;
        // SAFETY: the C caller supplies a readable string.
        let field = unsafe { text_in(field, "inventory link field") }?;
        link = match snapshot.projected.snapshot().link(&source.key, field) {
            Ok(object) => {
                let key = KeyHandle::new(object.reference().clone());
                observation = bigip_view_get(Some(&snapshot.view), Some(&key));
                if observation.is_none() {
                    return Err(invalid("inventory link target has no observation"));
                }
                InventoryLink::Resolved
            }
            Err(error) => match error.reason {
                LinkReason::NotConfigured => InventoryLink::NotConfigured,
                LinkReason::NotFound => InventoryLink::NotFound,
                LinkReason::NotLoaded => InventoryLink::NotLoaded,
            },
        };
        Ok(())
    });
    if let Some(out) = out {
        out.write(observation);
    }
    if let Some(reason) = reason {
        reason.write(link);
    }
    result
}
